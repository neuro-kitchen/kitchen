//! Small pieces both apps use: an accent picker, a titled section, a labelled row, a slider, a dropdown of fixed
//! options, a stepper and a dragged number, a colour swatch, a centred empty state, an icon
//! button, a key chip, panes as cards with icon rails, a resize edge, a header and what a hidden pane
//! leaves, a rail of tool groups, a live source's controls, segmented kind chips, metric tiles,
//! a "?" that explains, a centred form page, a bar of registered pages, a nudge, cut text with a
//! tooltip; and the text views: code ([`CodeView`]), diffs ([`DiffView`]) and light markdown
//! ([`TextView`]). Plain data in, no store; colours from the current look
//! ([`crate::theme::color`]).

mod accent_picker;
mod button;
mod code_view;
mod diff_view;
mod empty;
mod form_page;
mod help_dot;
mod key_chip;
mod kind_chips;
mod live_bar;
mod menu_select;
mod metric_tile;
mod nudge;
mod page_bar;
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
mod truncated;

pub use accent_picker::{AccentChanged, AccentPicker};
pub use button::icon_button;
pub use code_view::{CellMark, CellRun, CellRunKind, CodeChanged, CodeLanguage, CodeView, code_zoom, set_code_zoom};
pub use diff_view::{DiffEvent, DiffMode, DiffView, HunkDecision};
pub use empty::EmptyState;
pub use form_page::{FORM_W, FORM_WIDE_W, FormPage, form_page};
pub use help_dot::{HelpDot, help_dot};
pub use key_chip::{
    ShowKeys, key_chip, key_hint, key_label, keys_shown, redraw_on_modifiers, set_show_keys, show_keys,
};
pub use kind_chips::{Chip, KindChips, kind_chips, resolve_chip};
pub use live_bar::{LiveAction, LiveBar, LiveState, live_bar};
pub use menu_select::MenuSelect;
pub use metric_tile::{MetricTile, TILE_MIN_W, Tone, metric_tile, tile_grid};
pub use nudge::{Nudge, NudgeChoice, NudgeMemo, nudge};
pub use page_bar::{PAGE_BAR_W, PageBar, PageItem, page_bar};
pub use panel_header::{HEADER_HEIGHT, PanelHeader, hidden_pane};
pub use panes::{
    MAX_PANE, MIN_PANE, OnRailClick, PaneResize, PaneSide, RAIL_W, RailItem, RailMenu, pane, pane_corners,
    pane_drag_size, pane_edge, pane_edge_look, rail, rail_groups,
};
pub use row::row;
pub use section::Section;
pub use setting::{setting, setting_group};
pub use slider::{OnSlide, slider};
pub use stepper::{OnClick, OnStep, SCRUB_PX, scrub_field, scrub_label, stepper};
pub use swatch::swatch;
pub use text_view::TextView;
pub use tool_rail::{OnTool, ToolGroup, ToolItem, tool_rail};
pub use truncated::truncated;
