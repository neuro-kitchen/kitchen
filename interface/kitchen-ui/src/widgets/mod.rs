//! Small pieces both apps use: an accent picker, a titled section, a labelled row, a slider, a dropdown of fixed
//! options, a stepper and a dragged number, a colour swatch, a centred empty state, an icon
//! button, a key chip, panes as cards with icon rails, a resize edge, a header and what a hidden pane
//! leaves, a rail of tool groups, a live source's controls; and the text views: code ([`CodeView`]), diffs ([`DiffView`]) and light markdown
//! ([`TextView`]). Plain data in, no store; colours from the current look
//! ([`crate::theme::color`]).

mod accent_picker;
mod button;
mod code_view;
mod diff_view;
mod empty;
mod key_chip;
mod live_bar;
mod menu_select;
mod panel_header;
mod panes;
mod row;
mod section;
mod setting;
mod slider;
mod stepper;
mod swatch;
mod text_view;
mod tool_rail;

pub use accent_picker::{AccentChanged, AccentPicker};
pub use button::icon_button;
pub use code_view::{CellMark, CellRun, CellRunKind, CodeChanged, CodeLanguage, CodeView, code_zoom, set_code_zoom};
pub use diff_view::{DiffEvent, DiffMode, DiffView, HunkDecision};
pub use empty::EmptyState;
pub use key_chip::{
    ShowKeys, key_chip, key_hint, key_label, keys_shown, redraw_on_modifiers, set_show_keys, show_keys,
};
pub use live_bar::{LiveAction, LiveBar, LiveState, live_bar};
pub use menu_select::MenuSelect;
pub use panel_header::{HEADER_HEIGHT, PanelHeader, hidden_pane};
pub use panes::{
    MAX_PANE, MIN_PANE, OnRailClick, PaneResize, PaneSide, RAIL_W, RailItem, RailMenu, pane, pane_corners,
    pane_drag_size, pane_edge, rail, rail_groups,
};
pub use row::row;
pub use section::Section;
pub use setting::{setting, setting_group};
pub use slider::{OnSlide, slider};
pub use stepper::{OnClick, OnStep, SCRUB_PX, scrub_field, scrub_label, stepper};
pub use swatch::swatch;
pub use text_view::TextView;
pub use tool_rail::{OnTool, ToolGroup, ToolItem, tool_rail};
