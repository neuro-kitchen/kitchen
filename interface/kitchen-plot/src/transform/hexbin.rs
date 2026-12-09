//! Hexagon bins (as matplotlib's `hexbin`): two offset rectangular lattices, each point in the
//! nearer centre; pointy-top hexagons, regular when the axes have the grid's aspect.

/// The hexagon grid over `x × y`: `nx` hexagons across.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HexGrid {
    pub x0: f64,
    pub y0: f64,
    /// Lattice steps along x and y (data units).
    pub sx: f64,
    pub sy: f64,
}

impl HexGrid {
    /// `nx` hexagons across `x`, rows of `y` at `nx / √3`.
    pub fn new(x: (f64, f64), y: (f64, f64), nx: usize) -> Self {
        let nx = nx.max(1) as f64;
        let ny = (nx / 3f64.sqrt()).round().max(1.0);
        Self { x0: x.0, y0: y.0, sx: (x.1 - x.0).max(1e-12) / nx, sy: (y.1 - y.0).max(1e-12) / ny }
    }

    /// The centre of the hexagon holding `(x, y)`, in lattice units ×2 (integers, a key).
    pub fn key(&self, x: f64, y: f64) -> (i64, i64) {
        let (u, v) = ((x - self.x0) / self.sx, (y - self.y0) / self.sy);
        let (i1, j1) = (u.round(), v.round());
        let (i2, j2) = ((u - 0.5).round() + 0.5, (v - 0.5).round() + 0.5);
        let d1 = (u - i1).powi(2) + 3.0 * (v - j1).powi(2);
        let d2 = (u - i2).powi(2) + 3.0 * (v - j2).powi(2);
        let (i, j) = if d1 <= d2 { (i1, j1) } else { (i2, j2) };
        ((2.0 * i) as i64, (2.0 * j) as i64)
    }

    /// The centre of `key` in data units.
    pub fn centre(&self, (i2, j2): (i64, i64)) -> (f64, f64) {
        (self.x0 + i2 as f64 * 0.5 * self.sx, self.y0 + j2 as f64 * 0.5 * self.sy)
    }

    /// The hexagon around `key`'s centre.
    pub fn hexagon(&self, key: (i64, i64)) -> Vec<(f32, f32)> {
        const CORNERS: [(f64, f64); 6] = [
            (0.0, 1.0 / 3.0),
            (-0.5, 1.0 / 6.0),
            (-0.5, -1.0 / 6.0),
            (0.0, -1.0 / 3.0),
            (0.5, -1.0 / 6.0),
            (0.5, 1.0 / 6.0),
        ];
        let (cx, cy) = self.centre(key);
        CORNERS.iter().map(|&(u, v)| ((cx + u * self.sx) as f32, (cy + v * self.sy) as f32)).collect()
    }
}

/// The count of `points` per hexagon of `grid` (non-empty ones), in key order.
pub fn counts(points: &[(f32, f32)], grid: &HexGrid) -> Vec<((i64, i64), u32)> {
    let mut map = std::collections::BTreeMap::<(i64, i64), u32>::new();
    for &(x, y) in points {
        if x.is_finite() && y.is_finite() {
            *map.entry(grid.key(x as f64, y as f64)).or_default() += 1;
        }
    }
    map.into_iter().collect()
}
