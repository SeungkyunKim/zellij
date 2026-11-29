//! Keyboard driven selection for a pane (`InputMode::Visual`).
//!
//! While in visual mode a pane has a movable cursor (`Grid::visual_cursor`). The cursor always
//! lives inside the viewport (in the same viewport relative coordinates as `Grid::selection`),
//! moving it past the top or bottom edge scrolls the viewport. A selection can be started at the
//! cursor (by character or by line) and is extended as the cursor moves.

use crate::panes::Grid;
use crate::panes::Row;
use std::collections::HashMap;
use zellij_utils::input::actions::VisualModeCommand;
use zellij_utils::position::{Column, Line, Position};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisualSelectionKind {
    Char,
    Line,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Blank,
    Word,
    Punctuation,
}

fn char_class(character: char) -> CharClass {
    if character.is_whitespace() || character == '\0' {
        CharClass::Blank
    } else if character.is_alphanumeric() || character == '_' {
        CharClass::Word
    } else {
        CharClass::Punctuation
    }
}

/// Lazily reads the displayed characters of rows (one entry per terminal column) from the
/// scrollback, the viewport and the lines below the viewport.
struct Cells<'a> {
    grid: &'a Grid,
    rows: HashMap<isize, Vec<char>>,
}

impl<'a> Cells<'a> {
    fn new(grid: &'a Grid) -> Self {
        Cells {
            grid,
            rows: HashMap::new(),
        }
    }
    fn class_at(&mut self, (line, column): (isize, usize)) -> CharClass {
        let grid = self.grid;
        let cells = self
            .rows
            .entry(line)
            .or_insert_with(|| grid.visual_row_cells(line));
        char_class(cells.get(column).copied().unwrap_or(' '))
    }
}

impl Grid {
    fn visual_row_at(&self, line: isize) -> Option<&Row> {
        if line < 0 {
            let offset_from_end = line.unsigned_abs();
            let index = self.lines_above.len().checked_sub(offset_from_end)?;
            self.lines_above.get(index)
        } else if (line as usize) < self.viewport.len() {
            self.viewport.get(line as usize)
        } else {
            self.lines_below.get(line as usize - self.viewport.len())
        }
    }

    /// The characters of the row at `line`, one entry per terminal column (wide characters occupy
    /// as many entries as columns), padded with blanks up to the width of the pane.
    fn visual_row_cells(&self, line: isize) -> Vec<char> {
        let mut cells = Vec::with_capacity(self.width);
        if let Some(row) = self.visual_row_at(line) {
            for terminal_character in &row.columns {
                for _ in 0..terminal_character.width() {
                    cells.push(terminal_character.character);
                }
            }
        }
        cells.resize(self.width, ' ');
        cells
    }

    fn visual_first_line(&self) -> isize {
        -(self.lines_above.len() as isize)
    }

    fn visual_last_line(&self) -> isize {
        (self.viewport.len() + self.lines_below.len()) as isize - 1
    }

    /// The last row of the viewport the cursor can be on
    fn visual_bottom_row(&self) -> isize {
        (self.viewport.len().min(self.height) as isize - 1).max(0)
    }

    fn visual_set_cursor(&mut self, line: isize, column: usize) {
        let line = line.clamp(0, self.visual_bottom_row());
        let column = column.min(self.width.saturating_sub(1));
        self.visual_cursor = Some(Position {
            line: Line(line),
            column: Column(column),
        });
    }

    /// Moves the cursor to `line`/`column`, where `line` may be outside the viewport (in which
    /// case the viewport is scrolled so that the cursor stays at its edge).
    fn visual_move_to(&mut self, line: isize, column: usize) {
        let line = line.clamp(self.visual_first_line(), self.visual_last_line());
        if line < 0 {
            self.move_viewport_up(line.unsigned_abs());
        } else if line > self.visual_bottom_row() {
            self.move_viewport_down((line - self.visual_bottom_row()) as usize);
        }
        self.visual_set_cursor(line, column);
    }

    fn visual_scroll(&mut self, up: bool, count: usize) {
        let Some(cursor) = self.visual_cursor else {
            return;
        };
        let line = cursor.line.0;
        let scrolled = if up {
            let before = self.lines_above.len();
            self.move_viewport_up(count);
            before - self.lines_above.len()
        } else {
            let before = self.lines_below.len();
            self.move_viewport_down(count);
            before - self.lines_below.len()
        };
        // when we cannot scroll any further, the cursor takes up the remaining distance
        let remainder = (count - scrolled) as isize;
        let new_line = if up {
            line - remainder
        } else {
            line + remainder
        };
        self.visual_set_cursor(new_line, cursor.column.0);
    }

    fn visual_word_target(
        &self,
        command: VisualModeCommand,
        from: (isize, usize),
    ) -> (isize, usize) {
        let (first_line, last_line, width) = (
            self.visual_first_line(),
            self.visual_last_line(),
            self.width,
        );
        let next = |(line, column): (isize, usize)| {
            if column + 1 < width {
                Some((line, column + 1))
            } else if line < last_line {
                Some((line + 1, 0))
            } else {
                None
            }
        };
        let previous = |(line, column): (isize, usize)| {
            if column > 0 {
                Some((line, column - 1))
            } else if line > first_line {
                Some((line - 1, width.saturating_sub(1)))
            } else {
                None
            }
        };
        let mut cells = Cells::new(self);
        let mut position = from;
        match command {
            VisualModeCommand::WordForward => {
                let class = cells.class_at(position);
                if class != CharClass::Blank {
                    while cells.class_at(position) == class {
                        match next(position) {
                            Some(next_position) => position = next_position,
                            None => return self.visual_last_non_blank_position(from),
                        }
                    }
                }
                while cells.class_at(position) == CharClass::Blank {
                    match next(position) {
                        Some(next_position) => position = next_position,
                        None => return self.visual_last_non_blank_position(from),
                    }
                }
            },
            VisualModeCommand::WordBackward => {
                let Some(previous_position) = previous(position) else {
                    return position;
                };
                position = previous_position;
                while cells.class_at(position) == CharClass::Blank {
                    match previous(position) {
                        Some(previous_position) => position = previous_position,
                        None => return position,
                    }
                }
                let class = cells.class_at(position);
                while let Some(previous_position) = previous(position) {
                    if cells.class_at(previous_position) != class {
                        break;
                    }
                    position = previous_position;
                }
            },
            VisualModeCommand::WordEnd => {
                let Some(next_position) = next(position) else {
                    return position;
                };
                position = next_position;
                while cells.class_at(position) == CharClass::Blank {
                    match next(position) {
                        Some(next_position) => position = next_position,
                        None => return self.visual_last_non_blank_position(from),
                    }
                }
                let class = cells.class_at(position);
                while let Some(next_position) = next(position) {
                    if cells.class_at(next_position) != class {
                        break;
                    }
                    position = next_position;
                }
            },
            _ => {},
        }
        position
    }

    /// The last non-blank cell after `from` (or `from` itself if there is none), used when a
    /// forward word motion runs out of text
    fn visual_last_non_blank_position(&self, from: (isize, usize)) -> (isize, usize) {
        for line in (from.0..=self.visual_last_line()).rev() {
            let last_non_blank_column = self
                .visual_row_cells(line)
                .iter()
                .rposition(|character| char_class(*character) != CharClass::Blank);
            if let Some(column) = last_non_blank_column {
                return if (line, column) > from {
                    (line, column)
                } else {
                    from
                };
            }
        }
        from
    }

    fn visual_clear_selection(&mut self) {
        self.visual_kind = None;
        // finalizing makes sure the (empty) selection is not moved around when scrolling
        self.selection.finalize();
        self.reset_selection();
    }

    /// Recomputes the selection from the anchor (the start of the selection) and the cursor
    fn visual_refresh_selection(&mut self) {
        let (Some(kind), Some(cursor)) = (self.visual_kind, self.visual_cursor) else {
            return;
        };
        let old_selection = self.selection;
        // the anchor line moves along with the content when scrolling, the cursor does not
        let anchor = (self.selection.start.line.0, self.visual_anchor_column);
        let cursor_position = (cursor.line.0, cursor.column.0);
        let cursor_is_after_anchor = cursor_position >= anchor;
        // the end of a selection is exclusive
        let ((start_line, start_column), (end_line, end_column)) =
            match (kind, cursor_is_after_anchor) {
                (VisualSelectionKind::Char, true) => {
                    (anchor, (cursor_position.0, cursor_position.1 + 1))
                },
                (VisualSelectionKind::Char, false) => ((anchor.0, anchor.1 + 1), cursor_position),
                (VisualSelectionKind::Line, true) => {
                    ((anchor.0, 0), (cursor_position.0, self.width))
                },
                (VisualSelectionKind::Line, false) => {
                    ((anchor.0, self.width), (cursor_position.0, 0))
                },
            };
        self.selection.start = Position {
            line: Line(start_line),
            column: Column(start_column),
        };
        self.selection.end = Position {
            line: Line(end_line),
            column: Column(end_column),
        };
        let new_selection = self.selection;
        self.update_selected_lines(&old_selection, &new_selection);
    }

    fn visual_toggle_selection(&mut self, kind: VisualSelectionKind) {
        let Some(cursor) = self.visual_cursor else {
            return;
        };
        match self.visual_kind {
            Some(current_kind) if current_kind == kind => {
                self.visual_clear_selection();
            },
            Some(_) => {
                self.visual_kind = Some(kind);
            },
            None => {
                let old_selection = self.selection;
                self.selection.start(cursor);
                self.visual_anchor_column = cursor.column.0;
                self.visual_kind = Some(kind);
                let new_selection = self.selection;
                self.update_selected_lines(&old_selection, &new_selection);
            },
        }
    }

    fn visual_select_word(&mut self) {
        let Some(cursor) = self.visual_cursor else {
            return;
        };
        let Some((word_start, word_end)) = self.word_around_position(&cursor) else {
            return;
        };
        let old_selection = self.selection;
        self.selection
            .set_start_and_end_positions(word_start, word_end);
        // this is a finished selection, it should not be extended when the cursor moves
        self.selection.finalize();
        self.visual_kind = None;
        let new_selection = self.selection;
        self.update_selected_lines(&old_selection, &new_selection);
    }

    fn visual_jump_to_search_result(&mut self, forward: bool) {
        if self.search_results.needle.is_empty() {
            return;
        }
        if forward {
            self.search_down();
        } else {
            self.search_up();
        }
        if let Some(active) = self.search_results.active {
            self.visual_set_cursor(active.start.line.0, active.start.column.0);
        }
    }

    pub fn visual_mode_enter(&mut self) {
        let (column, line) = if self.is_scrolled {
            (0, self.height / 2)
        } else {
            self.terminal_cursor_position()
        };
        self.visual_kind = None;
        self.visual_set_cursor(line as isize, column);
        self.output_buffer.update_all_lines();
        self.mark_for_rerender();
    }

    pub fn visual_mode_exit(&mut self) {
        if self.visual_cursor.is_none() {
            return;
        }
        self.visual_cursor = None;
        self.visual_clear_selection();
        self.output_buffer.update_all_lines();
        self.mark_for_rerender();
    }

    pub fn visual_mode_command(&mut self, command: VisualModeCommand) {
        let Some(cursor) = self.visual_cursor else {
            return;
        };
        let (line, column) = (cursor.line.0, cursor.column.0);
        match command {
            VisualModeCommand::Left => self.visual_set_cursor(line, column.saturating_sub(1)),
            VisualModeCommand::Right => self.visual_set_cursor(line, column + 1),
            VisualModeCommand::Up => self.visual_move_to(line - 1, column),
            VisualModeCommand::Down => self.visual_move_to(line + 1, column),
            VisualModeCommand::WordForward
            | VisualModeCommand::WordBackward
            | VisualModeCommand::WordEnd => {
                let (target_line, target_column) = self.visual_word_target(command, (line, column));
                self.visual_move_to(target_line, target_column);
            },
            VisualModeCommand::LineStart => self.visual_set_cursor(line, 0),
            VisualModeCommand::LineEnd => {
                let last_non_blank_column = self
                    .visual_row_cells(line)
                    .iter()
                    .rposition(|character| char_class(*character) != CharClass::Blank)
                    .unwrap_or(0);
                self.visual_set_cursor(line, last_non_blank_column);
            },
            VisualModeCommand::FirstNonBlank => {
                let first_non_blank_column = self
                    .visual_row_cells(line)
                    .iter()
                    .position(|character| char_class(*character) != CharClass::Blank)
                    .unwrap_or(0);
                self.visual_set_cursor(line, first_non_blank_column);
            },
            VisualModeCommand::Top => {
                self.move_viewport_up(self.lines_above.len());
                self.visual_set_cursor(0, 0);
            },
            VisualModeCommand::Bottom => {
                self.reset_viewport();
                self.visual_set_cursor(self.visual_bottom_row(), 0);
            },
            VisualModeCommand::PageUp => self.visual_scroll(true, self.height.max(1)),
            VisualModeCommand::PageDown => self.visual_scroll(false, self.height.max(1)),
            VisualModeCommand::HalfPageUp => self.visual_scroll(true, (self.height / 2).max(1)),
            VisualModeCommand::HalfPageDown => self.visual_scroll(false, (self.height / 2).max(1)),
            VisualModeCommand::SearchNext => self.visual_jump_to_search_result(true),
            VisualModeCommand::SearchPrevious => self.visual_jump_to_search_result(false),
            VisualModeCommand::ToggleVisualChar => {
                self.visual_toggle_selection(VisualSelectionKind::Char)
            },
            VisualModeCommand::ToggleVisualLine => {
                self.visual_toggle_selection(VisualSelectionKind::Line)
            },
            VisualModeCommand::SelectWord => self.visual_select_word(),
            VisualModeCommand::Yank => {
                // the text was already copied by the tab, we are done with the selection
                self.visual_clear_selection();
            },
        }
        self.visual_refresh_selection();
        self.mark_for_rerender();
    }
}

#[cfg(test)]
#[path = "./unit/visual_tests.rs"]
mod visual_tests;
