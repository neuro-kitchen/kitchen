//! The Settings window: its list on the left (Appearance and the app's sections, in groups:
//! General, the app's own groups, People, About last), the chosen page on the right. Pages are
//! groups of settings (kitchen-ui's [`setting`] rows: the name and one line of help on the left,
//! the control on the right).

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kitchen_ui::theme::{self, color};
use kitchen_ui::widgets::{MenuSelect, icon_button, setting, setting_group, stepper};

use super::Shell;
use super::render::PEOPLE;

/// A line of the list: a group's title, or a page (its index: 0 Appearance, then the app's
/// sections, then People).
enum Nav {
    Group(SharedString),
    Page(usize, SharedString, IconName),
}

impl Shell {
    fn appearance(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = theme::look();
        let me = cx.entity().downgrade();
        let mode = MenuSelect::new(
            "settings-theme",
            vec!["Dark".into(), "Light".into()],
            Some(if look.dark { 0 } else { 1 }),
            move |i, _, cx| {
                let _ = me.update(cx, |s, cx| s.set_look(theme::look().with_dark(i == 0), cx));
            },
        );
        let me = cx.entity().downgrade();
        let size = stepper("settings-text", format!("{} px", look.font_size), move |step, _, cx| {
            let _ = me.update(cx, |s, cx| {
                let l = theme::look();
                s.set_look(l.with_font_size(l.font_size + step), cx)
            });
        });
        setting_group(
            None,
            [
                setting("Theme", "Dark or light, for every view", div().w(px(160.)).child(mode)),
                setting(
                    "Accent",
                    format!("{}'s by default; any colour is adjusted until text on it passes contrast", self.app_name),
                    self.accent.clone(),
                ),
                setting("Text size", "Every view's text", size),
            ],
        )
        .into_any_element()
    }

    /// The list in order: General (Appearance, sections without a group), the app's groups,
    /// People, then About.
    fn nav(&self) -> Vec<Nav> {
        let is_about = |t: &SharedString| t.as_ref() == "About";
        let mut out = vec![Nav::Group("General".into()), Nav::Page(0, "Appearance".into(), IconName::Palette)];
        let page = |i: usize| Nav::Page(i + 1, self.sections[i].title.clone(), self.sections[i].icon);
        for (i, s) in self.sections.iter().enumerate() {
            if s.group.is_none() && !is_about(&s.title) {
                out.push(page(i));
            }
        }
        let mut groups: Vec<SharedString> = Vec::new();
        for s in &self.sections {
            if let Some(g) = &s.group
                && !groups.contains(g)
                && !is_about(&s.title)
            {
                groups.push(g.clone());
            }
        }
        for g in groups {
            out.push(Nav::Group(g.clone()));
            for (i, s) in self.sections.iter().enumerate() {
                if s.group.as_ref() == Some(&g) && !is_about(&s.title) {
                    out.push(page(i));
                }
            }
        }
        if self.people.is_some() {
            out.push(Nav::Group("".into()));
            out.push(Nav::Page(self.sections.len() + 1, PEOPLE.into(), IconName::CircleUser));
        }
        if let Some(i) = self.sections.iter().position(|s| is_about(&s.title)) {
            out.push(Nav::Group("".into()));
            out.push(page(i));
        }
        out
    }

    pub(super) fn settings_view(&self, section: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let title: SharedString = match section {
            0 => "Appearance".into(),
            s if s <= self.sections.len() => self.sections[s - 1].title.clone(),
            _ => PEOPLE.into(),
        };
        let body = match (&self.people, section) {
            (_, 0) => self.appearance(cx),
            (Some(people), s) if s == self.sections.len() + 1 => people.update(cx, |p, cx| p.body(cx)),
            (_, s) => (self.sections[s - 1].body)(window, cx),
        };
        let close = cx.entity().downgrade();
        let list = v_flex()
            .id("settings-list")
            .w(px(200.))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .gap(px(1.))
            .p(px(theme::SM))
            .border_r_1()
            .border_color(color::border())
            .children(self.nav().into_iter().map(|n| match n {
                Nav::Group(g) if g.is_empty() => {
                    div().my(px(theme::XS)).mx(px(theme::XS)).h(px(1.)).bg(color::border()).into_any_element()
                }
                Nav::Group(g) => div()
                    .px(px(theme::SM))
                    .pt(px(theme::SM))
                    .pb(px(2.))
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color::text_muted())
                    .child(g.to_uppercase())
                    .into_any_element(),
                // A row of its own (not a button: its label stays at the left)
                Nav::Page(i, t, icon) => h_flex()
                    .id(SharedString::from(format!("settings-section-{i}")))
                    .w_full()
                    .gap(px(theme::SM))
                    .px(px(theme::SM))
                    .py(px(5.))
                    .items_center()
                    .rounded(px(theme::RADIUS))
                    .text_sm()
                    .cursor_pointer()
                    .hover(|d| d.bg(color::hover()))
                    .when(i == section, |d| d.bg(color::control()).font_weight(FontWeight::SEMIBOLD))
                    .child(Icon::new(icon).small().text_color(color::text_muted()))
                    .child(t)
                    .on_click(cx.listener(move |this, _, window, cx| this.show_settings(Some(i), window, cx)))
                    .into_any_element(),
            }));
        div()
            .id("settings-backdrop")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p(px(theme::XL))
            .bg(gpui_kit::black().opacity(0.35))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.show_settings(None, window, cx)))
            .child(
                v_flex()
                    .id("settings")
                    .occlude()
                    .w_full()
                    .max_w(px(880.))
                    .h_full()
                    .max_h(px(640.))
                    .rounded(px(theme::RADIUS_LG))
                    .border_1()
                    .border_color(color::border())
                    .bg(color::raised())
                    .text_color(color::text())
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        h_flex()
                            .flex_none()
                            .gap(px(theme::SM))
                            .px(px(theme::LG))
                            .py(px(theme::SM))
                            .items_center()
                            .border_b_1()
                            .border_color(color::border())
                            .child(Icon::new(IconName::Settings).small())
                            .child(div().flex_1().text_base().font_weight(FontWeight::SEMIBOLD).child("Settings"))
                            .child(icon_button("settings-close", IconName::Close, "Close (Esc)").on_click(
                                move |_, window, cx| {
                                    let _ = close.update(cx, |s, cx| s.show_settings(None, window, cx));
                                },
                            )),
                    )
                    .child(
                        h_flex().flex_1().min_h_0().items_start().child(list).child(
                            v_flex()
                                .id("settings-body")
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .overflow_y_scroll()
                                .p(px(theme::LG))
                                .gap(px(theme::MD))
                                .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child(title))
                                .child(body),
                        ),
                    ),
            )
            .into_any_element()
    }
}
