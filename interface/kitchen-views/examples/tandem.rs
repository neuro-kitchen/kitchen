//! A recording and its video on one clock, from a project folder: `project.dspk.json` lists the
//! recording (an NWB Zarr) and the video among its results. The video above, the recording's
//! traces (32 of its channels) and every channel as a heat map below; moving the clock moves
//! both. Space plays, ←/→ step a frame, the wheel zooms time.
//!
//! `cargo run --profile validate -p kitchen-views --features store --example tandem -- [folder]`
//! (default: `datasets/videos` beside kitchen).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, TitlebarOptions, Window, WindowBounds, WindowOptions, div, px, size,
};
use kitchen_contract::Format;
use kitchen_scene::{Archetype, EntityEntry, EntityPath, Scene, Storage};
use kitchen_scene_store::Store;
use kitchen_services::project::{ProjectFile, ProjectLayout};
use kitchen_time::Alignment;
use kitchen_ui::icons::AppAssets;
use kitchen_ui::theme::color;
use kitchen_views::time_panel::{Lane, StoreTraces, TraceLane, TraceMode};
use kitchen_views::{Clock, SelectionModel, TimePanel, VideoView};

/// What the project lists: the recording, its NWB series and the video.
struct Opened {
    store: Arc<Store>,
    series: EntityPath,
    video: PathBuf,
    cache: PathBuf,
}

fn open(folder: &Path) -> Result<Opened, String> {
    let layout = ProjectLayout::new(folder, "dspk");
    let project =
        ProjectFile::read(&layout).ok_or_else(|| format!("{}: no project file", layout.project_file().display()))?;
    let recording =
        project.results_of(&layout, "recording").pop().ok_or("the project lists no recording among its results")?;
    let video = project
        .results_of(&layout, "video")
        .pop()
        .or_else(|| {
            project
                .data
                .iter()
                .map(|d| ProjectFile::resolve(&layout, &d.path))
                .find(|p| p.extension().is_some_and(|e| e == "mp4"))
        })
        .ok_or("the project lists no video")?;
    let rel = ProjectFile::relative(&layout, &recording).to_string_lossy().into_owned();
    let series = EntityPath::parse("/ephys/raw").map_err(|e| e.to_string())?;
    let mut scene = Scene::new(&project.name);
    let storage = Storage {
        format: Format::parse("nwb-zarr").map_err(|e| e.to_string())?,
        path: rel,
        array: Some("/acquisition/raw/data".into()),
    };
    scene.add(EntityEntry::new(series.clone(), Archetype::Series, "signal", storage)).map_err(|e| e.to_string())?;
    let store = Store::new(folder, scene).map_err(|e| e.to_string())?;
    Ok(Opened { store: Arc::new(store), series, video, cache: layout.cache_dir() })
}

struct Tandem {
    clock: Entity<Clock>,
    video: Option<Entity<VideoView>>,
    panel: Option<Entity<TimePanel>>,
    error: Option<String>,
}

impl Tandem {
    fn new(folder: &Path, cx: &mut Context<Self>) -> Self {
        let clock = cx.new(|_| Clock::new());
        let selection = cx.new(|_| SelectionModel::new());
        let mut this = Self { clock: clock.clone(), video: None, panel: None, error: None };
        let opened = match open(folder) {
            Ok(o) => o,
            Err(e) => {
                this.error = Some(e);
                return this;
            }
        };
        match kitchen_views::video::open_with(&opened.video, None, Some(&opened.cache)) {
            Ok(source) => {
                let cache = opened.cache.clone();
                this.video = Some(cx.new(|cx| {
                    let mut v = VideoView::new(source, clock.clone(), Alignment::identity(), cx);
                    // Under a millisecond while the cursor moves: the proxy, made once in the cache
                    v.use_proxy(cache, cx);
                    v
                }));
            }
            Err(e) => this.error = Some(e.to_string()),
        }
        match StoreTraces::new(opened.store, opened.series) {
            Ok(traces) => {
                let traces: Arc<dyn kitchen_views::time_panel::TraceSource> = Arc::new(traces);
                let n = traces.channels();
                let mut some = TraceLane::new(traces.clone());
                some.channels = (0..n).step_by(n.div_ceil(32).max(1)).collect();
                let mut heat = TraceLane::new(traces);
                heat.mode = TraceMode::Heatmap;
                this.panel = Some(cx.new(|cx| {
                    let mut p = TimePanel::new(clock.clone(), selection, cx);
                    p.add_lane("Traces", Lane::Trace(some), cx);
                    p.add_lane("All channels", Lane::Trace(heat), cx);
                    p
                }));
            }
            Err(e) => this.error = Some(e.to_string()),
        }
        this
    }
}

impl Render for Tandem {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let play = div()
            .id("play")
            .px_3()
            .py_1()
            .rounded_md()
            .bg(color::control())
            .cursor_pointer()
            .text_sm()
            .child(if self.clock.read(cx).is_playing() { "Pause" } else { "Play" })
            .on_click(cx.listener(|this, _, _, cx| this.clock.update(cx, |c, cx| c.toggle_play(cx))));
        let at = format!("{:.4} s", self.clock.read(cx).position());
        v_flex()
            .size_full()
            .bg(color::panel())
            .text_color(color::text())
            .child(
                h_flex()
                    .h(px(40.))
                    .px_3()
                    .gap_3()
                    .items_center()
                    .child(play)
                    .child(div().text_sm().text_color(color::text_muted()).child(at))
                    .children(self.error.clone().map(|e| div().text_sm().text_color(color::danger()).child(e))),
            )
            .child(div().h(px(420.)).flex_none().children(self.video.clone()))
            .child(div().flex_1().min_h_0().children(self.panel.clone()))
    }
}

fn main() {
    let folder = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../datasets/videos"));
    gpui_kit::application().with_assets(AppAssets::new()).run(move |cx| {
        gpui_kit::init(cx);
        kitchen_ui::theme::apply(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions { title: Some("kitchen-views tandem".into()), ..Default::default() }),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1440.), px(960.)), cx))),
            ..Default::default()
        };
        let folder = folder.clone();
        gpui_kit::open_window(options, cx, move |_, cx| cx.new(|cx| Tandem::new(&folder, cx))).detach();
        cx.activate(true);
    });
}
