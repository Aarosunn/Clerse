//! The commands for a run with a fake CLI never reach the user's own projects.

use std::path::Path;

fn text(file: &str) -> String {
    let top = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(top.join(file)).unwrap()
}

#[test]
fn a_documented_run_with_its_own_data_drops_an_inherited_clerse_home() {
    for file in [
        "justfile",
        "docs/DEVELOPING.md",
        "crates/clerse-daemon/README.md",
    ] {
        let text = text(file);
        let runs: Vec<&str> = text.split("env -u CLERSE_HOME ").collect();
        assert!(
            !runs[0].contains("CLERSE_DATA_DIR="),
            "{file}: CLERSE_HOME wins over CLERSE_DATA_DIR, so begin the command with \
             `env -u CLERSE_HOME`"
        );
        for run in &runs[1..] {
            assert_eq!(run.matches("CLERSE_DATA_DIR=").count(), 1, "{file}: {run}");
        }
    }
}

#[test]
fn the_fake_recipe_keeps_a_data_folder_that_was_given() {
    let given = r#" CLERSE_DATA_DIR="${CLERSE_DATA_DIR:-{{justfile_directory()}}/.runs/fake}" "#;
    assert!(text("justfile").contains(given));
}
