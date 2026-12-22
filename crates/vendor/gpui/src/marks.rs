//! Clerse patch: the elements named with [`crate::InteractiveElement::debug_selector`], told to one
//! listener after every drawn frame, in any build. Off (no listener) nothing is named or kept.

use std::sync::OnceLock;

use crate::{Bounds, Pixels, Size};

/// A named element as the last frame painted it.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    /// What it was named.
    pub name: String,
    /// How many named elements enclose it: marks come in paint order, parents first.
    pub depth: usize,
    /// Its box, window px.
    pub bounds: Bounds<Pixels>,
    /// The part of `bounds` its parents' clips let show (empty: none of it).
    pub visible: Bounds<Pixels>,
    /// How opaque it was painted, its parents' opacity included (above 0, at most 1).
    pub opacity: f32,
}

type Listener = Box<dyn Fn(&[Mark], Size<Pixels>) + Send + Sync>;

static LISTENER: OnceLock<Listener> = OnceLock::new();

/// Name elements from now on, and hand `f` each drawn frame's marks and the window's size. Call it
/// before the first window opens; only the first call counts.
pub fn on_marks(f: impl Fn(&[Mark], Size<Pixels>) + Send + Sync + 'static) {
    LISTENER.set(Box::new(f)).ok();
}

/// Whether a listener was set ([`on_marks`]).
#[inline]
pub fn marks_on() -> bool {
    LISTENER.get().is_some()
}

pub(crate) fn tell(marks: &[Mark], size: Size<Pixels>) {
    if let Some(f) = LISTENER.get() {
        f(marks, size);
    }
}
