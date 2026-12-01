//! Clerse UI library: the pure model (`state`), pure scene data (`scene`, `fixtures`, `route`,
//! `select`; no gpui), the daemon socket client (`client`) and the gpui `views`.

pub mod attach;
pub mod client;
pub mod derive;
pub mod fixtures;
pub mod layout;
pub mod markdown;
pub mod menu;
pub mod menu_fixtures;
pub mod menu_live;
pub mod picker;
pub mod placement;
pub mod prefs;
pub mod reader;
pub mod reader_fixtures;
pub mod rename;
pub mod route;
pub mod scene;
pub mod select;
pub mod state;
pub mod ui_state;
pub mod undo;
pub mod viewer;
pub mod views;

// The former integration tests (see `autotests` in Cargo.toml): they still use the public
// `clerse_ui::` paths.
#[cfg(test)]
extern crate self as clerse_ui;
#[cfg(test)]
#[path = "../tests/derive_scene.rs"]
mod derive_scene_tests;
#[cfg(test)]
#[path = "../tests/no_colour_literals.rs"]
mod no_colour_literals_tests;
#[cfg(test)]
#[path = "../tests/route_props.rs"]
mod route_props_tests;

/// Every file in tests/ is one of the modules above: a new one without its `mod` line would
/// never run.
#[cfg(test)]
#[test]
fn every_tests_file_is_compiled_into_the_lib_tests() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let lib = include_str!("lib.rs");
    for f in std::fs::read_dir(dir).unwrap() {
        let name = f.unwrap().file_name().into_string().unwrap();
        let line = format!("#[path = \"../tests/{name}\"]");
        assert!(lib.contains(&line), "tests/{name} has no `mod` in lib.rs");
    }
}
