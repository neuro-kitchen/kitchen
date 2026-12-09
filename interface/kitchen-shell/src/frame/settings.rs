//! The Settings window: its list on the left (Appearance and the app's sections, in groups:
//! General, the app's own groups, People, About last), the chosen page on the right. Pages are
//! groups of settings (kitchen-ui's [`setting`] rows: the name and one line of help on the left,
//! the control on the right).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement as _, SharedString, Styled as _, Window, div, px};
use kitchen_ui::theme;
use kitchen_ui::widgets::{MenuSelect, setting, setting_group, stepper};

use super::Shell;
use super::dialog::{Close, dialog, nav_group, nav_row};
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
        let me = cx.entity().downgrade();
        let list = self.nav().into_iter().map(|n| match n {
            Nav::Group(g) => nav_group(&g),
            Nav::Page(i, t, icon) => {
                let me = me.clone();
                nav_row(
                    SharedString::from(format!("settings-section-{i}")),
                    t,
                    icon,
                    i == section,
                    move |_, window, cx| {
                        let _ = me.update(cx, |s, cx| s.show_settings(Some(i), window, cx));
                    },
                )
                .into_any_element()
            }
        });
        let shut = me.clone();
        let close: Close = Rc::new(move |window, cx| {
            let _ = shut.update(cx, |s, cx| s.show_settings(None, window, cx));
        });
        dialog("settings", "Settings", IconName::Settings, list.collect::<Vec<_>>(), title, body, close)
    }
}
