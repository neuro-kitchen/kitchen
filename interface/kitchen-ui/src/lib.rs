//! The neuro-kitchen apps' shared UI (GPUI through gpui-kit).
//!
//! - [`theme`]: design tokens (spacing, type, radii, pane gaps), the shared grey neutrals, the
//!   app's accent [`theme::Palette`] or the user's own ([`theme::Rgb`]), light and dark;
//!   [`theme::apply`] hands them to gpui-kit.
//! - [`widgets`]: accent picker, section, labelled row, slider, dropdown, stepper, dragged
//!   number, swatch, empty state, icon button; code view (highlighting, errors), diff view (text
//!   or JSON, Accept / Reject per hunk), text view (light markdown); kind chips, metric tiles,
//!   help dots, form pages, page bars, nudges, cut text with a tooltip.
//! - [`diff`]: the line diffs the diff view shows, as plain data.
//! - [`chat`]: the agent chat pane (conversation and prompt; the app supplies the agent).
//! - [`param_editor`]: the parameters of any op that serializes to JSON, editable.
//! - [`timeline`]: an episodic memory of the work: what the person and the agent did over time,
//!   summarised into a few episodes, with the provenance of each action.
//! - [`tracks`]: a track timeline: one row per source (folding its streams into it), marks for
//!   runs, notes, revisions and epochs, the window shown and now.
//! - [`icons`]: what an app ships (its icon set and files) and the test that every icon its code
//!   names is shipped.
//!
//! Start-up: `gpui_kit::init(cx)`, then `theme::use_look(Look::new(MY_PALETTE), cx)`; open
//! windows with `gpui_kit::open_window`. `cargo run -p kitchen-ui --example gallery` shows every
//! widget.

#![warn(missing_docs)]

pub mod chat;
pub mod diff;
pub mod icons;
pub mod param_editor;
pub mod range_input;
pub mod theme;
pub mod timeline;
pub mod tracks;
pub mod when;
pub mod widgets;
pub mod window;

pub use param_editor::{Commit, ParamEditor, Params};
pub use theme::{Look, Palette, Rgb};
