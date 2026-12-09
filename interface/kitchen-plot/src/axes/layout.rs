//! Space around a chart's plot area for the axes (logical px).

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Margins {
    pub left: f32,
    pub bottom: f32,
    pub top: f32,
    pub right: f32,
}

impl Margins {
    /// A single chart: values on the left, values and the axis name under it.
    pub const CHART: Margins = Margins { left: 52., bottom: 30., top: 8., right: 10. };
    /// A grid: the cells' titles carry what each is; x values under the grid only.
    pub const GRID: Margins = Margins { left: 12., bottom: 30., top: 8., right: 10. };

    pub fn for_cells(cells: usize) -> Margins {
        if cells > 1 { Margins::GRID } else { Margins::CHART }
    }
}
