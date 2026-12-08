//! The start screen every app shows when nothing is open: its mark, name and line, the ways to
//! open something, guided walkthroughs, lists (Recent, Samples, …) and the key hint. The app fills
//! a [`Home`] from its own state each frame (what it opens, its recent files, its samples);
//! kitchen draws it the same way in every app. Rows the app adds as children go under the lists.
//!
//! ```ignore
//! Home::new("Lucem", "GPU workstation for histology and radiology.")
//!     .logo(assets::logo_path())
//!     .action(HomeAction::new("home-open", IconName::File, "Open image…", open_file))
//!     .walkthrough(HomeAction::new("tour-2d", IconName::Sparkles, "2D fluorescence", tour_2d))
//!     .list(HomeList::new("Recent").empty("Nothing yet.").entries(recent))
//!     .list(HomeList::new("Samples").entries(samples))
//!     .hint("Drop a file anywhere · Ctrl+K searches every action")
//! ```

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, FontWeight, InteractiveElement as _, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, img, px,
};
use kitchen_ui::theme::{self, color};

/// What a click runs.
type Run = Rc<dyn Fn(&mut Window, &mut App)>;

/// Rows a list shows at most (the rest are in File → Open recent, or the app's own browser).
pub const LIST_ROWS: usize = 8;

/// A button: open a file, open a project, start a walkthrough.
#[derive(Clone)]
pub struct HomeAction {
    id: SharedString,
    icon: IconName,
    label: SharedString,
    tooltip: Option<SharedString>,
    run: Run,
}

impl HomeAction {
    /// `id` is the button's element id (unique on the screen).
    pub fn new(
        id: impl Into<SharedString>,
        icon: IconName,
        label: impl Into<SharedString>,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self { id: id.into(), icon, label: label.into(), tooltip: None, run: Rc::new(run) }
    }

    /// The text shown on hover.
    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// What the button says.
    pub fn label(&self) -> &SharedString {
        &self.label
    }
}

/// A row of a list: a recent file, a sample, a dataset.
#[derive(Clone)]
pub struct HomeEntry {
    icon: IconName,
    label: SharedString,
    detail: SharedString,
    open: Run,
}

impl HomeEntry {
    /// `detail` is the muted text after the label (its folder, its size, where it comes from).
    pub fn new(
        icon: IconName,
        label: impl Into<SharedString>,
        detail: impl Into<SharedString>,
        open: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self { icon, label: label.into(), detail: detail.into(), open: Rc::new(open) }
    }

    /// What the row says.
    pub fn label(&self) -> &SharedString {
        &self.label
    }
}

/// A titled list of entries (Recent, Samples, Benchmark datasets…).
#[derive(Clone)]
pub struct HomeList {
    title: SharedString,
    empty: Option<SharedString>,
    entries: Vec<HomeEntry>,
}

impl HomeList {
    /// An empty list titled `title` (drawn in capitals).
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self { title: title.into(), empty: None, entries: Vec::new() }
    }

    /// The line shown when there is nothing in it; without one an empty list is not drawn.
    pub fn empty(mut self, text: impl Into<SharedString>) -> Self {
        self.empty = Some(text.into());
        self
    }

    /// Adds an entry at the end.
    pub fn entry(mut self, entry: HomeEntry) -> Self {
        self.entries.push(entry);
        self
    }

    /// Adds entries at the end, in order.
    pub fn entries(mut self, entries: impl IntoIterator<Item = HomeEntry>) -> Self {
        self.entries.extend(entries);
        self
    }

    /// The entries drawn: the first [`LIST_ROWS`].
    pub fn shown(&self) -> &[HomeEntry] {
        &self.entries[..self.entries.len().min(LIST_ROWS)]
    }

    /// Whether it is drawn at all.
    pub fn visible(&self) -> bool {
        !self.entries.is_empty() || self.empty.is_some()
    }
}

/// The start screen. See the module.
#[derive(IntoElement)]
pub struct Home {
    name: SharedString,
    tagline: SharedString,
    logo: Option<SharedString>,
    font: Option<SharedString>,
    actions: Vec<HomeAction>,
    walkthrough_title: SharedString,
    walkthroughs: Vec<HomeAction>,
    walkthroughs_done: bool,
    notice: Option<SharedString>,
    lists: Vec<HomeList>,
    hint: Option<SharedString>,
    children: Vec<AnyElement>,
}

impl Home {
    /// The app's `name` and the line under it (what it is for, one sentence).
    pub fn new(name: impl Into<SharedString>, tagline: impl Into<SharedString>) -> Self {
        Self {
            name: name.into(),
            tagline: tagline.into(),
            logo: None,
            font: None,
            actions: Vec::new(),
            walkthrough_title: "60s guided walkthrough:".into(),
            walkthroughs: Vec::new(),
            walkthroughs_done: false,
            notice: None,
            lists: Vec::new(),
            hint: None,
            children: Vec::new(),
        }
    }

    /// The mark above the name: an image file's path (the app's assets).
    pub fn logo(mut self, path: impl Into<SharedString>) -> Self {
        self.logo = Some(path.into());
        self
    }

    /// The name's font (the app's brand font); the UI font without one.
    pub fn font(mut self, family: impl Into<SharedString>) -> Self {
        self.font = Some(family.into());
        self
    }

    /// A way to open something; the first is the primary button.
    pub fn action(mut self, action: HomeAction) -> Self {
        self.actions.push(action);
        self
    }

    /// A guided walkthrough, in the pill under the actions.
    pub fn walkthrough(mut self, action: HomeAction) -> Self {
        self.walkthroughs.push(action);
        self
    }

    /// The pill's lead-in ("60s guided walkthrough:" by default).
    pub fn walkthrough_title(mut self, title: impl Into<SharedString>) -> Self {
        self.walkthrough_title = title.into();
        self
    }

    /// Once a walkthrough was taken its buttons step back (ghost instead of outline).
    pub fn walkthroughs_done(mut self, done: bool) -> Self {
        self.walkthroughs_done = done;
        self
    }

    /// A line in the warning colour above the lists ("Opening sample.tif…").
    pub fn notice(mut self, notice: Option<impl Into<SharedString>>) -> Self {
        self.notice = notice.map(Into::into);
        self
    }

    /// A list, beside the ones before it.
    pub fn list(mut self, list: HomeList) -> Self {
        self.lists.push(list);
        self
    }

    /// The line at the bottom (drop, search, keys).
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// The ways to open something, the primary first.
    pub fn actions(&self) -> &[HomeAction] {
        &self.actions
    }

    /// The lists, left to right.
    pub fn lists(&self) -> &[HomeList] {
        &self.lists
    }
}

impl ParentElement for Home {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

fn button(a: &HomeAction) -> Button {
    let run = a.run.clone();
    let b = Button::new(a.id.clone()).icon(a.icon.clone()).label(a.label.clone()).on_click(move |_, w, cx| run(w, cx));
    match &a.tooltip {
        Some(t) => b.tooltip(t.clone()),
        None => b,
    }
}

fn list(index: usize, l: &HomeList) -> impl IntoElement {
    let rows = l.shown().iter().enumerate().map(|(i, e)| {
        let open = e.open.clone();
        h_flex()
            .id(SharedString::from(format!("home-list-{index}-{i}")))
            .w_full()
            .h(px(36.))
            .px(px(theme::SM))
            .gap(px(theme::SM))
            .rounded(px(5.))
            .cursor_pointer()
            .hover(|d| d.bg(color::control()))
            .child(Icon::new(e.icon.clone()).small().text_color(color::text_muted()))
            .child(div().flex_none().max_w(px(260.)).truncate().text_sm().child(e.label.clone()))
            .child(
                div().flex_1().min_w_0().truncate().text_xs().text_color(color::text_muted()).child(e.detail.clone()),
            )
            .on_click(move |_, w, cx| open(w, cx))
    });
    v_flex()
        .w(px(440.))
        .gap(px(2.))
        .child(
            div()
                .pb(px(theme::XS))
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color::text_muted())
                .child(l.title.to_uppercase()),
        )
        .children(rows)
        .when_some(l.empty.clone().filter(|_| l.entries.is_empty()), |d, text| {
            d.child(div().px(px(theme::SM)).text_sm().text_color(color::text_muted()).child(text))
        })
}

impl RenderOnce for Home {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let mark = v_flex()
            .items_center()
            .gap(px(theme::SM))
            .when_some(self.logo.clone(), |d, logo| d.child(img(logo).size(px(64.)).rounded(px(14.))))
            .child(
                div().when_some(self.font.clone(), |d, f| d.font_family(f)).text_size(px(34.)).child(self.name.clone()),
            )
            .child(div().text_sm().text_color(color::text_muted()).child(self.tagline.clone()));
        let actions = h_flex().gap(px(theme::SM)).children(
            self.actions
                .iter()
                .enumerate()
                .map(|(i, a)| if i == 0 { button(a).primary() } else { button(a).outline() }),
        );
        let done = self.walkthroughs_done;
        let walkthroughs = (!self.walkthroughs.is_empty()).then(|| {
            h_flex()
                .gap(px(theme::SM))
                .px(px(theme::SM))
                .py(px(6.))
                .rounded(px(999.))
                .border_1()
                .border_color(color::border())
                .bg(color::panel())
                .items_center()
                .child(div().pl(px(6.)).text_xs().text_color(color::text_muted()).child(self.walkthrough_title.clone()))
                .children(self.walkthroughs.iter().map(|a| {
                    let b = button(a).xsmall();
                    if done { b.ghost() } else { b.outline() }
                }))
        });
        let lists = h_flex()
            .items_start()
            .gap(px(theme::XL))
            .children(self.lists.iter().enumerate().filter(|(_, l)| l.visible()).map(|(i, l)| list(i, l)));
        v_flex()
            .id("home")
            .size_full()
            .items_center()
            .justify_center()
            .gap(px(theme::XL))
            .bg(color::canvas())
            .child(mark)
            .child(actions)
            .children(walkthroughs)
            .when_some(self.notice.clone(), |d, n| d.child(div().text_sm().text_color(color::warning()).child(n)))
            .child(lists)
            .children(self.children)
            .when_some(self.hint.clone(), |d, h| d.child(div().text_xs().text_color(color::text_muted()).child(h)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(n: usize) -> HomeEntry {
        HomeEntry::new(IconName::File, format!("file {n}"), "here", |_, _| {})
    }

    #[test]
    fn lists_show_eight_rows_and_hide_when_empty() {
        let recent = HomeList::new("Recent").entries((0..12).map(entry));
        assert_eq!(recent.shown().len(), LIST_ROWS);
        assert_eq!(recent.shown()[0].label(), "file 0");
        assert!(!HomeList::new("Samples").visible(), "an empty list without a line is not drawn");
        assert!(HomeList::new("Recent").empty("Nothing yet.").visible());
        let home = Home::new("garnish", "Statistics and figures.")
            .action(HomeAction::new("home-open", IconName::FolderOpen, "Open file…", |_, _| {}))
            .list(recent);
        assert_eq!(home.actions()[0].label(), "Open file…");
        assert_eq!(home.lists().len(), 1);
    }

    #[gpui_kit::test]
    fn the_home_draws(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::AppContext as _;
        use gpui_kit::test::TestWindowExt as _;
        struct Screen;
        impl gpui_kit::Render for Screen {
            fn render(&mut self, _: &mut Window, _: &mut gpui_kit::Context<Self>) -> impl IntoElement {
                Home::new("garnish", "Statistics and figures.")
                    .action(HomeAction::new("home-open", IconName::FolderOpen, "Open file…", |_, _| {}))
                    .walkthrough(HomeAction::new("tour", IconName::Sparkles, "A t-test", |_, _| {}))
                    .list(HomeList::new("Recent").empty("Nothing yet."))
                    .list(HomeList::new("Samples").entries((0..3).map(entry)))
                    .hint("Ctrl+K searches every action")
                    .child(div().child("This computer"))
            }
        }
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::use_look(theme::Look::new(theme::Palette::LIME), cx);
        });
        let window = cx.add_window(|_, _| Screen);
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx)).unwrap();
        cx.run_until_parked();
    }
}
