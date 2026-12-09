//! Programs: what the app can install and run beside itself (sorter programs, models), what is
//! installed and where. The app registers its pages ([`super::ProgramsPage`]: sorters for one
//! app, models for another); the frame draws the window, the list, and each page's install
//! folder with Open.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement as _, SharedString, Styled as _, Window, div, px};
use kitchen_ui::theme::{self, color, fonts};

use super::Shell;
use super::dialog::{Close, dialog, nav_row};

impl Shell {
    pub(super) fn programs_view(&self, page: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let me = cx.entity().downgrade();
        let list = self.programs_pages.iter().enumerate().map(|(i, p)| {
            let me = me.clone();
            nav_row(
                SharedString::from(format!("programs-page-{i}")),
                p.title.clone(),
                p.icon,
                i == page,
                move |_, window, cx| {
                    let _ = me.update(cx, |s, cx| s.show_programs(Some(i), window, cx));
                },
            )
            .into_any_element()
        });
        let p = &self.programs_pages[page];
        let folder = p.folder.as_ref().and_then(|f| f(cx));
        let body = v_flex()
            .gap(px(theme::MD))
            .children(folder.map(|dir| {
                let open = dir.clone();
                h_flex()
                    .gap(px(theme::SM))
                    .px(px(theme::MD))
                    .py(px(theme::SM))
                    .items_center()
                    .rounded(px(theme::RADIUS))
                    .border_1()
                    .border_color(color::border())
                    .text_sm()
                    .child(Icon::new(IconName::FolderOpen).small().text_color(color::text_muted()))
                    .child(div().text_color(color::text_muted()).child("Installed in"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(fonts::MONO)
                            .text_xs()
                            .child(dir.display().to_string()),
                    )
                    .child(Button::new("programs-open-folder").ghost().xsmall().label("Open").on_click(
                        move |_, _, cx| {
                            cx.open_url(&format!("file://{}", open.display()));
                        },
                    ))
            }))
            .child((p.body)(window, cx));
        let shut = me.clone();
        let close: Close = Rc::new(move |window, cx| {
            let _ = shut.update(cx, |s, cx| s.show_programs(None, window, cx));
        });
        dialog(
            "programs",
            "Programs",
            IconName::Package,
            list.collect::<Vec<_>>(),
            p.title.clone(),
            body.into_any_element(),
            close,
        )
    }
}
