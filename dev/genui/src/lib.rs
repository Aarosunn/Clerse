//! Generated UI: Claude writes a small language inside its reply, and it forms as it streams.
//!
//! reply text → [`lang`] (forgiving, whole reply every time) → [`build`] (target tree, pure)
//! → [`motion`] (springs from what is on screen to the target) → [`paint`] (gpui).
//! In front of it all [`pace`] evens out the bursts the text arrives in; diagrams get their stroke
//! order from [`score`].
//! Only `paint` knows gpui; the rest is plain data, so forming is tested frame by frame.

pub mod build;
pub mod lang;
pub mod layered;
pub mod motion;
pub mod node;
pub mod pace;
pub mod paint;
pub mod score;
