//! Kitty graphics Unicode placeholders.
//!
//! A program can show a kitty image as ordinary text: it first gives the image a *virtual
//! placement* (`a=T,U=1` or `a=p,U=1`, see [`super::kitty`]), then prints U+10EEEE in each cell
//! where part of the image should appear. The cell's foreground color holds the image id, and
//! combining diacritics after U+10EEEE hold the row and column of the image that the cell shows.
//! See <https://sw.kovidgoyal.net/kitty/graphics-protocol/#unicode-placeholders>.
//!
//! This module turns the placeholder cells of a screen into rectangles of image tiles. It does
//! not draw anything: the renderer does that.

use pathfinder_geometry::rect::RectF;
use pathfinder_geometry::vector::{Vector2F, vec2f};

use crate::model::ansi::Color;
use crate::model::cell::Cell;
use crate::model::char_or_str::CharOrStr;
use crate::model::kitty::KittyVirtualPlacement;

/// The character that marks a cell as part of an image.
pub const PLACEHOLDER_CHAR: char = '\u{10EEEE}';

/// The most tiles [`resolve_tiles`] returns. A normal screen with a few images needs a handful;
/// the cap only bounds the work for a program that fills the screen with odd placeholders.
pub const MAX_TILES: usize = 512;

/// The largest box, in cells, that an image is fit into. Real placements are far smaller; this
/// keeps the drawing rects sane for a placement with an absurd size.
const MAX_BOX_CELLS: u32 = 1000;

/// Diacritics that encode the numbers 0, 1, 2, ... in placeholder cells, in order. This is
/// kitty's `gen/rowcolumn-diacritics.txt`; the code points are sorted, so a binary search finds a
/// diacritic's number.
const ROW_COLUMN_DIACRITICS: [u32; 297] = [
    0x0305, 0x030D, 0x030E, 0x0310, 0x0312, 0x033D, 0x033E, 0x033F, 0x0346, 0x034A, 0x034B, 0x034C,
    0x0350, 0x0351, 0x0352, 0x0357, 0x035B, 0x0363, 0x0364, 0x0365, 0x0366, 0x0367, 0x0368, 0x0369,
    0x036A, 0x036B, 0x036C, 0x036D, 0x036E, 0x036F, 0x0483, 0x0484, 0x0485, 0x0486, 0x0487, 0x0592,
    0x0593, 0x0594, 0x0595, 0x0597, 0x0598, 0x0599, 0x059C, 0x059D, 0x059E, 0x059F, 0x05A0, 0x05A1,
    0x05A8, 0x05A9, 0x05AB, 0x05AC, 0x05AF, 0x05C4, 0x0610, 0x0611, 0x0612, 0x0613, 0x0614, 0x0615,
    0x0616, 0x0617, 0x0657, 0x0658, 0x0659, 0x065A, 0x065B, 0x065D, 0x065E, 0x06D6, 0x06D7, 0x06D8,
    0x06D9, 0x06DA, 0x06DB, 0x06DC, 0x06DF, 0x06E0, 0x06E1, 0x06E2, 0x06E4, 0x06E7, 0x06E8, 0x06EB,
    0x06EC, 0x0730, 0x0732, 0x0733, 0x0735, 0x0736, 0x073A, 0x073D, 0x073F, 0x0740, 0x0741, 0x0743,
    0x0745, 0x0747, 0x0749, 0x074A, 0x07EB, 0x07EC, 0x07ED, 0x07EE, 0x07EF, 0x07F0, 0x07F1, 0x07F3,
    0x0816, 0x0817, 0x0818, 0x0819, 0x081B, 0x081C, 0x081D, 0x081E, 0x081F, 0x0820, 0x0821, 0x0822,
    0x0823, 0x0825, 0x0826, 0x0827, 0x0829, 0x082A, 0x082B, 0x082C, 0x082D, 0x0951, 0x0953, 0x0954,
    0x0F82, 0x0F83, 0x0F86, 0x0F87, 0x135D, 0x135E, 0x135F, 0x17DD, 0x193A, 0x1A17, 0x1A75, 0x1A76,
    0x1A77, 0x1A78, 0x1A79, 0x1A7A, 0x1A7B, 0x1A7C, 0x1B6B, 0x1B6D, 0x1B6E, 0x1B6F, 0x1B70, 0x1B71,
    0x1B72, 0x1B73, 0x1CD0, 0x1CD1, 0x1CD2, 0x1CDA, 0x1CDB, 0x1CE0, 0x1DC0, 0x1DC1, 0x1DC3, 0x1DC4,
    0x1DC5, 0x1DC6, 0x1DC7, 0x1DC8, 0x1DC9, 0x1DCB, 0x1DCC, 0x1DD1, 0x1DD2, 0x1DD3, 0x1DD4, 0x1DD5,
    0x1DD6, 0x1DD7, 0x1DD8, 0x1DD9, 0x1DDA, 0x1DDB, 0x1DDC, 0x1DDD, 0x1DDE, 0x1DDF, 0x1DE0, 0x1DE1,
    0x1DE2, 0x1DE3, 0x1DE4, 0x1DE5, 0x1DE6, 0x1DFE, 0x20D0, 0x20D1, 0x20D4, 0x20D5, 0x20D6, 0x20D7,
    0x20DB, 0x20DC, 0x20E1, 0x20E7, 0x20E9, 0x20F0, 0x2CEF, 0x2CF0, 0x2CF1, 0x2DE0, 0x2DE1, 0x2DE2,
    0x2DE3, 0x2DE4, 0x2DE5, 0x2DE6, 0x2DE7, 0x2DE8, 0x2DE9, 0x2DEA, 0x2DEB, 0x2DEC, 0x2DED, 0x2DEE,
    0x2DEF, 0x2DF0, 0x2DF1, 0x2DF2, 0x2DF3, 0x2DF4, 0x2DF5, 0x2DF6, 0x2DF7, 0x2DF8, 0x2DF9, 0x2DFA,
    0x2DFB, 0x2DFC, 0x2DFD, 0x2DFE, 0x2DFF, 0xA66F, 0xA67C, 0xA67D, 0xA6F0, 0xA6F1, 0xA8E0, 0xA8E1,
    0xA8E2, 0xA8E3, 0xA8E4, 0xA8E5, 0xA8E6, 0xA8E7, 0xA8E8, 0xA8E9, 0xA8EA, 0xA8EB, 0xA8EC, 0xA8ED,
    0xA8EE, 0xA8EF, 0xA8F0, 0xA8F1, 0xAAB0, 0xAAB2, 0xAAB3, 0xAAB7, 0xAAB8, 0xAABE, 0xAABF, 0xAAC1,
    0xFE20, 0xFE21, 0xFE22, 0xFE23, 0xFE24, 0xFE25, 0xFE26, 0x10A0F, 0x10A38, 0x1D185, 0x1D186,
    0x1D187, 0x1D188, 0x1D189, 0x1D1AA, 0x1D1AB, 0x1D1AC, 0x1D1AD, 0x1D242, 0x1D243, 0x1D244,
];

/// The number a row/column diacritic stands for, if `c` is one.
pub fn diacritic_value(c: char) -> Option<u32> {
    ROW_COLUMN_DIACRITICS
        .binary_search(&u32::from(c))
        .ok()
        .and_then(|index| u32::try_from(index).ok())
}

/// Whether the cell is a kitty image placeholder.
pub fn is_placeholder_cell(cell: &Cell) -> bool {
    cell.c == PLACEHOLDER_CHAR
}

/// A copy of a placeholder cell to draw in its place: blank, with the cell's background so that
/// transparent parts of the image show it, as kitty does.
pub fn blank_cell_for_placeholder(cell: &Cell) -> Cell {
    let mut blank = Cell::default();
    blank.c = ' ';
    blank.bg = cell.bg;
    blank
}

/// The low bits of an image id that a placeholder's foreground color encodes: 24 bits for a
/// true color, 8 bits for a 256-color index. Named colors carry no id.
fn image_id_from_color(color: Color) -> Option<u32> {
    match color {
        Color::Spec(rgb) => {
            Some((u32::from(rgb.r) << 16) | (u32::from(rgb.g) << 8) | u32::from(rgb.b))
        }
        Color::Indexed(index) => Some(u32::from(index)),
        Color::Named(_) => None,
    }
}

/// A placeholder cell as read from the grid, before missing values are filled in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaceholderCell {
    /// The row on screen, in the renderer's display rows.
    pub display_row: usize,
    /// The column on screen.
    pub col: usize,
    /// Low bits of the image id, from the foreground color.
    pub id_low: u32,
    /// The image row from the first diacritic.
    pub image_row: Option<u32>,
    /// The image column from the second diacritic.
    pub image_col: Option<u32>,
    /// The most significant byte of the image id from the third diacritic.
    pub id_high: Option<u32>,
}

impl PlaceholderCell {
    /// Reads a placeholder cell. Returns None if the cell is not a placeholder or its color
    /// names no image.
    pub fn from_cell(cell: &Cell, display_row: usize, col: usize) -> Option<Self> {
        if !is_placeholder_cell(cell) {
            return None;
        }
        let id_low = image_id_from_color(cell.fg)?;
        let mut values = [None; 3];
        if let CharOrStr::Str(content) = cell.raw_content() {
            // The first char is U+10EEEE itself; the next three may be diacritics. Like kitty,
            // stop at the first char that is not one.
            for (slot, c) in values.iter_mut().zip(content.chars().skip(1)) {
                match diacritic_value(c) {
                    Some(value) => *slot = Some(value),
                    None => break,
                }
            }
        }
        let [image_row, image_col, id_high] = values;
        Some(Self {
            display_row,
            col,
            id_low,
            image_row,
            image_col,
            id_high,
        })
    }
}

/// A rectangle of placeholder cells that shows one contiguous part of an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaceholderTile {
    /// The full image id.
    pub image_id: u32,
    /// The top display row of the rectangle.
    pub display_row: usize,
    /// The left column of the rectangle.
    pub col: usize,
    /// The width in cells.
    pub cols: usize,
    /// The height in cells.
    pub rows: usize,
    /// The image row shown in the top row of the rectangle.
    pub image_row: u32,
    /// The image column shown in the left column of the rectangle.
    pub image_col: u32,
}

/// A placeholder cell with every value known.
#[derive(Debug, Clone, Copy)]
struct ResolvedCell {
    display_row: usize,
    col: usize,
    id_low: u32,
    image_row: u32,
    image_col: u32,
    id_high: u32,
}

impl ResolvedCell {
    fn image_id(&self) -> u32 {
        // Only the low byte of the third diacritic's number counts.
        ((self.id_high & 0xFF) << 24) | (self.id_low & 0x00FF_FFFF)
    }
}

/// Fills in the values a cell leaves out, from the placeholder cell to its left, following the
/// kitty spec.
fn resolve_cell(cell: &PlaceholderCell, left: Option<&ResolvedCell>) -> ResolvedCell {
    // The cell to the left counts only if it is right next to this one and has the same color.
    let left = left.filter(|left| {
        left.display_row == cell.display_row
            && left.col.checked_add(1) == Some(cell.col)
            && left.id_low == cell.id_low
    });
    let (image_row, image_col, id_high) = match (cell.image_row, cell.image_col, cell.id_high) {
        (None, _, _) => match left {
            Some(left) => (
                left.image_row,
                left.image_col.saturating_add(1),
                left.id_high,
            ),
            None => (0, 0, 0),
        },
        (Some(row), None, _) => match left.filter(|left| left.image_row == row) {
            Some(left) => (row, left.image_col.saturating_add(1), left.id_high),
            None => (row, 0, 0),
        },
        (Some(row), Some(col), None) => match left
            .filter(|left| left.image_row == row && left.image_col.checked_add(1) == Some(col))
        {
            Some(left) => (row, col, left.id_high),
            None => (row, col, 0),
        },
        (Some(row), Some(col), Some(high)) => (row, col, high),
    };
    ResolvedCell {
        display_row: cell.display_row,
        col: cell.col,
        id_low: cell.id_low,
        image_row,
        image_col,
        id_high,
    }
}

/// Groups placeholder cells into rectangles. `cells` must be in screen order: by row, then by
/// column. Cells in a row join a tile when they show the next column of the same image row;
/// rows join a tile when they show the next image row over the same columns.
pub fn resolve_tiles(cells: &[PlaceholderCell]) -> Vec<PlaceholderTile> {
    // First, horizontal runs.
    let mut runs: Vec<PlaceholderTile> = Vec::new();
    let mut left: Option<ResolvedCell> = None;
    for cell in cells {
        let resolved = resolve_cell(cell, left.as_ref());
        left = Some(resolved);

        if let Some(run) = runs.last_mut()
            && run.image_id == resolved.image_id()
            && run.display_row == resolved.display_row
            && run.image_row == resolved.image_row
            && run.col.checked_add(run.cols) == Some(resolved.col)
            && u32::try_from(run.cols)
                .ok()
                .and_then(|cols| run.image_col.checked_add(cols))
                == Some(resolved.image_col)
        {
            run.cols += 1;
            continue;
        }

        if runs.len() >= MAX_TILES {
            break;
        }
        runs.push(PlaceholderTile {
            image_id: resolved.image_id(),
            display_row: resolved.display_row,
            col: resolved.col,
            cols: 1,
            rows: 1,
            image_row: resolved.image_row,
            image_col: resolved.image_col,
        });
    }

    // Then join runs that continue a tile from the row above.
    let mut tiles: Vec<PlaceholderTile> = Vec::new();
    for run in runs {
        let continues = tiles.iter_mut().rev().find(|tile| {
            tile.image_id == run.image_id
                && tile.col == run.col
                && tile.cols == run.cols
                && tile.image_col == run.image_col
                && tile.display_row.checked_add(tile.rows) == Some(run.display_row)
                && u32::try_from(tile.rows)
                    .ok()
                    .and_then(|rows| tile.image_row.checked_add(rows))
                    == Some(run.image_row)
        });
        match continues {
            Some(tile) => tile.rows += 1,
            None => tiles.push(run),
        }
    }
    tiles
}

/// The most cells to the left of a cell that [`image_id_at`] reads. Missing values are filled
/// in from the left, so a lookup has to read back to where the run of placeholders starts; this
/// bounds the work for one mouse move.
pub const MAX_LOOKUP_CELLS: usize = MAX_TILES - 1;

/// The image id that the placeholder cell at `col` of a row shows, or None if that cell is not
/// a placeholder. `cell_at` gives the cell at a column of the row. Values the cell leaves out are
/// filled in from the placeholder cells to its left, as when drawing.
pub fn image_id_at<'a>(col: usize, cell_at: impl Fn(usize) -> Option<&'a Cell>) -> Option<u32> {
    let read = |col: usize| cell_at(col).and_then(|cell| PlaceholderCell::from_cell(cell, 0, col));
    let target = read(col)?;
    let mut cells = vec![target];
    let mut start = col;
    while start > 0 && cells.len() <= MAX_LOOKUP_CELLS {
        let Some(cell) = read(start - 1) else {
            break;
        };
        cells.push(cell);
        start -= 1;
    }
    cells.reverse();
    resolve_tiles(&cells)
        .last()
        .filter(|tile| tile.col <= col && col < tile.col.saturating_add(tile.cols))
        .map(|tile| tile.image_id)
}

/// Where to draw the image of one tile.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TileGeometry {
    /// Where the whole image goes: fit into its virtual placement's box of cells, keeping its
    /// aspect ratio, centered.
    pub image_rect: RectF,
    /// The tile's cells: only this part of the image is drawn.
    pub clip_rect: RectF,
}

/// Works out where a tile's image goes, the way kitty does: the image is fit into a box of
/// `placement.cols` x `placement.rows` cells (worked out from the image's size when 0),
/// keeping its aspect ratio and centered, and the tile shows the part of that box at its image
/// row and column. Returns None if the tile shows none of the image.
pub fn tile_geometry(
    tile: &PlaceholderTile,
    image_size: Vector2F,
    placement: &KittyVirtualPlacement,
    cell_size: Vector2F,
    grid_origin: Vector2F,
) -> Option<TileGeometry> {
    let (image_width, image_height) = (image_size.x(), image_size.y());
    let (cell_width, cell_height) = (cell_size.x(), cell_size.y());
    let sizes = [image_width, image_height, cell_width, cell_height];
    if sizes.iter().any(|size| !size.is_finite() || *size <= 0.) {
        return None;
    }

    let box_cells = |cells: u32, image: f32, cell: f32| -> f32 {
        let cells = if cells == 0 {
            (image / cell).ceil() as u32
        } else {
            cells
        };
        cells.clamp(1, MAX_BOX_CELLS) as f32
    };
    let box_width = box_cells(placement.cols, image_width, cell_width) * cell_width;
    let box_height = box_cells(placement.rows, image_height, cell_height) * cell_height;

    let (scale, offset) = if image_width * box_height > image_height * box_width {
        // Wider than the box: fit the width, center vertically.
        let scale = box_width / image_width;
        (scale, vec2f(0., (box_height - image_height * scale) / 2.))
    } else {
        // Taller than the box: fit the height, center horizontally.
        let scale = box_height / image_height;
        (scale, vec2f((box_width - image_width * scale) / 2., 0.))
    };

    let box_origin = grid_origin
        + vec2f(
            (tile.col as f32 - tile.image_col as f32) * cell_width,
            (tile.display_row as f32 - tile.image_row as f32) * cell_height,
        );
    let image_rect = RectF::new(box_origin + offset, image_size * scale);
    let clip_rect = RectF::new(
        grid_origin
            + vec2f(
                tile.col as f32 * cell_width,
                tile.display_row as f32 * cell_height,
            ),
        vec2f(
            tile.cols as f32 * cell_width,
            tile.rows as f32 * cell_height,
        ),
    );
    let visible = image_rect.intersection(clip_rect)?;
    if visible.width() <= 0. || visible.height() <= 0. {
        return None;
    }
    Some(TileGeometry {
        image_rect,
        clip_rect,
    })
}

#[cfg(test)]
#[path = "kitty_placeholder_tests.rs"]
mod tests;
