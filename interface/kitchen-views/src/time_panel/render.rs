//! The panel's layout: each lane a row (its name column, its image, the cursor across it), the
//! time axis under them.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, img, px, relative,
};
use kitchen_ui::theme::color;

use super::axis::time_labels;
use super::{LABEL_W, TimePanel};

impl Render for TimePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let range = self.visible(cx);
        let palette = kitchen_plot::Palette::of(kitchen_ui::theme::is_dark());
        self.request_draws(palette, range, cx);
        let cursor = self.clock.read(cx).position();
        let at = ((cursor - range.start) / (range.end - range.start).max(1e-12)) as f32;
        let (muted, text, line) = (color::text_muted(), color::text(), color::accent());
        let me = cx.entity().downgrade();
        let rows = self.lanes.iter().enumerate().map(|(i, l)| {
            let bounds = l.bounds.clone();
            let me = me.clone();
            let plot = div()
                .id(("lane", i))
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .on_scroll(cx.listener(move |this, e, _, cx| this.on_scroll(i, e, cx)))
                .on_mouse_down(
                    gpui_kit::MouseButton::Left,
                    cx.listener(move |this, e, w, cx| this.on_down(i, e, w, cx)),
                )
                .on_mouse_move(cx.listener(move |this, e, _, cx| this.on_move(i, e, cx)))
                .on_mouse_up(gpui_kit::MouseButton::Left, cx.listener(move |this, e, _, cx| this.on_up(i, e, cx)))
                .child(
                    canvas(
                        move |b, _, cx| {
                            let resized = bounds.get().size != b.size;
                            bounds.set(b);
                            if resized {
                                let _ = me.update(cx, |_, cx| cx.notify());
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                )
                .children(l.image.clone().map(|i| img(i).absolute().top_0().left_0().size_full()))
                .when_some((0.0..=1.0).contains(&at).then_some(at), |d, at| {
                    d.child(div().absolute().top_0().bottom_0().left(relative(at)).w(px(1.)).bg(line))
                });
            let labels = l.lane.row_labels();
            let dense = labels.len() as f32 * 12.0 > l.height;
            let names = div()
                .relative()
                .w(px(LABEL_W))
                .flex_none()
                .h_full()
                .px_2()
                .border_r_1()
                .border_color(color::border())
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(text)
                        .truncate()
                        .child(SharedString::from(l.title.clone())),
                )
                .children(labels.into_iter().filter(move |_| !dense).map(move |(f, name)| {
                    div().absolute().right(px(6.)).top(relative(f)).mt(px(-6.)).text_xs().text_color(muted).child(name)
                }));
            h_flex().h(px(l.height)).flex_none().border_b_1().border_color(color::border()).child(names).child(plot)
        });
        let ticks = time_labels(range, 8);
        let axis = div().relative().h(px(18.)).flex_none().ml(px(LABEL_W)).children(ticks.into_iter().map(move |l| {
            div().absolute().left(relative(l.at)).ml(px(-14.)).text_xs().text_color(muted).child(l.text)
        }));
        v_flex()
            .id("time-panel")
            .size_full()
            .bg(color::canvas())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e, _, cx| this.on_key(e, cx)))
            .overflow_y_scroll()
            .children(rows)
            .child(axis)
    }
}
