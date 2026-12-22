//! A card fills its Views window, and goes back (a double-click on its header). Dragging a card is
//! `canvas::carrying`.

/// Card `view` fills its Views window, or goes back to its tile.
pub(crate) fn max_toggle(l: &mut crate::chat::live::Live, view: clerse_protocol::ViewId) {
    let max = l.ui.card_max != Some(view);
    l.ui.card_max = max.then_some(view);
    l.model.status = if max { SAY_MAX } else { SAY_UNMAX }.into();
    l.dirty = true;
}

/// What the status line says when a card fills its window, and when it goes back.
pub const SAY_MAX: &str = "View fills the Views window; double-click its header to restore";
pub const SAY_UNMAX: &str = "View back in its tile";
