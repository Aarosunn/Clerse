//! Clerse UI library, one folder per feature. Pure, without gpui: `state`, `derive`,
//! `canvas::scene`, `app::route`, `canvas::select`, `fixtures`.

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
pub mod terminal_text;
pub mod undo;
pub mod viewer;
mod views;

// The tests in tests/ use the public `clerse_ui::` paths.
#[cfg(test)]
extern crate self as clerse_ui;
#[cfg(test)]
#[path = "../tests/derive_scene/mod.rs"]
mod derive_scene_tests;
#[cfg(test)]
#[path = "../tests/folder_settings.rs"]
mod folder_settings_tests;
#[cfg(test)]
#[path = "../tests/layers.rs"]
mod layers_tests;
#[cfg(test)]
#[path = "../tests/layout_work.rs"]
mod layout_work_tests;
#[cfg(test)]
#[path = "../tests/picture_formats.rs"]
mod picture_formats_tests;
#[cfg(test)]
#[path = "../tests/route_props.rs"]
mod route_props_tests;
#[cfg(test)]
#[path = "../tests/section_restart.rs"]
mod section_restart_tests;

/// A file in tests/ without its `mod` line would never run.
#[cfg(test)]
#[test]
fn every_tests_file_is_compiled_into_the_lib_tests() {
    let names = |dir: &std::path::Path| -> Vec<String> {
        (std::fs::read_dir(dir).unwrap())
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .collect()
    };
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let lib = include_str!("lib.rs");
    for name in names(&dir) {
        let folder = dir.join(&name);
        let file = match folder.is_dir() {
            true => format!("{name}/mod.rs"),
            false => name,
        };
        let line = format!("#[path = \"../tests/{file}\"]");
        assert!(lib.contains(&line), "tests/{file} has no `mod` in lib.rs");
        if folder.is_dir() {
            let root = std::fs::read_to_string(folder.join("mod.rs")).unwrap();
            for f in names(&folder).iter().filter(|f| *f != "mod.rs") {
                let line = format!("\nmod {};\n", f.trim_end_matches(".rs"));
                assert!(root.contains(&line), "{f} has no `mod` in {file}");
            }
        }
    }
}
