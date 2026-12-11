//! How a video is shown: its fit in the view (fit, fill, the original's pixels) and zoom, its
//! turn and flips, its brightness, contrast and gamma, and what is written over and under it.
//! [`VideoDisplay`] is plain data an app keeps with its session (serde); [`display_settings`] are
//! the Inspector sections that change it.
//!
//! Turns, flips and the levels are applied to a frame's pixels where it is made ready to draw
//! (the decoder's thread), so a turned video costs nothing more to draw; changing them redraws
//! the frames kept.

use std::rc::Rc;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::{AnyElement, App, Bounds, Entity, IntoElement, ParentElement as _, Pixels, Point, point, px};
use kitchen_ui::widgets::{Chip, Section, kind_chips, row, stepper};
use serde::{Deserialize, Serialize};

use super::VideoView;

/// How the picture sits in the view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VideoFit {
    /// All of it, as large as fits (bars on two sides).
    #[default]
    Fit,
    /// The whole view, cropping what does not fit.
    Fill,
    /// One pixel of the video on one pixel of the screen.
    Original,
}

/// A turn and flips: where a pixel of the video lands in the picture shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Orientation {
    /// Clockwise, in quarter turns (0–3).
    pub quarter_turns: u8,
    /// Mirrored left–right (before the turn).
    pub flip_h: bool,
    /// Mirrored top–bottom (before the turn).
    pub flip_v: bool,
}

impl Orientation {
    pub fn is_identity(&self) -> bool {
        *self == Self::default()
    }

    /// The picture's size for a video of `width` × `height`.
    pub fn size(&self, width: u32, height: u32) -> (u32, u32) {
        if self.quarter_turns % 2 == 1 { (height, width) } else { (width, height) }
    }

    /// Where the video's point `(x, y)` lands in the picture (a `width` × `height` video;
    /// continuous coordinates: a pixel spans `x..x + 1`).
    pub fn map(&self, x: f32, y: f32, width: u32, height: u32) -> (f32, f32) {
        let (w, h) = (width as f32, height as f32);
        let x = if self.flip_h { w - x } else { x };
        let y = if self.flip_v { h - y } else { y };
        match self.quarter_turns % 4 {
            1 => (h - y, x),
            2 => (w - x, h - y),
            3 => (y, w - x),
            _ => (x, y),
        }
    }

    /// `bgra` (`width` × `height`) turned and flipped; the new size with it.
    pub fn apply(&self, width: u32, height: u32, bgra: Vec<u8>) -> (u32, u32, Vec<u8>) {
        if self.is_identity() {
            return (width, height, bgra);
        }
        let (w, h) = (width as usize, height as usize);
        let (ow, oh) = self.size(width, height);
        let mut out = vec![0u8; bgra.len()];
        let src = bgra.as_chunks::<4>().0;
        let dst = out.as_chunks_mut::<4>().0;
        for y in 0..h {
            for x in 0..w {
                let sx = if self.flip_h { w - 1 - x } else { x };
                let sy = if self.flip_v { h - 1 - y } else { y };
                let (dx, dy) = match self.quarter_turns % 4 {
                    1 => (h - 1 - sy, sx),
                    2 => (w - 1 - sx, h - 1 - sy),
                    3 => (sy, w - 1 - sx),
                    _ => (sx, sy),
                };
                dst[dy * ow as usize + dx] = src[y * w + x];
            }
        }
        (ow, oh, out)
    }
}

/// Brightness, contrast and gamma, applied to the colour channels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Levels {
    /// Added, −1..1 (0: as recorded).
    pub brightness: f32,
    /// Around mid grey, 0..3 (1: as recorded).
    pub contrast: f32,
    /// 0.2..3 (1: as recorded; above 1 lightens the shadows).
    pub gamma: f32,
}

impl Default for Levels {
    fn default() -> Self {
        Self { brightness: 0.0, contrast: 1.0, gamma: 1.0 }
    }
}

impl Levels {
    pub fn is_identity(&self) -> bool {
        *self == Self::default()
    }

    /// The value each byte becomes.
    pub fn table(&self) -> [u8; 256] {
        let mut t = [0u8; 256];
        for (i, v) in t.iter_mut().enumerate() {
            let x = i as f32 / 255.0;
            let x = x.max(0.0).powf(1.0 / self.gamma.max(0.05));
            let x = (x - 0.5) * self.contrast + 0.5 + self.brightness;
            *v = (x.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
        t
    }

    /// `bgra`'s colour channels through [`Self::table`] (alpha kept).
    pub fn apply(&self, bgra: &mut [u8]) {
        if self.is_identity() {
            return;
        }
        let t = self.table();
        for px in bgra.as_chunks_mut::<4>().0 {
            px[0] = t[px[0] as usize];
            px[1] = t[px[1] as usize];
            px[2] = t[px[2] as usize];
        }
    }
}

/// How a video is shown (kept with an app's session).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoDisplay {
    pub fit: VideoFit,
    /// Times the fit's size (1: as fitted), 0.25..8.
    pub zoom: f32,
    pub orientation: Orientation,
    pub levels: Levels,
    /// The frame number and time written over the picture.
    pub frame_overlay: bool,
    /// The status line under it.
    pub status_line: bool,
}

impl Default for VideoDisplay {
    fn default() -> Self {
        Self {
            fit: VideoFit::Fit,
            zoom: 1.0,
            orientation: Orientation::default(),
            levels: Levels::default(),
            frame_overlay: false,
            status_line: true,
        }
    }
}

impl VideoDisplay {
    /// Whether the pixels of a frame change (its turn, flips or levels): the frames kept are made
    /// again when this does.
    pub fn changes_pixels(&self, other: &Self) -> bool {
        self.orientation != other.orientation || self.levels != other.levels
    }

    /// `bgra` (`width` × `height`) as shown: levels, then turn and flips. The new size with it.
    pub fn apply(&self, width: u32, height: u32, mut bgra: Vec<u8>) -> (u32, u32, Vec<u8>) {
        self.levels.apply(&mut bgra);
        self.orientation.apply(width, height, bgra)
    }

    /// Where a picture of `width` × `height` (already turned) is drawn in `bounds`: its origin
    /// and scale (view pixels per picture pixel). `scale_factor`: the window's (for
    /// [`VideoFit::Original`]).
    pub fn place(&self, bounds: Bounds<Pixels>, width: u32, height: u32, scale_factor: f32) -> (Point<Pixels>, f32) {
        let (bw, bh) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let (w, h) = (width.max(1) as f32, height.max(1) as f32);
        let fitted = match self.fit {
            VideoFit::Fit => (bw / w).min(bh / h),
            VideoFit::Fill => (bw / w).max(bh / h),
            VideoFit::Original => 1.0 / scale_factor.max(0.1),
        };
        let scale = fitted * self.zoom.clamp(0.25, 8.0);
        let (pw, ph) = (w * scale, h * scale);
        (point(bounds.origin.x + px((bw - pw) / 2.0), bounds.origin.y + px((bh - ph) / 2.0)), scale)
    }
}

/// `view`'s display as Inspector sections (a panel's caps titles, `label  control` rows), the
/// picture's levels first: PICTURE (brightness, contrast, gamma), SIZE (fit, zoom), ORIENTATION
/// (turn, mirror), SHOWN (frame stamp, status line).
pub fn display_settings(view: &Entity<VideoView>, cx: &App) -> Vec<AnyElement> {
    let d = *view.read(cx).display();
    let set = {
        let view = view.clone();
        Rc::new(move |f: &dyn Fn(&mut VideoDisplay), cx: &mut App| {
            view.update(cx, |v, cx| {
                let mut d = *v.display();
                f(&mut d);
                v.set_display(d, cx);
            })
        })
    };
    // `− value +`, each step `apply(display, ±1)`
    let step = |id: &'static str, value: String, apply: fn(&mut VideoDisplay, f32)| {
        let set = set.clone();
        stepper(id, value, move |dir, _, cx| set(&|d| apply(d, dir), cx))
    };
    let switch = |id: &'static str, label: &'static str, on: bool, apply: fn(&mut VideoDisplay, bool)| {
        let set = set.clone();
        Switch::new(id).checked(on).label(label).on_click(move |on, _, cx| {
            let on = *on;
            set(&|d| apply(d, on), cx)
        })
    };
    let chips =
        |id: &'static str, items: &[(&'static str, &'static str)], picked: &str, apply: fn(&mut VideoDisplay, &str)| {
            let set = set.clone();
            kind_chips(
                id,
                items.iter().map(|(k, l)| Chip::new(*k, *l)).collect(),
                Some(picked.to_string().into()),
                move |id, _, cx| {
                    let id = id.to_string();
                    set(&|d| apply(d, &id), cx)
                },
            )
        };
    let reset_picture = {
        let set = set.clone();
        Button::new("video-levels-reset")
            .ghost()
            .xsmall()
            .label("Reset")
            .on_click(move |_, _, cx| set(&|d| d.levels = Levels::default(), cx))
    };
    let l = d.levels;
    let fit = match d.fit {
        VideoFit::Fit => "fit",
        VideoFit::Fill => "fill",
        VideoFit::Original => "original",
    };
    let flips = match (d.orientation.flip_h, d.orientation.flip_v) {
        (true, true) => "both",
        (true, false) => "h",
        (false, true) => "v",
        _ => "none",
    };
    vec![
        Section::new("Picture")
            .extra(reset_picture)
            .child(row(
                "Brightness",
                step("video-brightness", format!("{:+.2}", l.brightness), |d, s| {
                    d.levels.brightness = (d.levels.brightness + 0.05 * s).clamp(-1.0, 1.0)
                }),
            ))
            .child(row(
                "Contrast",
                step("video-contrast", format!("{:.2}", l.contrast), |d, s| {
                    d.levels.contrast = (d.levels.contrast + 0.1 * s).clamp(0.0, 3.0)
                }),
            ))
            .child(row(
                "Gamma",
                step("video-gamma", format!("{:.2}", l.gamma), |d, s| {
                    d.levels.gamma = (d.levels.gamma + 0.1 * s).clamp(0.2, 3.0)
                }),
            ))
            .into_any_element(),
        Section::new("Size")
            .child(chips("video-fit", &[("fit", "Fit"), ("fill", "Fill"), ("original", "Original")], fit, |d, id| {
                d.fit = match id {
                    "fill" => VideoFit::Fill,
                    "original" => VideoFit::Original,
                    _ => VideoFit::Fit,
                }
            }))
            .child(row(
                "Zoom",
                step("video-zoom", format!("{:.2}×", d.zoom), |d, s| {
                    d.zoom = (d.zoom * 2f32.powf(0.25 * s)).clamp(0.25, 8.0)
                }),
            ))
            .into_any_element(),
        Section::new("Orientation")
            .child(row(
                "Turn",
                chips(
                    "video-turn",
                    &[("0", "0°"), ("1", "90°"), ("2", "180°"), ("3", "270°")],
                    &d.orientation.quarter_turns.to_string(),
                    |d, id| d.orientation.quarter_turns = id.parse().unwrap_or(0),
                ),
            ))
            .child(row(
                "Mirror",
                chips(
                    "video-flip",
                    &[("none", "None"), ("h", "↔"), ("v", "↕"), ("both", "Both")],
                    flips,
                    |d, id| {
                        (d.orientation.flip_h, d.orientation.flip_v) = match id {
                            "h" => (true, false),
                            "v" => (false, true),
                            "both" => (true, true),
                            _ => (false, false),
                        }
                    },
                ),
            ))
            .into_any_element(),
        Section::new("Shown")
            .child(switch("video-overlay", "Frame and time over the picture", d.frame_overlay, |d, on| {
                d.frame_overlay = on
            }))
            .child(switch("video-status", "Status line", d.status_line, |d, on| d.status_line = on))
            .into_any_element(),
    ]
}

#[cfg(test)]
mod tests {
    use gpui_kit::size;

    use super::*;

    #[test]
    fn a_turned_picture_and_its_points_agree() {
        // 3 × 2, each pixel its own value
        let bgra: Vec<u8> = (0..6u8).flat_map(|i| [i, i, i, 255]).collect();
        for q in 0..4 {
            for (fh, fv) in [(false, false), (true, false), (false, true), (true, true)] {
                let o = Orientation { quarter_turns: q, flip_h: fh, flip_v: fv };
                let (w, h, out) = o.apply(3, 2, bgra.clone());
                assert_eq!((w, h), o.size(3, 2));
                for y in 0..2 {
                    for x in 0..3 {
                        // The pixel's centre lands in the pixel it was moved to
                        let (mx, my) = o.map(x as f32 + 0.5, y as f32 + 0.5, 3, 2);
                        let at = (my.floor() as usize * w as usize + mx.floor() as usize) * 4;
                        assert_eq!(out[at], (y * 3 + x) as u8, "turn {q} flips {fh} {fv} at {x},{y}");
                    }
                }
            }
        }
    }

    #[test]
    fn levels_at_rest_change_nothing_and_fill_crops() {
        assert!(Levels::default().table().iter().enumerate().all(|(i, v)| *v as usize == i));
        let brighter = Levels { brightness: 0.2, ..Levels::default() };
        assert!(brighter.table()[100] > 100);
        let bounds = Bounds { origin: point(px(0.), px(0.)), size: size(px(200.), px(100.)) };
        let fill = VideoDisplay { fit: VideoFit::Fill, ..VideoDisplay::default() };
        let (origin, scale) = fill.place(bounds, 100, 100, 1.0);
        assert_eq!((f32::from(origin.y), scale), (-50.0, 2.0));
        let original = VideoDisplay { fit: VideoFit::Original, ..VideoDisplay::default() };
        assert_eq!(original.place(bounds, 100, 100, 2.0).1, 0.5, "one video pixel a screen pixel");
    }
}
