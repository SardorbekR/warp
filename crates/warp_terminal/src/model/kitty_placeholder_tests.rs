use pathfinder_color::ColorU;
use unicode_width::UnicodeWidthChar;

use super::*;
use crate::model::ansi::NamedColor;

/// The diacritics for 0, 1, 2 and 3.
const D0: char = '\u{0305}';
const D1: char = '\u{030D}';
const D2: char = '\u{030E}';
const D3: char = '\u{0310}';

fn rgb_id(id: u32) -> Color {
    Color::Spec(ColorU::new(
        ((id >> 16) & 0xFF) as u8,
        ((id >> 8) & 0xFF) as u8,
        (id & 0xFF) as u8,
        255,
    ))
}

fn placeholder(fg: Color, diacritics: &[char]) -> Cell {
    let mut cell = Cell::default();
    cell.c = PLACEHOLDER_CHAR;
    cell.fg = fg;
    for &diacritic in diacritics {
        assert!(cell.push_zerowidth(diacritic, false));
    }
    cell
}

fn read(cell: &Cell, display_row: usize, col: usize) -> PlaceholderCell {
    PlaceholderCell::from_cell(cell, display_row, col).expect("placeholder cell")
}

#[test]
fn placeholder_and_diacritics_have_terminal_widths_one_and_zero() {
    // The grid stores U+10EEEE in its own cell and the diacritics on top of it only if these
    // widths hold.
    assert_eq!(PLACEHOLDER_CHAR.width(), Some(1));
    for value in ROW_COLUMN_DIACRITICS {
        let c = char::from_u32(value).expect("valid char");
        assert_eq!(c.width(), Some(0), "U+{value:04X}");
    }
}

#[test]
fn diacritic_values_follow_kittys_table() {
    assert_eq!(diacritic_value(D0), Some(0));
    assert_eq!(diacritic_value(D1), Some(1));
    assert_eq!(diacritic_value(D2), Some(2));
    assert_eq!(diacritic_value(D3), Some(3));
    assert_eq!(diacritic_value('\u{033D}'), Some(5));
    assert_eq!(diacritic_value('\u{1D244}'), Some(296));
    assert_eq!(diacritic_value('\u{0300}'), None);
    assert_eq!(diacritic_value('a'), None);
}

#[test]
fn reads_the_image_id_and_position_from_a_cell() {
    // What Claude Code prints: 24-bit color 148;92;18 and row 0, column 1.
    let cell = placeholder(rgb_id(9_722_898), &[D0, D1]);
    let read = read(&cell, 4, 7);
    assert_eq!(
        read,
        PlaceholderCell {
            display_row: 4,
            col: 7,
            id_low: 9_722_898,
            image_row: Some(0),
            image_col: Some(1),
            id_high: None,
        }
    );
}

#[test]
fn ignores_cells_that_are_not_placeholders_or_name_no_image() {
    let mut text = Cell::default();
    text.c = 'x';
    text.fg = rgb_id(5);
    assert_eq!(PlaceholderCell::from_cell(&text, 0, 0), None);

    let named = placeholder(Color::Named(NamedColor::Foreground), &[D0, D0]);
    assert_eq!(PlaceholderCell::from_cell(&named, 0, 0), None);
}

#[test]
fn stops_reading_at_a_char_that_is_not_a_diacritic() {
    let cell = placeholder(Color::Indexed(9), &[D2, '\u{0300}', D1]);
    let read = read(&cell, 0, 0);
    assert_eq!(read.image_row, Some(2));
    assert_eq!(read.image_col, None);
    assert_eq!(read.id_high, None);
}

#[test]
fn blank_cell_keeps_only_the_background() {
    let mut cell = placeholder(rgb_id(77), &[D0, D0]);
    cell.bg = Color::Indexed(3);
    let blank = blank_cell_for_placeholder(&cell);
    assert_eq!(blank.c, ' ');
    assert_eq!(blank.bg, Color::Indexed(3));
    assert_eq!(blank.fg, Cell::default().fg);
    assert!(matches!(blank.raw_content(), CharOrStr::Char(' ')));
}

/// Reads a grid given as rows of cells, in screen order.
fn read_grid(rows: &[Vec<Cell>]) -> Vec<PlaceholderCell> {
    rows.iter()
        .enumerate()
        .flat_map(|(row, cells)| {
            cells
                .iter()
                .enumerate()
                .filter_map(move |(col, cell)| PlaceholderCell::from_cell(cell, row, col))
        })
        .collect()
}

#[test]
fn a_full_box_with_every_diacritic_is_one_tile() {
    let fg = rgb_id(1234);
    let rows = vec![
        vec![
            placeholder(fg, &[D0, D0]),
            placeholder(fg, &[D0, D1]),
            placeholder(fg, &[D0, D2]),
        ],
        vec![
            placeholder(fg, &[D1, D0]),
            placeholder(fg, &[D1, D1]),
            placeholder(fg, &[D1, D2]),
        ],
    ];
    assert_eq!(
        resolve_tiles(&read_grid(&rows)),
        vec![PlaceholderTile {
            image_id: 1234,
            display_row: 0,
            col: 0,
            cols: 3,
            rows: 2,
            image_row: 0,
            image_col: 0,
        }]
    );
}

#[test]
fn row_diacritics_on_the_first_column_are_enough() {
    // The spec's 2 x 3 example: only the first cell of each row carries a diacritic.
    let fg = Color::Indexed(42);
    let rows = vec![
        vec![
            placeholder(fg, &[D0]),
            placeholder(fg, &[]),
            placeholder(fg, &[]),
        ],
        vec![
            placeholder(fg, &[D1]),
            placeholder(fg, &[]),
            placeholder(fg, &[]),
        ],
    ];
    assert_eq!(
        resolve_tiles(&read_grid(&rows)),
        vec![PlaceholderTile {
            image_id: 42,
            display_row: 0,
            col: 0,
            cols: 3,
            rows: 2,
            image_row: 0,
            image_col: 0,
        }]
    );
}

#[test]
fn the_third_diacritic_gives_the_high_byte_of_the_id() {
    // The spec's example: id 33554474 = 42 + (2 << 24).
    let fg = Color::Indexed(42);
    let rows = vec![
        vec![
            placeholder(fg, &[D0, D0, D2]),
            placeholder(fg, &[D0, D1, D2]),
        ],
        vec![placeholder(fg, &[D1, D0, D2]), placeholder(fg, &[D1, D1])],
    ];
    let tiles = resolve_tiles(&read_grid(&rows));
    assert_eq!(tiles.len(), 1);
    assert_eq!(tiles.first().map(|tile| tile.image_id), Some(33_554_474));
    assert_eq!(tiles.first().map(|tile| tile.rows), Some(2));
}

#[test]
fn a_box_scrolled_half_off_screen_starts_at_its_first_visible_image_row() {
    let fg = rgb_id(7);
    // Only image rows 2 and 3 of a 4-row image are on screen, at display rows 10 and 11,
    // starting at column 5.
    let mut rows = vec![Vec::new(); 12];
    for (display_row, image_row) in [(10, D2), (11, D3)] {
        let mut cells = vec![Cell::default(); 5];
        cells.push(placeholder(fg, &[image_row, D0]));
        cells.push(placeholder(fg, &[image_row, D1]));
        rows[display_row] = cells;
    }
    assert_eq!(
        resolve_tiles(&read_grid(&rows)),
        vec![PlaceholderTile {
            image_id: 7,
            display_row: 10,
            col: 5,
            cols: 2,
            rows: 2,
            image_row: 2,
            image_col: 0,
        }]
    );
}

#[test]
fn two_images_side_by_side_are_two_tiles() {
    let a = rgb_id(100);
    let b = rgb_id(200);
    let rows = vec![
        vec![
            placeholder(a, &[D0, D0]),
            placeholder(a, &[D0, D1]),
            Cell::default(),
            placeholder(b, &[D0, D0]),
            placeholder(b, &[D0, D1]),
        ],
        vec![
            placeholder(a, &[D1, D0]),
            placeholder(a, &[D1, D1]),
            Cell::default(),
            placeholder(b, &[D1, D0]),
            placeholder(b, &[D1, D1]),
        ],
    ];
    let tiles = resolve_tiles(&read_grid(&rows));
    assert_eq!(tiles.len(), 2);
    assert_eq!(
        tiles
            .iter()
            .map(|tile| (tile.image_id, tile.col, tile.cols, tile.rows))
            .collect::<Vec<_>>(),
        vec![(100, 0, 2, 2), (200, 3, 2, 2)]
    );
}

#[test]
fn a_cell_that_skips_a_column_starts_a_new_run() {
    let fg = rgb_id(9);
    let rows = vec![vec![placeholder(fg, &[D0, D0]), placeholder(fg, &[D0, D2])]];
    let tiles = resolve_tiles(&read_grid(&rows));
    assert_eq!(
        tiles
            .iter()
            .map(|tile| (tile.col, tile.image_col, tile.cols))
            .collect::<Vec<_>>(),
        vec![(0, 0, 1), (1, 2, 1)]
    );
}

#[test]
fn the_number_of_tiles_is_capped() {
    // Every cell names another image, so none can join.
    let row: Vec<Cell> = (0..(MAX_TILES as u32 + 100))
        .map(|id| placeholder(rgb_id(id + 1), &[D0, D0]))
        .collect();
    assert_eq!(resolve_tiles(&read_grid(&[row])).len(), MAX_TILES);
}

fn full_tile(display_row: usize, col: usize, cols: usize, rows: usize) -> PlaceholderTile {
    PlaceholderTile {
        image_id: 1,
        display_row,
        col,
        cols,
        rows,
        image_row: 0,
        image_col: 0,
    }
}

fn cell_size() -> Vector2F {
    vec2f(10., 20.)
}

#[track_caller]
fn assert_rect_near(actual: RectF, expected: RectF) {
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    assert!(
        near(actual.origin_x(), expected.origin_x())
            && near(actual.origin_y(), expected.origin_y())
            && near(actual.width(), expected.width())
            && near(actual.height(), expected.height()),
        "{actual:?} != {expected:?}"
    );
}

fn placement(cols: u32, rows: u32) -> KittyVirtualPlacement {
    KittyVirtualPlacement {
        placement_id: 1,
        cols,
        rows,
    }
}

#[test]
fn a_wide_image_fills_the_width_and_is_centered_vertically() {
    // A 12 x 4 box of 10 x 20 cells is 120 x 80; a 4:1 image becomes 120 x 30, 25 from the top.
    let geometry = tile_geometry(
        &full_tile(2, 3, 12, 4),
        vec2f(400., 100.),
        &placement(12, 4),
        cell_size(),
        vec2f(5., 7.),
    )
    .expect("visible");
    assert_rect_near(
        geometry.image_rect,
        RectF::new(vec2f(35., 72.), vec2f(120., 30.)),
    );
    assert_rect_near(
        geometry.clip_rect,
        RectF::new(vec2f(35., 47.), vec2f(120., 80.)),
    );
}

#[test]
fn a_tall_image_fills_the_height_and_is_centered_horizontally() {
    let geometry = tile_geometry(
        &full_tile(0, 0, 12, 4),
        vec2f(100., 400.),
        &placement(12, 4),
        cell_size(),
        Vector2F::zero(),
    )
    .expect("visible");
    assert_rect_near(
        geometry.image_rect,
        RectF::new(vec2f(50., 0.), vec2f(20., 80.)),
    );
}

#[test]
fn a_tile_of_the_lower_rows_places_the_box_above_it() {
    // The tile shows image rows 2 and 3 at display row 10: the box starts 2 rows higher.
    let tile = PlaceholderTile {
        image_row: 2,
        ..full_tile(10, 0, 12, 2)
    };
    let geometry = tile_geometry(
        &tile,
        vec2f(120., 80.),
        &placement(12, 4),
        cell_size(),
        Vector2F::zero(),
    )
    .expect("visible");
    assert_rect_near(
        geometry.image_rect,
        RectF::new(vec2f(0., 160.), vec2f(120., 80.)),
    );
    assert_rect_near(
        geometry.clip_rect,
        RectF::new(vec2f(0., 200.), vec2f(120., 40.)),
    );
}

#[test]
fn a_tile_over_only_the_empty_margin_draws_nothing() {
    // The 4:1 image covers y 25..55 of the 80 pixel box; image row 0 is y 0..20.
    let tile = full_tile(0, 0, 12, 1);
    assert_eq!(
        tile_geometry(
            &tile,
            vec2f(400., 100.),
            &placement(12, 4),
            cell_size(),
            Vector2F::zero()
        ),
        None
    );
}

#[test]
fn a_placement_without_a_size_uses_the_images_own_size() {
    // 25 x 30 pixels in 10 x 20 cells: 3 x 2 cells, so a 30 x 40 box.
    let geometry = tile_geometry(
        &full_tile(0, 0, 3, 2),
        vec2f(25., 30.),
        &placement(0, 0),
        cell_size(),
        Vector2F::zero(),
    )
    .expect("visible");
    assert_rect_near(
        geometry.image_rect,
        RectF::new(vec2f(0., 2.), vec2f(30., 36.)),
    );
}

#[test]
fn an_empty_image_or_cell_draws_nothing() {
    let tile = full_tile(0, 0, 2, 2);
    assert_eq!(
        tile_geometry(
            &tile,
            vec2f(0., 10.),
            &placement(2, 2),
            cell_size(),
            Vector2F::zero()
        ),
        None
    );
    assert_eq!(
        tile_geometry(
            &tile,
            vec2f(10., 10.),
            &placement(2, 2),
            Vector2F::zero(),
            Vector2F::zero(),
        ),
        None
    );
}

#[test]
fn looks_up_the_image_of_a_cell_using_the_cells_to_its_left() {
    // The id's high byte is only on the first cell; the others inherit it.
    let fg = Color::Indexed(42);
    let row = [
        Cell::default(),
        placeholder(fg, &[D0, D0, D2]),
        placeholder(fg, &[]),
        placeholder(fg, &[]),
    ];
    let cell_at = |col: usize| row.get(col);
    assert_eq!(image_id_at(3, cell_at), Some(33_554_474));
    assert_eq!(image_id_at(1, cell_at), Some(33_554_474));
    assert_eq!(image_id_at(0, cell_at), None);
    assert_eq!(image_id_at(4, cell_at), None);
}

#[test]
fn looks_up_the_right_image_when_two_sit_side_by_side() {
    let row = [
        placeholder(rgb_id(7), &[D0, D0]),
        placeholder(rgb_id(7), &[D0, D1]),
        placeholder(rgb_id(9), &[D0, D0]),
        placeholder(rgb_id(9), &[D0, D1]),
    ];
    let cell_at = |col: usize| row.get(col);
    assert_eq!(image_id_at(1, cell_at), Some(7));
    assert_eq!(image_id_at(2, cell_at), Some(9));
    assert_eq!(image_id_at(3, cell_at), Some(9));
}

#[test]
fn a_lookup_in_a_very_long_run_reads_a_bounded_number_of_cells() {
    // Every cell names its own column, so the bound does not change the answer.
    let row: Vec<Cell> = (0..2000).map(|_| placeholder(rgb_id(5), &[D0])).collect();
    let reads = std::cell::Cell::new(0usize);
    let cell_at = |col: usize| {
        reads.set(reads.get() + 1);
        row.get(col)
    };
    assert_eq!(image_id_at(1999, cell_at), Some(5));
    assert!(
        reads.get() <= MAX_LOOKUP_CELLS + 1,
        "read {} cells",
        reads.get()
    );
}
