//! Every channel a row, coloured by its peak |amplitude| per column (squared for contrast:
//! noise stays dark, spikes stand out); a pixel row shows the strongest channel it covers.

use kitchen_plot::raster::Canvas;

use crate::time_panel::lane::LaneRequest;

/// `values` (`rows × width` envelopes) normalised by `norm` (1 / amplitude filling the scale).
pub fn draw(canvas: &mut Canvas, req: &LaneRequest, values: &[[f32; 2]], rows: usize, norm: f32) {
    let (w, h) = (canvas.width, canvas.height);
    if rows == 0 {
        return;
    }
    let heat: Vec<f32> = values
        .iter()
        .map(|&[mn, mx]| if mn.is_finite() { (mn.abs().max(mx.abs()) * norm).min(1.0).powi(2) } else { 0.0 })
        .collect();
    let table = req.palette.heat_table();
    let mut band = vec![0.0f32; w];
    for y in 0..h {
        let c0 = y * rows / h;
        let c1 = ((y + 1) * rows / h).max(c0 + 1).min(rows);
        // The strongest channel per column over the rows this pixel row covers
        band.copy_from_slice(&heat[c0 * w..(c0 + 1) * w]);
        for c in c0 + 1..c1 {
            for (b, &v) in band.iter_mut().zip(&heat[c * w..(c + 1) * w]) {
                *b = b.max(v);
            }
        }
        let row = &mut canvas.pixels[y * w..(y + 1) * w];
        for (p, &v) in row.iter_mut().zip(&band) {
            *p = table[(v.clamp(0.0, 1.0) * 255.0) as usize];
        }
    }
}
