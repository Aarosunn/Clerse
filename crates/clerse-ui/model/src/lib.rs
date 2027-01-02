pub mod app;
pub mod btw;
pub mod canvas;
pub mod chat;
pub mod derive;
pub mod figures;
pub mod fixtures;
pub mod hub;
pub mod markdown;
pub mod state;
pub mod terminal_text;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod undo;
pub mod viewer;

#[cfg(test)]
extern crate self as clerse_ui;
#[cfg(test)]
#[path = "../tests/derive_scene/mod.rs"]
mod derive_scene_tests;
#[cfg(test)]
#[path = "../tests/layout_work.rs"]
mod layout_work_tests;
#[cfg(test)]
#[path = "../tests/picture_formats.rs"]
mod picture_formats_tests;
