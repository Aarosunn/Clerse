pub use clerse_model::{derive, markdown, state, terminal_text, undo, viewer};

pub mod app;
pub mod args;
pub mod btw;
pub mod canvas;
pub mod chat;
pub(crate) mod figures;
pub mod fixtures;
pub mod hub;
mod popups;
pub mod terminal;
mod views;

#[cfg(test)]
extern crate self as clerse_ui;
#[cfg(test)]
#[path = "../tests/comes_back.rs"]
mod comes_back_tests;
#[cfg(test)]
#[path = "../tests/copy_conflict.rs"]
mod copy_conflict_tests;
#[cfg(test)]
#[path = "../tests/docked_files.rs"]
mod docked_files_tests;
#[cfg(test)]
#[path = "../tests/folder_settings.rs"]
mod folder_settings_tests;
#[cfg(test)]
#[path = "../tests/layers.rs"]
mod layers_tests;
#[cfg(test)]
#[path = "../tests/section_restart.rs"]
mod section_restart_tests;
#[cfg(test)]
#[path = "../tests/sent_once.rs"]
mod sent_once_tests;
#[cfg(test)]
#[path = "../tests/two_windows.rs"]
mod two_windows_tests;

#[cfg(test)]
#[test]
fn every_tests_file_is_compiled_into_the_lib_tests() {
    let names = |dir: &std::path::Path| -> Vec<String> {
        (std::fs::read_dir(dir).unwrap())
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .collect()
    };
    let top = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for package in [top.to_path_buf(), top.join("model")] {
        let dir = package.join("tests");
        let lib = std::fs::read_to_string(package.join("src/lib.rs")).unwrap();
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
}
