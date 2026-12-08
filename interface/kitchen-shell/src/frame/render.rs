//! Title bar, menu row, status bar, settings views, frame commands, and [`Render`] for [`Shell`].

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div,
    px,
};
use kitchen_ui::icons::standard;
use kitchen_ui::theme::{self, color};
use kitchen_ui::widgets::{MenuSelect, icon_button, row, stepper};
use serde_json::Value;

use super::{
    MENU_ROW_H, Placement, RESIZE_BAND, STATUS_BAR_H, Shell, TITLE_BAR_H, TitleFit, WINDOW_RADIUS, WorkspaceSpec, fit,
};
use crate::command::{CommandSpec, MenuItem, MenuSpec, RunCommand};
use crate::jobs;

impl Shell {
    fn title_bar(&self, rounded: bool, fit: TitleFit, cx: &mut Context<Self>) -> impl IntoElement {
        // The general menus; narrow: one button holding them as submenus
        let menus: Vec<&MenuSpec> =
            [Some(&self.file_menu), self.edit_menu.as_ref(), Some(&self.view_menu), Some(&self.help_menu)]
                .into_iter()
                .flatten()
                .collect();
        let general = if fit.folded() {
            let registry = self.registry.clone();
            let items: Rc<Vec<MenuItem>> =
                Rc::new(menus.iter().map(|m| MenuItem::submenu(m.title.clone(), m.items.clone())).collect());
            icon_button("title-menu", standard::MENU, "File, Edit, View, Help")
                .dropdown_menu(move |m, window, cx| registry.fill_menu(m, &items, window, cx))
                .into_any_element()
        } else {
            h_flex()
                .gap(px(2.))
                .children(
                    menus.iter().map(|m| self.registry.menu_button(format!("menu-{}", m.title.to_lowercase()), m)),
                )
                .into_any_element()
        };
        let mark = div()
            .id("title-mark")
            .flex_none()
            .px(px(theme::SM))
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color::accent_mark())
            .child(if fit.folded() {
                self.app_name.chars().next().map(String::from).unwrap_or_default()
            } else {
                self.app_name.to_string()
            });
        let divider = div().flex_none().w(px(1.)).h(px(16.)).bg(color::border());
        let workspace_button = |i: usize, w: &WorkspaceSpec, labelled: bool, cx: &mut Context<Self>| {
            let id = w.id.clone();
            let count = w.badge.as_ref().map_or(0, |f| f(cx));
            let pill = (count > 0).then(|| {
                div()
                    .px(px(theme::XS))
                    .rounded(px(theme::RADIUS_SM))
                    .bg(color::accent())
                    .text_color(color::on_accent())
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if count > 999 { "999+".to_string() } else { count.to_string() })
            });
            let key = self.registry.get(&format!("shell.workspace.{}", w.id)).and_then(|c| c.key_label());
            let tip = match (&key, w.hint.is_empty()) {
                (Some(k), false) => format!("{}: {} ({k})", w.title, w.hint),
                (Some(k), true) => format!("{} ({k})", w.title),
                (None, false) => format!("{}: {}", w.title, w.hint),
                (None, true) => w.title.to_string(),
            };
            let button = Button::new(SharedString::from(format!("workspace-{}", w.id)))
                .small()
                .ghost()
                .icon(w.icon)
                .tooltip(tip);
            let button = if labelled { button.label(w.title.clone()) } else { button };
            button.children(pill).selected(i == self.current).on_click(cx.listener(move |this, _, _, cx| {
                this.set_workspace(&id, cx);
            }))
        };
        // The app's views, one detented switcher; full width: with their names
        let views: Vec<_> = self
            .workspaces
            .iter()
            .enumerate()
            .filter(|(_, w)| w.placement == Placement::View)
            .map(|(i, w)| workspace_button(i, w, fit.labels(), cx))
            .collect();
        // A switcher's detent: a recessed band behind its buttons, so they read as one control
        let detent = |id: &'static str| {
            h_flex().id(id).gap(px(2.)).p(px(2.)).rounded(px(theme::RADIUS)).bg(color::control().opacity(0.6))
        };
        let switcher = (!views.is_empty()).then(|| detent("title-views").min_w_0().children(views));
        // The shared workspaces: icons in the right corner, detented like the views
        let shared: Vec<_> = self
            .workspaces
            .iter()
            .enumerate()
            .filter(|(_, w)| w.placement == Placement::Shared)
            .map(|(i, w)| workspace_button(i, w, false, cx))
            .collect();
        let shared = (!shared.is_empty()).then(|| detent("title-shared").flex_none().children(shared));
        let toggles =
            self.layout_toggles.iter().filter(|_| !fit.folded()).filter_map(|id| self.registry.get(id)).map(|c| {
                let (registry, id) = (self.registry.clone(), c.id.clone());
                let tip = match c.key_label() {
                    Some(k) => format!("{} ({k})", c.title),
                    None => c.title.to_string(),
                };
                icon_button(SharedString::from(format!("toggle-{}", c.id)), c.icon, tip)
                    .selected(c.checked.as_ref().is_some_and(|f| f(cx)))
                    .on_click(move |_, window, cx| {
                        let _ =
                            registry.run_as(crate::activity::Actor::Person, "title bar", &id, Value::Null, window, cx);
                    })
            });
        // Narrow and medium: the Panels drawer's button, when the workspace has side panes
        let panels = (fit.drawer() && self.workspace().drawer.is_some()).then(|| {
            icon_button("title-panels", standard::PANELS, "Panels (Ctrl+\\)")
                .selected(self.drawer_open)
                .on_click(cx.listener(|this, _, _, cx| this.toggle_drawer(cx)))
        });
        let search = icon_button("title-search", IconName::Search, "Search commands (Ctrl+K)")
            .on_click(cx.listener(|this, _, window, cx| this.open_search(window, cx)));
        let remote = self.remote.clone().map(|r| {
            let (registry, items) = (self.registry.clone(), Rc::new(r.menu.clone()));
            let button = Button::new("remote").ghost().small().icon(r.icon);
            // Compact: the icon only, where it runs in the tooltip
            let button = if fit.labels() {
                button.label(r.label.clone()).tooltip("Where the app runs: this computer or a server")
            } else {
                button.tooltip(format!("Runs on {}: this computer or a server", r.label))
            };
            button.dropdown_menu(move |m, window, cx| registry.fill_menu(m.label("Run on"), &items, window, cx))
        });
        // Narrow: the layout toggles and the theme in one menu, as commands (checked when on)
        let more = fit.folded().then(|| {
            let registry = self.registry.clone();
            let items: Rc<Vec<MenuItem>> = Rc::new(
                self.layout_toggles
                    .iter()
                    .map(|id| MenuItem::command(id.clone()))
                    .chain([MenuItem::command("shell.theme")])
                    .collect(),
            );
            icon_button("title-more", IconName::Ellipsis, "Panels and theme")
                .dropdown_menu(move |m, window, cx| registry.fill_menu(m, &items, window, cx))
        });
        let dark = theme::is_dark();
        let theme_button = (!fit.folded()).then(|| {
            icon_button(
                "title-theme",
                if dark { IconName::Sun } else { IconName::Moon },
                if dark { "Light theme" } else { "Dark theme" },
            )
            .on_click(cx.listener(|this, _, _, cx| {
                let l = theme::look();
                this.set_look(l.with_dark(!l.dark), cx);
            }))
        });
        // Who works: their name (compact: the icon, the name in the tooltip); a guest says so
        let person = self.people.as_ref().map(|_| {
            let who = crate::people::current().map(|p| p.name);
            let label: SharedString = who.clone().unwrap_or_else(|| "Guest".into()).into();
            let tip = match &who {
                Some(n) => format!("Working as {n}: what you do is recorded under this name"),
                None => "Working as a guest: no name is recorded".to_string(),
            };
            let button = Button::new("title-person").ghost().small().icon(IconName::CircleUser);
            let button = if fit.labels() { button.label(label) } else { button };
            let (registry, items) = (self.registry.clone(), Rc::new(vec![MenuItem::Provided("people".into())]));
            button
                .tooltip(tip)
                .dropdown_menu(move |m, window, cx| registry.fill_menu(m.label("Who works"), &items, window, cx))
        });
        // Compact and narrower: the project's name is left to the app's status bar
        let project = fit.labels().then(|| {
            div()
                .min_w_0()
                .text_sm()
                .text_color(color::text_muted())
                .truncate()
                .child(self.project.clone().unwrap_or_else(|| "No project".into()))
        });
        // GPUI clips to rectangles: the bars round their own corners inside a rounded frame
        TitleBar::new().when(rounded, |t| t.rounded_t(px(WINDOW_RADIUS - 1.0))).child(
            h_flex()
                .w_full()
                .h(px(TITLE_BAR_H))
                .gap(px(if fit.folded() { theme::XS } else { theme::SM }))
                .pr(px(theme::SM))
                .items_center()
                .children(panels)
                .child(mark)
                .child(general)
                .child(search)
                .when(switcher.is_some(), |d| d.child(divider))
                .children(switcher)
                .child(div().flex_1())
                .children(project)
                .children(person)
                .children(remote)
                .children(shared)
                .children(toggles)
                .children(theme_button)
                .children(more),
        )
    }

    fn menu_row(&self, fit: TitleFit) -> impl IntoElement {
        let w = self.workspace();
        h_flex()
            .id("menu-row")
            .flex_none()
            .w_full()
            .h(px(MENU_ROW_H))
            .px(px(theme::XS))
            .gap(px(theme::XS))
            .items_center()
            .bg(color::panel())
            .border_b_1()
            .border_color(color::border())
            // Narrow: the menus scroll sideways rather than wrap
            .when(fit.folded(), |d| d.overflow_x_scroll())
            // Where you are: the workspace's icon and name (only the icon when narrow)
            .child(
                h_flex()
                    .id("menu-row-title")
                    .flex_none()
                    .gap(px(theme::XS))
                    .px(px(theme::XS))
                    .mr(px(theme::XS))
                    .items_center()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color::text_muted())
                    .child(Icon::new(w.icon.clone()).small())
                    .when(!fit.folded(), |d| d.child(w.title.to_uppercase())),
            )
            .children(
                w.menus.iter().enumerate().map(|(i, m)| self.registry.menu_button(format!("menu-{}-{i}", w.id), m)),
            )
            // The workspace's own controls, after a divider
            .when_some(w.bar.clone(), |d, bar| {
                d.child(div().flex_none().w(px(1.)).h(px(MENU_ROW_H / 2.0)).mx(px(theme::XS)).bg(color::border()))
                    .child(div().flex_1().min_w_0().h_full().child(bar))
            })
    }

    fn status_bar(&self, rounded: bool, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pct = |f: Option<f32>| f.map_or(String::new(), |f| format!(" {:.0} %", f * 100.0));
        let items = self.status_items.clone().map(|f| f(window, cx));
        let jobs = jobs::running().into_iter().map(|j| {
            let id = j.id;
            h_flex()
                .gap(px(theme::XS))
                .items_center()
                .child(div().max_w(px(320.)).truncate().text_color(color::accent_mark()).child(format!(
                    "{}{}",
                    j.name,
                    pct(j.progress)
                )))
                .child(
                    icon_button(
                        SharedString::from(format!("job-cancel-{id}")),
                        IconName::Close,
                        format!("Stop: {}", j.name),
                    )
                    .xsmall()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        jobs::cancel_id(id);
                        cx.notify();
                    })),
                )
        });
        let meter = |icon: IconName, text: String, tip: &'static str| {
            h_flex()
                .id(tip)
                .gap(px(theme::XS))
                .items_center()
                .text_color(color::text_muted())
                .child(Icon::new(icon).small())
                .child(text)
                .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(w, cx))
        };
        h_flex()
            .flex_none()
            .h(px(STATUS_BAR_H))
            .px(px(theme::MD))
            .gap(px(theme::LG))
            .items_center()
            .bg(color::chrome())
            .when(rounded, |d| d.rounded_b(px(WINDOW_RADIUS - 1.0)))
            .text_xs()
            .child(div().min_w_0().flex_1().truncate().child(self.status.clone()))
            .children(items)
            .children(jobs)
            .children(self.meters.map(|(cpu, used, total)| {
                let gb = |b: u64| b as f64 / 1e9;
                h_flex()
                    .gap(px(theme::MD))
                    .child(meter(IconName::Cpu, format!("{cpu:.0} %"), "CPU in use, all cores"))
                    .child(meter(
                        IconName::MemoryStick,
                        format!("{:.1} / {:.1} GB", gb(used), gb(total)),
                        "Memory in use / installed",
                    ))
            }))
    }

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
        v_flex()
            .gap(px(theme::MD))
            .child(row("Theme", div().w_full().child(mode)))
            .child(row("Accent", self.accent.clone()))
            .child(row("Text size", size))
            .child(div().text_xs().text_color(color::text_muted()).child(format!(
                "The accent defaults to {}'s; any colour is adjusted until text on it and its marks pass contrast.",
                self.app_name
            )))
            .into_any_element()
    }

    fn settings_view(&self, section: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut nav: Vec<(SharedString, IconName)> = vec![("Appearance".into(), IconName::Palette)];
        nav.extend(self.sections.iter().map(|s| (s.title.clone(), s.icon)));
        if self.people.is_some() {
            nav.push((PEOPLE.into(), IconName::CircleUser));
        }
        let body = match (&self.people, section) {
            (_, 0) => self.appearance(cx),
            (Some(people), s) if s == self.sections.len() + 1 => people.update(cx, |p, cx| p.body(cx)),
            (_, s) => (self.sections[s - 1].body)(window, cx),
        };
        let close = cx.entity().downgrade();
        let list = v_flex()
            .w(px(200.))
            .flex_none()
            .gap(px(2.))
            .p(px(theme::SM))
            .border_r_1()
            .border_color(color::border())
            .children(nav.iter().enumerate().map(|(i, (title, icon))| {
                Button::new(SharedString::from(format!("settings-section-{i}")))
                    .ghost()
                    .small()
                    .w_full()
                    .justify_start()
                    .icon(*icon)
                    .label(title.clone())
                    .selected(i == section)
                    .on_click(cx.listener(move |this, _, window, cx| this.show_settings(Some(i), window, cx)))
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
                    .max_w(px(820.))
                    .h_full()
                    .max_h(px(600.))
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
                            .px(px(theme::LG))
                            .py(px(theme::SM))
                            .border_b_1()
                            .border_color(color::border())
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
                                .child(
                                    div().text_base().font_weight(FontWeight::SEMIBOLD).child(nav[section].0.clone()),
                                )
                                .child(body),
                        ),
                    ),
            )
            .into_any_element()
    }
}

/// The People section's title.
pub(super) const PEOPLE: &str = "People";

/// Who works: pick a person (or a guest), open People.

pub(super) fn people_commands(me: &WeakEntity<Shell>) -> Vec<CommandSpec> {
    #[derive(serde::Deserialize, schemars::JsonSchema)]
    struct UseArgs {
        /// The person's name; none: a guest.
        name: Option<String>,
    }
    let (m1, m2) = (me.clone(), me.clone());
    vec![
        CommandSpec::with_args("people.use", "Work as…", IconName::CircleUser, move |a: UseArgs, _, cx| {
            crate::people::use_person(a.name.as_deref())?;
            let _ = m1.update(cx, |_, cx| cx.notify());
            Ok(Value::Null)
        })
        .group("App")
        .hint("Who works now: what is done is recorded under their name (none: a guest)"),
        CommandSpec::new("people.manage", "People…", IconName::CircleUser, move |window, cx| {
            let _ = m2.update(cx, |s, cx| {
                let i = s.settings_index(PEOPLE);
                s.show_settings(i, window, cx)
            });
        })
        .group("App")
        .hint("Add, pick and remove the people who work in the app")
        .read_only(),
    ]
}

/// The frame's own commands.
pub(super) fn frame_commands(
    me: &WeakEntity<Shell>,
    workspaces: &[WorkspaceSpec],
    opens_files: bool,
) -> Vec<CommandSpec> {
    let (m1, m2, m3) = (me.clone(), me.clone(), me.clone());
    let mut out = vec![
        CommandSpec::new("shell.search", "Search…", IconName::Search, move |window, cx| {
            let _ = m1.update(cx, |s, cx| s.open_search(window, cx));
        })
        .group("App")
        .hint("Find any command by name")
        .key("secondary-k")
        .read_only(),
        CommandSpec::new("shell.settings", "Settings…", IconName::Settings, move |window, cx| {
            let _ = m2.update(cx, |s, cx| {
                let open = if s.settings.is_some() { None } else { Some(0) };
                s.show_settings(open, window, cx)
            });
        })
        .group("App")
        .hint("Theme, accent, text size and the app's settings")
        .key("secondary-,")
        .read_only(),
        CommandSpec::new("shell.theme", "Dark theme", IconName::Moon, move |_, cx| {
            let _ = m3.update(cx, |s, cx| {
                let l = theme::look();
                s.set_look(l.with_dark(!l.dark), cx)
            });
        })
        .group("View")
        .hint("Switch between the dark and the light theme")
        .checked(|_| theme::is_dark()),
    ];
    let (m4, m5) = (me.clone(), me.clone());
    // Open… (and its key) only for an app that opens files: an app's own command keeps Ctrl+O otherwise
    if opens_files {
        out.push(
            CommandSpec::new("shell.open", "Open…", standard::OPEN, move |window, cx| {
                let _ = m4.update(cx, |s, cx| s.open_picker(window, cx));
            })
            .group("File")
            .hint("Pick a file to open")
            .key("secondary-o")
            .read_only(),
        );
    }
    out.push(
        CommandSpec::new("shell.quit", "Quit", IconName::WindowClose, |_, cx| cx.quit())
            .group("File")
            .hint("Close the app")
            .key("secondary-q")
            .read_only(),
    );
    out.push(
        CommandSpec::new("shell.panels", "Panels", standard::PANELS, move |_, cx| {
            let _ = m5.update(cx, |s, cx| s.toggle_drawer(cx));
        })
        .group("View")
        .hint("Show the side panes of a narrow window")
        .key("secondary-\\")
        .read_only(),
    );
    // Views: Ctrl/⌘+1…9 in order; shared workspaces: their own keys
    let mut n = 0;
    for w in workspaces {
        let (m, id) = (me.clone(), w.id.clone());
        let mut c = CommandSpec::new(
            format!("shell.workspace.{}", w.id),
            format!("Go to {}", w.title),
            w.icon,
            move |_, cx| {
                let _ = m.update(cx, |s, cx| s.set_workspace(&id, cx));
            },
        )
        .group("Workspaces")
        .hint(if w.hint.is_empty() { format!("Show the {} workspace", w.title).into() } else { w.hint.clone() })
        .read_only();
        if let Some(k) = &w.key {
            c = c.key(k.clone());
        } else if w.placement == Placement::View && n < 9 {
            n += 1;
            c = c.key(format!("secondary-{n}"));
        }
        out.push(c);
    }
    out
}

/// The edge a press at `p` (window px) resizes, within [`RESIZE_BAND`] of a `size` window's edge.
pub fn resize_edge(
    p: gpui_kit::Point<gpui_kit::Pixels>,
    size: gpui_kit::Size<gpui_kit::Pixels>,
) -> Option<gpui_kit::ResizeEdge> {
    use gpui_kit::ResizeEdge as E;
    let band = RESIZE_BAND;
    let (x, y, w, h) = (p.x.as_f32(), p.y.as_f32(), size.width.as_f32(), size.height.as_f32());
    let (l, r, t, b) = (x < band, x > w - band, y < band, y > h - band);
    Some(match (l, r, t, b) {
        (true, _, true, _) => E::TopLeft,
        (_, true, true, _) => E::TopRight,
        (true, _, _, true) => E::BottomLeft,
        (_, true, _, true) => E::BottomRight,
        (true, ..) => E::Left,
        (_, true, ..) => E::Right,
        (_, _, true, _) => E::Top,
        (_, _, _, true) => E::Bottom,
        _ => return None,
    })
}

/// Whether the window draws its own rounded frame: client-side decorations on a floating window
/// (square when maximised, full screen or tiled).
pub fn frame_rounded(window: &Window) -> bool {
    match window.window_decorations() {
        gpui_kit::Decorations::Client { tiling } => {
            !(tiling.top || tiling.left || tiling.right || tiling.bottom)
                && !window.is_maximized()
                && !window.is_fullscreen()
        }
        gpui_kit::Decorations::Server => false,
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let registry = self.registry.clone();
        let settings = self.settings.map(|s| self.settings_view(s, window, cx));
        // Linux draws the frame itself (client-side decorations): no inset for a shadow margin
        if matches!(window.window_decorations(), gpui_kit::Decorations::Client { .. }) {
            window.set_client_inset(px(0.0));
        }
        let rounded = frame_rounded(window);
        let fit = fit(window);
        // A wider window shows the side panes itself: the drawer closes
        if !fit.drawer() {
            self.drawer_open = false;
        }
        // The Panels drawer: the workspace's side panes over the body's left, a scrim beside them
        let drawer = self.workspace().drawer.clone().filter(|_| self.drawer_open && fit.drawer()).map(|view| {
            let close = cx.listener(|this, _, _, cx| {
                this.drawer_open = false;
                cx.notify();
            });
            div()
                .id("panels-drawer")
                .absolute()
                .inset_0()
                .flex()
                .child(
                    div()
                        .id("panels-drawer-pane")
                        .occlude()
                        .h_full()
                        .w(px(320.))
                        .max_w(gpui_kit::relative(0.85))
                        .bg(color::panel())
                        .border_r_1()
                        .border_color(color::border())
                        .shadow_lg()
                        .overflow_hidden()
                        .child(view),
                )
                .child(gpui_kit::TestSupportExt::test_support(
                    div()
                        .id("panels-drawer-scrim")
                        .role(gpui_kit::Role::Button)
                        .aria_label("Close the panels")
                        .flex_1()
                        .h_full()
                        .bg(gpui_kit::black().opacity(0.3))
                        .on_click(close),
                ))
        });
        let shell = v_flex()
            .id("shell")
            .key_context("Shell")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            // The chrome under everything: the panes are cards on it
            .bg(color::chrome())
            .text_color(color::text())
            // Not a listener: a command may update the frame itself
            .on_action(move |a: &RunCommand, window, cx| {
                if let Err(e) = registry.run_as(crate::activity::Actor::Person, "key", &a.id, Value::Null, window, cx) {
                    eprintln!("{}: {e}", a.id);
                }
            })
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" && this.settings.is_some() {
                    this.show_settings(None, window, cx);
                    cx.stop_propagation();
                } else if e.keystroke.key == "escape" && this.drawer_open {
                    this.drawer_open = false;
                    cx.notify();
                    cx.stop_propagation();
                }
            }))
            .child(self.title_bar(rounded, fit, cx))
            .child(self.menu_row(fit))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .p(px(theme::PANE_GAP))
                    .child(
                        div()
                            .size_full()
                            .rounded(px(theme::RADIUS_LG))
                            .overflow_hidden()
                            .bg(color::panel())
                            .child(self.workspace().view.clone()),
                    )
                    .children(drawer),
            )
            .child(self.status_bar(rounded, window, cx))
            // Over everything, and nothing under it takes a click meant for it
            .children(self.overlay.clone().map(|o| div().absolute().inset_0().occlude().child(o)))
            .children(settings)
            .children(self.search.as_ref().map(|(s, _)| s.clone()))
            .children(self.picker.as_ref().map(|(p, _)| p.clone()))
            // No outline: the compositor's shadow sets a floating window apart
            .when(rounded, |d| d.rounded(px(WINDOW_RADIUS)).overflow_hidden());
        div()
            .id("window-frame")
            .size_full()
            .when(rounded, |d| {
                d.on_mouse_down(MouseButton::Left, |e, window, _| {
                    if let Some(edge) = resize_edge(e.position, window.viewport_size()) {
                        window.start_window_resize(edge);
                    }
                })
            })
            .child(shell)
    }
}
