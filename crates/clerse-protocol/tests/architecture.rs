//! Which of our crates may depend on which (CLAUDE.md, "Architecture guardrails").

use std::path::{Path, PathBuf};

const UI: [&str; 3] = ["clerse-ui", "clerse-theme", "gpui"];
const DAEMON: [&str; 1] = ["clerse-daemon"];

const WHAT_TO_DO: &str = "\
The daemon knows no UI, and the UI reaches the daemon only through the socket. What both need belongs \
in clerse-protocol.";

fn top() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[derive(Debug, PartialEq)]
struct Dependency {
    name: String,
    /// Built for tests only.
    dev: bool,
}

/// Also those of one platform only. One under another name is there twice.
fn dependencies(manifest: &str) -> Vec<Dependency> {
    let mut found = vec![];
    let mut dev = None;
    let mut add = |name: &str, dev: bool| {
        let name = name.trim().trim_matches('"').to_owned();
        found.push(Dependency { name, dev });
    };
    for line in manifest.lines().map(str::trim) {
        if let Some(table) = line.strip_prefix('[') {
            let table = table.split(']').next().unwrap_or_default();
            let parts = table.rsplit_once("dependencies");
            let parts = parts.filter(|(_, name)| name.is_empty() || name.starts_with('.'));
            dev = parts.map(|(kind, _)| kind.ends_with("dev-"));
            if let Some((_, name)) = parts
                && let Some(name) = name.strip_prefix('.')
            {
                add(name, dev == Some(true));
            }
        } else if let Some(dev) = dev
            && !line.starts_with('#')
            && let Some((name, value)) = line.split_once(['.', '='])
        {
            add(name, dev);
            let given = format!("{name}={value}");
            if let Some((_, package)) = given.split_once("package") {
                let package = package.trim_start().strip_prefix('=');
                add(
                    package
                        .and_then(|p| p.split('"').nth(1))
                        .unwrap_or_default(),
                    dev,
                );
            }
        }
    }
    found
}

fn manifest(dir: &str) -> Vec<Dependency> {
    dependencies(&std::fs::read_to_string(top().join(dir).join("Cargo.toml")).unwrap())
}

#[test]
fn architecture_the_daemon_and_the_ui_do_not_depend_on_each_other() {
    let mut bad = vec![];
    for (dir, banned) in [
        ("crates/clerse-daemon", &UI[..]),
        ("crates/clerse-protocol", &[UI.as_slice(), &DAEMON].concat()),
        ("dev/clerse-tape", &DAEMON),
        ("crates/clerse-ui", &DAEMON),
        ("crates/clerse-ui/theme", &DAEMON),
    ] {
        let all = manifest(dir);
        assert!(!all.is_empty(), "{dir}: no dependencies found");
        // Two tests of the UI start a real daemon as their server.
        let is_server = |d: &Dependency| dir == "crates/clerse-ui" && d.dev;
        let not_allowed = all
            .iter()
            .filter(|d| banned.contains(&d.name.as_str()) && !is_server(d));
        bad.extend(not_allowed.map(|d| format!("{dir} depends on {}", d.name)));
    }
    assert!(bad.is_empty(), "{}\n\n{WHAT_TO_DO}", bad.join("\n"));
}

#[test]
fn architecture_only_integration_tests_of_the_ui_start_a_daemon() {
    let mut dirs = vec![top().join("crates/clerse-ui/src")];
    let mut bad = vec![];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if std::fs::read_to_string(&path).is_ok_and(|t| t.contains("clerse_daemon")) {
                bad.push(path.display().to_string());
            }
        }
    }
    assert!(bad.is_empty(), "{}\n\n{WHAT_TO_DO}", bad.join("\n"));
}

/// Another name for one of these would hide it from the crates that say `workspace = true`.
#[test]
fn architecture_the_workspace_renames_no_crate() {
    let text = std::fs::read_to_string(top().join("Cargo.toml")).unwrap();
    let renamed: Vec<_> = text
        .lines()
        .filter(|l| l.replace(' ', "").contains("package=\""))
        .collect();
    assert!(renamed.is_empty(), "{renamed:?}");
}

#[test]
fn architecture_every_way_to_name_a_dependency_is_read() {
    let read = |text: &str| -> Vec<(String, bool)> {
        dependencies(text)
            .into_iter()
            .map(|d| (d.name, d.dev))
            .collect()
    };
    for (text, name, dev) in [
        ("[dependencies]\ngpui.workspace = true", "gpui", false),
        ("[dependencies]\ngpui = \"1\"", "gpui", false),
        ("[dependencies]\n\"gpui\" = \"1\"", "gpui", false),
        ("[dependencies.gpui]\nversion = \"1\"", "gpui", false),
        ("[dev-dependencies]\ngpui = \"1\"", "gpui", true),
        ("[build-dependencies]\ngpui = \"1\"", "gpui", false),
        (
            "[target.'cfg(unix)'.dependencies]\ngpui = \"1\"",
            "gpui",
            false,
        ),
        (
            "[target.'cfg(unix)'.dev-dependencies.gpui]\nversion = \"1\"",
            "gpui",
            true,
        ),
        (
            "[dependencies]\nui = { package = \"gpui\", version = \"1\" }",
            "gpui",
            false,
        ),
        ("[dependencies.ui]\npackage = \"gpui\"", "gpui", false),
    ] {
        assert!(
            read(text).contains(&(name.to_owned(), dev)),
            "{text}: {:?}",
            read(text)
        );
    }
    let others =
        "[package]\nname = \"gpui\"\n[features]\ngpui = []\n[dependencies]\n# gpui = \"1\"\n";
    assert_eq!(read(others), []);
}
