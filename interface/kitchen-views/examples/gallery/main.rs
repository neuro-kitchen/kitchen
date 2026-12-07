//! The views together on one made-up session: a video of a moving animal with its keypoints,
//! its path up to the clock (a chart bound to time), traces, a raster, a spectrogram and an
//! events lane, all on one clock and one selection. Click a raster row to select a unit; the
//! wheel zooms time; double-click the events lane to mark a bout; space plays.
//!
//! `cargo run -p kitchen-views --example gallery`

mod data;
mod view;

use gpui_kit::{AppContext as _, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use kitchen_ui::icons::AppAssets;

fn main() {
    gpui_kit::application().with_assets(AppAssets::new()).run(move |cx| {
        gpui_kit::init(cx);
        kitchen_ui::theme::apply(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions { title: Some("kitchen-views gallery".into()), ..Default::default() }),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1440.), px(900.)), cx))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| view::Gallery::new(window, cx)))
            .expect("failed to open the gallery window");
        cx.activate(true);
    });
}
