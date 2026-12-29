//! Frame specification types, layout breakpoints ([`TitleFit`]), and [`ShellEvent`].

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{AnyElement, AnyView, App, SharedString, Window};
use kitchen_ui::icons::standard;
use kitchen_ui::theme::Look;

use crate::command::{MenuItem, MenuSpec, Registry};
use crate::picker::FileKind;

/// Height of the title bar (px).
pub const TITLE_BAR_H: f32 = 36.;
/// Height of the menu row (px).
pub const MENU_ROW_H: f32 = 32.;
/// Height of the status bar (px): one 24 px target.
pub const STATUS_BAR_H: f32 = 24.;
/// The band at the window's own edge that resizes it while it floats (px).
pub const RESIZE_BAND: f32 = 6.;
/// Rounded corners of the window while it floats (px).
pub const WINDOW_RADIUS: f32 = 10.;
/// Below this window width (px) the views show only their icons, the title bar drops the
/// project name and shows the remote as an icon (a small laptop window, a tablet held upright).
pub const TITLE_COMPACT_W: f32 = 1100.;
/// Below this window width (px) a workspace's side panes move into the Panels drawer.
pub const PANELS_W: f32 = 900.;
/// Below this window width (px) the general menus fold into one menu button, and the layout
/// toggles and the theme button into one "More" menu (a phone held upright).
pub const TITLE_NARROW_W: f32 = 560.;

/// How much of the frame fits a window `width` px wide (see [`TITLE_COMPACT_W`], [`PANELS_W`],
/// [`TITLE_NARROW_W`]). Ordered: `Narrow < Medium < Compact < Full`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TitleFit {
    /// Under [`TITLE_NARROW_W`]: one menu button, icons, a "More" menu; panes stack.
    Narrow,
    /// Under [`PANELS_W`]: side panes in the Panels drawer.
    Medium,
    /// Under [`TITLE_COMPACT_W`]: views as icons, no project name, the remote as an icon.
    Compact,
    /// Everything with its label.
    Full,
}

impl TitleFit {
    /// The fit for a window `width` px wide.
    pub fn of(width: f32) -> Self {
        if width < TITLE_NARROW_W {
            TitleFit::Narrow
        } else if width < PANELS_W {
            TitleFit::Medium
        } else if width < TITLE_COMPACT_W {
            TitleFit::Compact
        } else {
            TitleFit::Full
        }
    }

    /// Whether labels show next to the icons (views, the remote).
    pub fn labels(self) -> bool {
        self == TitleFit::Full
    }

    /// Whether side panes go into the Panels drawer.
    pub fn drawer(self) -> bool {
        self <= TitleFit::Medium
    }

    /// Whether the general menus fold into one button.
    pub fn folded(self) -> bool {
        self == TitleFit::Narrow
    }
}

/// The fit of `window` ([`TitleFit::of`] its width): a workspace's view asks it to leave its side
/// panes out (they are in the drawer) and to stack its panes when narrow.
pub fn fit(window: &Window) -> TitleFit {
    TitleFit::of(window.viewport_size().width.as_f32())
}

/// Where a workspace sits in the title bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Placement {
    /// One of the app's views, in the switcher (Explore, Sorting, Curation, Analysis).
    #[default]
    View,
    /// A workspace every app has, as an icon at the right (Pipeline, Code).
    Shared,
}

/// The shared Pipeline workspace's id.
pub const PIPELINE_ID: &str = "pipeline";
/// The shared Code workspace's id.
pub const CODE_ID: &str = "code";
/// Pipeline's key: Ctrl/⌘+Alt+P.
pub const PIPELINE_KEY: &str = "secondary-alt-p";
/// Code's key: Ctrl/⌘+Alt+C.
pub const CODE_KEY: &str = "secondary-alt-c";

/// A workspace of the app (Explore, Pipeline, Analyze; Sorting…).
pub struct WorkspaceSpec {
    /// Its id (`explore`): the command `shell.workspace.<id>` switches to it.
    pub id: SharedString,
    /// Its name on the switcher.
    pub title: SharedString,
    /// Its icon on the switcher.
    pub icon: IconName,
    /// What it is for (the switcher's tooltip).
    pub hint: SharedString,
    /// Its menu row.
    pub menus: Vec<MenuSpec>,
    /// The workspace's own controls in the menu row, after its menus (a mode switch, what it
    /// shows); it fills the rest of the row.
    pub bar: Option<AnyView>,
    /// What it shows.
    pub view: AnyView,
    /// A count shown on its switcher button when above zero (changed lines, unread messages).
    pub badge: Option<Rc<dyn Fn(&App) -> usize>>,
    /// Where it sits: a view of the app's, or shared.
    pub placement: Placement,
    /// Its key (views get Ctrl/⌘+1…9 in order without one).
    pub key: Option<SharedString>,
    /// Its side panes, shown in the Panels drawer when the window is narrow ([`TitleFit::drawer`]).
    pub drawer: Option<AnyView>,
    /// Its items in the status bar while it shows (panel toggles, the caret's place), after the
    /// status text.
    pub status: Option<StatusItems>,
    /// Its items at the head of the View menu while it shows (its panels, its zoom).
    pub view_menu: Vec<MenuItem>,
}

impl WorkspaceSpec {
    /// A workspace `id` titled `title`, showing `view`.
    pub fn new(
        id: impl Into<SharedString>,
        title: impl Into<SharedString>,
        icon: IconName,
        view: impl Into<AnyView>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            icon,
            hint: SharedString::default(),
            menus: Vec::new(),
            bar: None,
            view: view.into(),
            badge: None,
            placement: Placement::View,
            key: None,
            drawer: None,
            status: None,
            view_menu: Vec::new(),
        }
    }

    /// Its status bar items ([`WorkspaceSpec::status`]).
    pub fn status(mut self, items: StatusItems) -> Self {
        self.status = Some(items);
        self
    }

    /// Its View menu items ([`WorkspaceSpec::view_menu`]).
    pub fn view_menu(mut self, items: Vec<MenuItem>) -> Self {
        self.view_menu = items;
        self
    }

    /// The shared Pipeline workspace: the app's pipeline screen in `view`. The app fills its
    /// Operations and Plugins menus ([`WorkspaceSpec::menus`]).
    pub fn pipeline(view: impl Into<AnyView>) -> Self {
        WorkspaceSpec::new(PIPELINE_ID, "Pipeline", standard::PIPELINE, view)
            .hint("The steps from raw data to results, as a graph")
            .shared()
            .key(PIPELINE_KEY)
    }

    /// The shared Code workspace (kitchen-editor's `CodeWorkspace` in `view`).
    pub fn code(view: impl Into<AnyView>) -> Self {
        WorkspaceSpec::new(CODE_ID, "Code", standard::CODE, view)
            .hint("Scripts: write them, run them, add them to the pipeline")
            .shared()
            .key(CODE_KEY)
    }

    /// Makes it shared: an icon at the right of the title bar, not a view in the switcher.
    pub fn shared(mut self) -> Self {
        self.placement = Placement::Shared;
        self
    }

    /// Gives it a key (`secondary-alt-p`).
    pub fn key(mut self, key: impl Into<SharedString>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Its side panes, for the Panels drawer of a narrow window. The workspace's view leaves them
    /// out of its own layout when [`fit`] says [`TitleFit::drawer`].
    pub fn drawer(mut self, view: impl Into<AnyView>) -> Self {
        self.drawer = Some(view.into());
        self
    }

    /// Sets what it is for.
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = hint.into();
        self
    }

    /// Sets its menu row.
    pub fn menus(mut self, menus: Vec<MenuSpec>) -> Self {
        self.menus = menus;
        self
    }

    /// Puts `view` in the menu row, after the menus.
    pub fn bar(mut self, view: impl Into<AnyView>) -> Self {
        self.bar = Some(view.into());
        self
    }

    /// Shows `count` on its switcher button when above zero.
    pub fn badge(mut self, count: impl Fn(&App) -> usize + 'static) -> Self {
        self.badge = Some(Rc::new(count));
        self
    }
}

/// Draws a Settings section's body.
pub type SectionBody = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// A section of Settings an app registers (Compute, Models, Plugins…).
#[derive(Clone)]
pub struct SettingsSection {
    /// Its name in the list.
    pub title: SharedString,
    /// Its icon in the list.
    pub icon: IconName,
    /// Its settings.
    pub body: SectionBody,
    /// The group it is listed under ("Work"); none: General, with Appearance.
    pub group: Option<SharedString>,
}

impl SettingsSection {
    /// A section `title` drawing `body`.
    pub fn new(
        title: impl Into<SharedString>,
        icon: IconName,
        body: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self { title: title.into(), icon, body: Rc::new(body), group: None }
    }

    /// Lists it under `group` ("Work"); "About" sections go last on their own whatever the group.
    pub fn group(mut self, group: impl Into<SharedString>) -> Self {
        self.group = Some(group.into());
        self
    }
}

/// Where the app runs, at the right of the title bar (as VS Code's remote indicator): this
/// computer, or a server. Its menu lists the places.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteSpec {
    /// Where it runs now ("This computer").
    pub label: SharedString,
    /// Its icon.
    pub icon: IconName,
    /// The places to choose from (commands).
    pub menu: Vec<MenuItem>,
}

/// What File → Open… opens: the kinds the app reads, where to start, and what to do with the
/// file picked.
#[derive(Clone)]
pub struct OpenSpec {
    /// What the app opens (an empty list: any file).
    pub kinds: Vec<FileKind>,
    /// The folder the picker starts in (home when `None` or unreadable).
    pub start: Option<std::path::PathBuf>,
    /// The app's recent files, newest first, listed under Places.
    pub recent: Rc<dyn Fn(&App) -> Vec<std::path::PathBuf>>,
    /// Opens what was picked.
    pub open: Rc<dyn Fn(std::path::PathBuf, &mut Window, &mut App)>,
}

impl OpenSpec {
    /// Opens `kinds` with `open`; no recent files, starting at home.
    pub fn new(kinds: Vec<FileKind>, open: impl Fn(std::path::PathBuf, &mut Window, &mut App) + 'static) -> Self {
        Self { kinds, start: None, recent: Rc::new(|_| Vec::new()), open: Rc::new(open) }
    }

    /// Lists the app's recent files under Places.
    pub fn recent(mut self, recent: impl Fn(&App) -> Vec<std::path::PathBuf> + 'static) -> Self {
        self.recent = Rc::new(recent);
        self
    }

    /// Starts the picker in `dir`.
    pub fn start(mut self, dir: impl Into<std::path::PathBuf>) -> Self {
        self.start = Some(dir.into());
        self
    }
}

/// What an app hands the frame.
pub struct ShellSpec {
    /// The app's name: its mark at the left of the title bar, and the window's.
    pub app_name: SharedString,
    /// Its commands.
    pub registry: Registry,
    /// What File → Open… opens; no Open… item without it.
    pub open: Option<OpenSpec>,
    /// File's entries after Open… (Open recent, Save, Export…; Settings and Quit are added).
    pub file_menu: Vec<MenuItem>,
    /// Older name of [`ShellSpec::file_menu`]: its entries follow `file_menu`'s.
    pub app_menu: Vec<MenuItem>,
    /// Edit's entries (Undo, Redo, Copy…); no Edit menu when empty.
    pub edit_menu: Vec<MenuItem>,
    /// View's entries (the layout toggles and the theme are added).
    pub view_menu: Vec<MenuItem>,
    /// The Help menu's entries (the links, then the search, are added).
    pub help_menu: Vec<MenuItem>,
    /// Links the app registers (its documentation, its issues): each a `help.<id>` command, listed
    /// in Help after [`ShellSpec::help_menu`].
    pub help_links: Vec<HelpLink>,
    /// Its workspaces, in the switcher's order.
    pub workspaces: Vec<WorkspaceSpec>,
    /// Its panels, around whichever workspace shows ([`super::PanelSpec`]).
    pub panels: Vec<super::PanelSpec>,
    /// Where the layout of the panels is kept (none: it lasts as long as the window).
    pub layout: crate::layout::LayoutFiles,
    /// Starts with the built-in layout and script panels off, whatever the layout file says; also
    /// so with `--safe` or `KITCHEN_SAFE=1` ([`crate::layout::safe_start`]).
    pub safe: bool,
    /// Its Settings sections (after the built-in Appearance).
    pub settings: Vec<SettingsSection>,
    /// Its Programs pages (what it installs beside itself: sorter programs, models); none: no
    /// Programs window.
    pub programs: Vec<ProgramsPage>,
    /// Commands shown as icon buttons at the right of the title bar (side panels…).
    pub layout_toggles: Vec<SharedString>,
    /// Where the app runs.
    pub remote: Option<RemoteSpec>,
    /// Whether the app records who works ([`crate::people`]): the title bar's person button and a
    /// People section at the end of Settings. The app [`crate::people::load`]s the people first.
    pub people: bool,
    /// Whether the status bar shows this computer's load (off in tests).
    pub meters: bool,
    /// The app's own readings in the status bar, before the jobs (the frame's numbers, a device).
    pub status_items: Option<StatusItems>,
    /// What the app shows in the middle of the title bar (a live run's state and clock). Centred
    /// on the window when the bar shows labels ([`TitleFit::labels`]); narrower, it follows the
    /// view switcher so it never covers it.
    pub title_centre: Option<StatusItems>,
}

/// A page of the Programs window, registered by the app: what it lists (sorter programs,
/// models), where they are installed.
pub struct ProgramsPage {
    /// Its name in the list ("Sorters", "Models").
    pub title: SharedString,
    /// Its icon in the list.
    pub icon: IconName,
    /// The folder they are installed in, shown with Open (none: not shown).
    pub folder: Option<Rc<dyn Fn(&App) -> Option<std::path::PathBuf>>>,
    /// The page.
    pub body: SectionBody,
}

impl ProgramsPage {
    /// A page `title` drawing `body`.
    pub fn new(
        title: impl Into<SharedString>,
        icon: IconName,
        body: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self { title: title.into(), icon, folder: None, body: Rc::new(body) }
    }

    /// Shows the install folder `folder` gives, with Open.
    pub fn folder(mut self, folder: impl Fn(&App) -> Option<std::path::PathBuf> + 'static) -> Self {
        self.folder = Some(Rc::new(folder));
        self
    }
}

/// A web page the Help menu opens (registered by the app: [`ShellSpec::help_links`]).
#[derive(Clone, Debug)]
pub struct HelpLink {
    /// Its command is `help.<id>` (`docs`, `issues`).
    pub id: SharedString,
    /// Its name in the menu.
    pub title: SharedString,
    /// Its icon in the menu.
    pub icon: IconName,
    /// The page it opens.
    pub url: SharedString,
    /// One line for the command's tooltip.
    pub hint: SharedString,
}

impl HelpLink {
    /// The app's documentation at `url`.
    pub fn docs(app: &str, url: impl Into<SharedString>) -> Self {
        Self {
            id: "docs".into(),
            title: "Documentation".into(),
            icon: IconName::BookOpen,
            url: url.into(),
            hint: format!("Open the {app} documentation in your browser").into(),
        }
    }

    /// Where to report a bug or ask for a feature (`url`).
    pub fn issues(url: impl Into<SharedString>) -> Self {
        Self {
            id: "issues".into(),
            title: "Report an issue".into(),
            icon: IconName::ExternalLink,
            url: url.into(),
            hint: "Report a bug or ask for a feature".into(),
        }
    }
}

/// Draws the app's readings in the status bar.
pub type StatusItems = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

impl ShellSpec {
    /// An app named `app_name` with `registry` and `workspaces`, the rest empty.
    pub fn new(app_name: impl Into<SharedString>, registry: Registry, workspaces: Vec<WorkspaceSpec>) -> Self {
        Self {
            app_name: app_name.into(),
            registry,
            open: None,
            file_menu: Vec::new(),
            app_menu: Vec::new(),
            edit_menu: Vec::new(),
            view_menu: Vec::new(),
            help_menu: Vec::new(),
            help_links: Vec::new(),
            workspaces,
            panels: Vec::new(),
            layout: crate::layout::LayoutFiles::default(),
            safe: false,
            settings: Vec::new(),
            programs: Vec::new(),
            layout_toggles: Vec::new(),
            remote: None,
            people: false,
            meters: true,
            status_items: None,
            title_centre: None,
        }
    }
}

/// What the frame tells the app.
#[derive(Clone, Debug, PartialEq)]
pub enum ShellEvent {
    /// The user changed the look in the title bar or Settings: store it in the preferences.
    LookChanged(Look),
    /// The user switched workspace.
    WorkspaceChanged(SharedString),
}
