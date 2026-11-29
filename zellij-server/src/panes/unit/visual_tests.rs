use super::super::Grid;
use crate::panes::kitty_graphics::KittyImageStore;
use crate::panes::link_handler::LinkHandler;
use crate::panes::sixel::SixelImageStore;
use crate::vt_parser;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use zellij_utils::consts::SCROLL_BUFFER_SIZE;
use zellij_utils::data::{Palette, Style};
use zellij_utils::input::actions::VisualModeCommand as Cmd;

fn grid_with_content(rows: usize, columns: usize, content: &str) -> Grid {
    SCROLL_BUFFER_SIZE.get_or_init(|| 10_000);
    let mut grid = Grid::new(
        rows,
        columns,
        Rc::new(RefCell::new(Palette::default())),
        Rc::new(RefCell::new(HashMap::new())),
        Rc::new(RefCell::new(LinkHandler::new())),
        Rc::new(RefCell::new(None)),
        Rc::new(RefCell::new(SixelImageStore::default())),
        Rc::new(RefCell::new(KittyImageStore::default())),
        Style::default(),
        false,
        true,
        true,
        true,
        false,
    );
    vt_parser::Parser::new().feed(&mut grid, content.as_bytes());
    grid
}

fn cursor(grid: &Grid) -> (isize, usize) {
    let cursor = grid.visual_cursor.expect("visual cursor");
    (cursor.line.0, cursor.column.0)
}

fn run(grid: &mut Grid, commands: &[Cmd]) {
    for command in commands {
        grid.visual_mode_command(*command);
    }
}

#[test]
fn visual_cursor_starts_at_the_terminal_cursor_and_is_reported_as_the_cursor() {
    let mut grid = grid_with_content(5, 20, "hello\r\nworld");
    grid.visual_mode_enter();
    assert_eq!(cursor(&grid), (1, 5));
    assert_eq!(grid.cursor_coordinates(), Some((5, 1, true)));
    grid.visual_mode_exit();
    assert_eq!(grid.visual_cursor, None);
    assert_eq!(grid.cursor_coordinates(), Some((5, 1, true)));
}

#[test]
fn cursor_moves_with_basic_motions_and_stays_in_bounds() {
    let mut grid = grid_with_content(5, 10, "abc\r\ndef");
    grid.visual_mode_enter();
    run(&mut grid, &[Cmd::Up, Cmd::LineStart]);
    assert_eq!(cursor(&grid), (0, 0));
    run(&mut grid, &[Cmd::Left, Cmd::Up]);
    assert_eq!(cursor(&grid), (0, 0));
    run(&mut grid, &[Cmd::Right, Cmd::Right, Cmd::Down]);
    assert_eq!(cursor(&grid), (1, 2));
    run(&mut grid, &[Cmd::LineEnd]);
    assert_eq!(cursor(&grid), (1, 2));
    run(
        &mut grid,
        &[Cmd::Down, Cmd::Down, Cmd::Down, Cmd::Down, Cmd::Down],
    );
    // the cursor cannot leave the rows that have content
    assert_eq!(cursor(&grid).0, 1);
}

#[test]
fn word_motions_follow_word_and_punctuation_boundaries() {
    let mut grid = grid_with_content(3, 40, "foo.bar  baz_qux\r\nnext");
    grid.visual_mode_enter();
    run(&mut grid, &[Cmd::Up, Cmd::LineStart]);
    let mut stops = vec![];
    for _ in 0..5 {
        run(&mut grid, &[Cmd::WordForward]);
        stops.push(cursor(&grid));
    }
    assert_eq!(stops, vec![(0, 3), (0, 4), (0, 9), (1, 0), (1, 3)]);

    run(&mut grid, &[Cmd::WordBackward]);
    assert_eq!(cursor(&grid), (1, 0));
    run(&mut grid, &[Cmd::WordBackward]);
    assert_eq!(cursor(&grid), (0, 9));

    run(&mut grid, &[Cmd::LineStart, Cmd::WordEnd]);
    assert_eq!(cursor(&grid), (0, 2));
    run(&mut grid, &[Cmd::WordEnd]);
    assert_eq!(cursor(&grid), (0, 3));
    run(&mut grid, &[Cmd::WordEnd]);
    assert_eq!(cursor(&grid), (0, 6));
}

#[test]
fn line_start_and_end_motions_skip_blanks() {
    let mut grid = grid_with_content(3, 20, "   indented  ");
    grid.visual_mode_enter();
    run(&mut grid, &[Cmd::Up, Cmd::FirstNonBlank]);
    assert_eq!(cursor(&grid), (0, 3));
    run(&mut grid, &[Cmd::LineEnd]);
    assert_eq!(cursor(&grid), (0, 10));
    run(&mut grid, &[Cmd::LineStart]);
    assert_eq!(cursor(&grid), (0, 0));
}

#[test]
fn character_selection_is_inclusive_of_the_cursor_in_both_directions() {
    let mut grid = grid_with_content(3, 20, "hello world");
    grid.visual_mode_enter();
    run(&mut grid, &[Cmd::Up, Cmd::LineStart, Cmd::ToggleVisualChar]);
    assert_eq!(grid.get_selected_text().as_deref(), Some("h"));
    run(&mut grid, &[Cmd::Right, Cmd::Right, Cmd::Right, Cmd::Right]);
    assert_eq!(grid.get_selected_text().as_deref(), Some("hello"));

    // moving back past the anchor selects to the left of it, still including the anchor
    run(
        &mut grid,
        &[Cmd::LineEnd, Cmd::LineStart, Cmd::Right, Cmd::Right],
    );
    assert_eq!(grid.get_selected_text().as_deref(), Some("hel"));
    run(&mut grid, &[Cmd::ToggleVisualChar]);
    assert_eq!(grid.get_selected_text(), None);
}

#[test]
fn character_selection_to_the_left_of_the_anchor_includes_the_anchor() {
    let mut grid = grid_with_content(3, 20, "hello world");
    grid.visual_mode_enter();
    run(&mut grid, &[Cmd::Up, Cmd::LineEnd, Cmd::ToggleVisualChar]);
    run(&mut grid, &[Cmd::Left, Cmd::Left, Cmd::Left, Cmd::Left]);
    assert_eq!(grid.get_selected_text().as_deref(), Some("world"));
}

#[test]
fn word_selection_selects_the_word_under_the_cursor() {
    let mut grid = grid_with_content(3, 20, "hello world");
    grid.visual_mode_enter();
    run(
        &mut grid,
        &[Cmd::Up, Cmd::LineStart, Cmd::WordForward, Cmd::SelectWord],
    );
    assert_eq!(grid.get_selected_text().as_deref(), Some("world"));
    // the selection is finished, moving the cursor does not extend it
    run(&mut grid, &[Cmd::LineStart]);
    assert_eq!(grid.get_selected_text().as_deref(), Some("world"));
}

#[test]
fn line_selection_selects_whole_lines() {
    let mut grid = grid_with_content(4, 20, "one\r\ntwo\r\nthree");
    grid.visual_mode_enter();
    run(
        &mut grid,
        &[Cmd::Up, Cmd::Up, Cmd::Right, Cmd::ToggleVisualLine],
    );
    assert_eq!(grid.get_selected_text().as_deref(), Some("one"));
    run(&mut grid, &[Cmd::Down]);
    assert_eq!(grid.get_selected_text().as_deref(), Some("one\ntwo"));
    run(&mut grid, &[Cmd::Down, Cmd::Up, Cmd::Up]);
    assert_eq!(grid.get_selected_text().as_deref(), Some("one"));
}

#[test]
fn yank_clears_the_selection_and_exit_resets_the_state() {
    let mut grid = grid_with_content(3, 20, "hello world");
    grid.visual_mode_enter();
    run(
        &mut grid,
        &[Cmd::Up, Cmd::LineStart, Cmd::ToggleVisualChar, Cmd::Right],
    );
    assert_eq!(grid.get_selected_text().as_deref(), Some("he"));
    run(&mut grid, &[Cmd::Yank]);
    assert_eq!(grid.get_selected_text(), None);
    assert_eq!(grid.visual_kind, None);

    run(&mut grid, &[Cmd::ToggleVisualChar, Cmd::Right]);
    grid.visual_mode_exit();
    assert_eq!(grid.get_selected_text(), None);
    assert_eq!(grid.visual_cursor, None);
}

fn grid_with_scrollback() -> Grid {
    let mut content = String::new();
    for i in 0..30 {
        content.push_str(&format!("line {}\r\n", i));
    }
    grid_with_content(5, 20, &content)
}

#[test]
fn moving_past_the_viewport_edges_scrolls_and_keeps_the_selection_anchor_in_place() {
    let mut grid = grid_with_scrollback();
    grid.visual_mode_enter();
    // put the cursor on the top row of the viewport and select upwards through the scrollback
    run(&mut grid, &[Cmd::Up, Cmd::Up, Cmd::Up, Cmd::Up, Cmd::Up]);
    assert_eq!(cursor(&grid).0, 0);
    let bottom_line_before = grid.viewport.back().map(|row| row.columns.clone());
    run(&mut grid, &[Cmd::LineStart, Cmd::ToggleVisualLine]);
    let anchor_text = grid.get_selected_text().unwrap();
    run(&mut grid, &[Cmd::Up, Cmd::Up]);
    assert_eq!(cursor(&grid).0, 0);
    assert!(grid.is_scrolled);
    let selected = grid.get_selected_text().unwrap();
    let selected_lines: Vec<&str> = selected.lines().map(|l| l.trim_end()).collect();
    assert_eq!(selected_lines.len(), 3, "{selected:?}");
    assert_eq!(
        selected_lines.last().unwrap().trim_end(),
        anchor_text.trim_end()
    );
    assert!(bottom_line_before.is_some());

    run(&mut grid, &[Cmd::Top]);
    assert_eq!(cursor(&grid), (0, 0));
    assert_eq!(grid.lines_above.len(), 0);
    let selected = grid.get_selected_text().unwrap();
    assert!(selected.starts_with("line 0"), "{selected:?}");
    assert!(selected.lines().count() > 25, "{selected:?}");
}

#[test]
fn bottom_and_paging_motions() {
    let mut grid = grid_with_scrollback();
    grid.visual_mode_enter();
    run(&mut grid, &[Cmd::Top]);
    assert_eq!(grid.lines_above.len(), 0);
    let lines_below = grid.lines_below.len();
    run(&mut grid, &[Cmd::PageDown]);
    assert_eq!(grid.lines_below.len(), lines_below - 5);
    run(&mut grid, &[Cmd::HalfPageUp]);
    assert_eq!(grid.lines_below.len(), lines_below - 3);
    run(&mut grid, &[Cmd::Bottom]);
    assert!(!grid.is_scrolled);
    assert_eq!(cursor(&grid).0, grid.viewport.len() as isize - 1);
    // at the very bottom the cursor takes up what the viewport cannot scroll
    run(&mut grid, &[Cmd::PageUp]);
    assert_eq!(cursor(&grid).0, grid.viewport.len() as isize - 1);
}

#[test]
fn search_jumps_move_the_cursor_to_the_match() {
    let mut grid = grid_with_scrollback();
    grid.set_search_string("line 3");
    grid.visual_mode_enter();
    run(&mut grid, &[Cmd::SearchPrevious]);
    let (line, column) = cursor(&grid);
    let row_text: String = grid.viewport[line as usize]
        .columns
        .iter()
        .map(|c| c.character)
        .collect();
    assert_eq!(column, 0);
    assert!(row_text.starts_with("line 3"), "{row_text:?}");
}
