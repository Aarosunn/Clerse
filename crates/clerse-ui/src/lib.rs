//! Clerse UI library, one folder per feature. The pure model (`state`, `derive`) and the pure
//! scene data (`canvas::scene`, `app::route`, `canvas::select`, `fixtures`; no gpui) sit beside
//! the gpui code: `app` (workbench entity, daemon socket client, key bindings), `canvas`
//! (camera, layout, scene), `chat` (windows, composer, live turns), `btw` (side questions),
//! `popups` (radials, the Views list), `views` (View windows), `hub` (the menu / Home screens)
//! and `viewer`.

pub mod app;
pub mod args;
pub mod btw;
pub mod canvas;
pub mod chat;
pub mod derive;
pub mod fixtures;
pub mod hub;
pub mod markdown;
mod popups;
pub mod state;
pub mod undo;
pub mod viewer;
mod views;

// The former integration tests (see `autotests` in Cargo.toml): they still use the public
// `clerse_ui::` paths.
#[cfg(test)]
extern crate self as clerse_ui;
#[cfg(test)]
#[path = "../tests/derive_scene.rs"]
mod derive_scene_tests;
#[cfg(test)]
#[path = "../tests/layers.rs"]
mod layers_tests;
#[cfg(test)]
#[path = "../tests/no_colour_literals.rs"]
mod no_colour_literals_tests;
#[cfg(test)]
#[path = "../tests/picture_formats.rs"]
mod picture_formats_tests;
#[cfg(test)]
#[path = "../tests/route_props.rs"]
mod route_props_tests;
#[cfg(test)]
#[path = "../tests/section_restart.rs"]
mod section_restart_tests;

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
