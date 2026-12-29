//! Text that never overflows: it ends in an ellipsis when it does not fit, and the whole of it
//! shows in a tooltip.

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    Div, ElementId, InteractiveElement as _, ParentElement as _, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, div,
};

/// `text` in one line, cut with an ellipsis, whole in its tooltip; style it like any div.
pub fn truncated(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Stateful<Div> {
    let text = text.into();
    let tip = text.clone();
    div()
        .id(id)
        .min_w_0()
        .overflow_hidden()
        .truncate()
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .child(text)
}
