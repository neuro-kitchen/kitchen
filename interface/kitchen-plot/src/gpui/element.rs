//! Pieces of the view: the frame as an image, the axes as text, the lasso as a path.

use std::sync::Arc;

use gpui_kit::{
    AnyElement, Bounds, Hsla, IntoElement, ParentElement as _, Pixels, RenderImage, Styled as _, canvas, div, point,
    px, relative,
};
use smallvec::SmallVec;

use crate::axes::{Label, Margins};

/// A frame as an image GPUI shows (its BGRA bytes as they are).
pub fn to_image(frame: crate::Frame) -> Option<Arc<RenderImage>> {
    let (w, h) = (frame.width, frame.height);
    let buffer = image::RgbaImage::from_raw(w, h, frame.into_bgra())?;
    let frames: SmallVec<[image::Frame; 1]> = SmallVec::from_elem(image::Frame::new(buffer), 1);
    Some(Arc::new(RenderImage::new(frames)))
}

/// A plot pixel as a GPUI colour.
pub fn hsla(p: crate::Pixel) -> Hsla {
    gpui_kit::rgb(((p.r as u32) << 16) | ((p.g as u32) << 8) | p.b as u32).into()
}

/// The y values, right-aligned in the left margin.
pub fn y_axis(labels: Vec<Label>, margins: Margins, muted: Hsla) -> AnyElement {
    div()
        .relative()
        .w(px(margins.left))
        .flex_none()
        .h_full()
        .children(labels.into_iter().map(move |l| {
            div().absolute().right(px(6.)).top(relative(l.at)).mt(px(-7.)).text_xs().text_color(muted).child(l.text)
        }))
        .into_any_element()
}

/// The x values under the plot.
pub fn x_axis(labels: Vec<Label>, margins: Margins, muted: Hsla) -> AnyElement {
    div()
        .relative()
        .h(px(16.))
        .flex_none()
        .ml(px(margins.left))
        .mr(px(margins.right))
        .children(
            labels.into_iter().map(move |l| {
                div().absolute().left(relative(l.at)).ml(px(-12.)).text_xs().text_color(muted).child(l.text)
            }),
        )
        .into_any_element()
}

/// The lasso (fractions of the plot) as a closed line over it.
pub fn lasso_path(path: Vec<(f32, f32)>, color: Hsla) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |b: Bounds<Pixels>, _, window, _| {
            if path.len() < 2 {
                return;
            }
            let at = |(x, y): (f32, f32)| point(b.origin.x + b.size.width * x, b.origin.y + b.size.height * y);
            let mut builder = gpui_kit::PathBuilder::stroke(px(1.5));
            builder.move_to(at(path[0]));
            for &p in &path[1..] {
                builder.line_to(at(p));
            }
            builder.line_to(at(path[0]));
            if let Ok(p) = builder.build() {
                window.paint_path(p, color);
            }
        },
    )
    .absolute()
    .size_full()
    .into_any_element()
}
