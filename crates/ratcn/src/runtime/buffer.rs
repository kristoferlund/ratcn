//! Copying paint laid out in a scratch buffer back onto the frame.

use ratatui::{
    buffer::{Buffer, CellDiffOption, CellWidth},
    layout::{Position, Rect},
};

/// Copy mapped cells through a destination clip, blanking a glyph that crosses
/// either side of it. The clip is the composite boundary, not the paint
/// rectangle: a style-only paint may touch part of an otherwise intact glyph.
pub(super) fn copy_cells(
    source: &Buffer,
    destination: &mut Buffer,
    positions: impl Iterator<Item = (Position, Position)>,
    clip: Rect,
) {
    let clip = clip.intersection(destination.area);
    for (from, to) in positions {
        if !clip.contains(to) {
            continue;
        }
        let Some(cell) = source.cell(from) else {
            continue;
        };
        // Ratatui resets the cell a wide glyph trails into, so on the left
        // edge the blank takes its style from the glyph that was cut.
        let cut = (to.x == clip.x)
            .then(|| source.cell((from.x.checked_sub(1)?, from.y)))
            .flatten()
            .filter(|glyph| glyph.cell_width() > 1);
        let target = &mut destination[to];
        *target = cut.unwrap_or(cell).clone();
        if cut.is_some() || cell.cell_width() > clip.right() - to.x {
            target.set_symbol(" ").set_diff_option(CellDiffOption::None);
        }
    }
}
