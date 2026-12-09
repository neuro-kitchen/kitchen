//! Frames with what is on them: a video or an image stack (calcium imaging, a z-stack) at the
//! clock's moment, with keypoints and their skeleton, ROIs and masks drawn over it in their
//! instances' colours; selected instances stand out. The video part is [`VideoView`]; this view
//! keeps the overlay layers and redraws them when the selection changes.

pub mod overlays;
pub mod stack;

use gpui_kit::{Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, Subscription, Window, div};
use kitchen_scene::EntityId;

use crate::selection::SelectionModel;
use crate::video_view::VideoView;
pub use overlays::{Keypoint, KeypointTrack, MaskTrack, OverlayLayer, Roi};
pub use stack::{ImageStack, StackFrames};

pub struct FrameView {
    video: Entity<VideoView>,
    layers: Vec<OverlayLayer>,
    selection: Entity<SelectionModel>,
    /// The entity the overlays' instances belong to.
    entity: Option<EntityId>,
    _subs: Vec<Subscription>,
}

impl FrameView {
    pub fn new(
        video: Entity<VideoView>,
        selection: Entity<SelectionModel>,
        entity: Option<EntityId>,
        cx: &mut Context<Self>,
    ) -> Self {
        let subs = vec![cx.subscribe(&selection, |this: &mut Self, _, _, cx| this.install(cx))];
        Self { video, layers: Vec::new(), selection, entity, _subs: subs }
    }

    pub fn video(&self) -> &Entity<VideoView> {
        &self.video
    }

    /// Adds an overlay layer (drawn over the ones before).
    pub fn add_layer(&mut self, layer: OverlayLayer, cx: &mut Context<Self>) {
        self.layers.push(layer);
        self.install(cx);
    }

    pub fn clear_layers(&mut self, cx: &mut Context<Self>) {
        self.layers.clear();
        self.install(cx);
    }

    /// Puts the layers on the video for the current selection.
    fn install(&mut self, cx: &mut Context<Self>) {
        let selected = self.entity.map(|e| self.selection.read(cx).get().instances_of(e)).unwrap_or_default();
        let palette = kitchen_plot::Palette::of(kitchen_ui::theme::is_dark());
        let overlays: Vec<_> = self.layers.iter().map(|l| overlays::overlay(l, &selected, palette)).collect();
        self.video.update(cx, |v, cx| {
            v.clear_overlays(cx);
            for o in overlays {
                v.add_overlay(o, cx);
            }
        });
    }
}

impl Render for FrameView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.video.clone())
    }
}
