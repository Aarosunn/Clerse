pub(crate) fn max_toggle(l: &mut crate::chat::live::Live, view: clerse_protocol::ViewId) {
    let max = l.ui.card_max != Some(view);
    l.ui.card_max = max.then_some(view);
    l.model.status = if max { SAY_MAX } else { "" }.into();
    l.dirty = true;
}

pub(crate) const SAY_MAX: &str = "View fills the Views window; double-click its header to restore";
