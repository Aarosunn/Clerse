//! Which of our crates may depend on which (CLAUDE.md, "Architecture guardrails").

use std::path::{Path, PathBuf};

const UI: [&str; 5] = [
    "clerse-ui",
    "clerse-model",
    "clerse-theme",
    "clerse-genui",
    "gpui",
];
const DAEMON: [&str; 1] = ["clerse-daemon"];
const FOR_TESTS_ONLY: [&str; 1] = ["clerse-far"];

const WHAT_TO_DO: &str = "\
The daemon knows no UI, and the UI reaches the daemon only through the socket. What both need belongs \
in clerse-protocol. clerse-model knows nothing of the crate that draws it.";

fn top() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[derive(Clone, Debug, PartialEq)]
struct Dependency {
    name: String,
    dev: bool,
}

fn dependencies(manifest: &str) -> Vec<Dependency> {
    let mut found = vec![];
    let mut dev = None;
    let mut add = |name: &str, dev: bool| {
        let name = name.trim().trim_matches(['"', '\'']).to_owned();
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
                        .and_then(|p| p.split(['"', '\'']).nth(1))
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
        ("crates/clerse-sprig", &[UI.as_slice(), &DAEMON].concat()),
        ("dev/clerse-tape", &DAEMON),
        ("crates/clerse-genui", &DAEMON),
        ("crates/clerse-ui", &DAEMON),
        ("crates/clerse-ui/model", &["clerse-ui", "clerse-daemon"]),
        ("crates/clerse-ui/theme", &DAEMON),
    ] {
        let all = manifest(dir);
        assert!(!all.is_empty(), "{dir}: no dependencies found");
        let is_server = |d: &Dependency| dir == "crates/clerse-ui" && d.dev;
        let not_allowed = all
            .iter()
            .filter(|d| banned.contains(&d.name.as_str()) && !is_server(d));
        bad.extend(not_allowed.map(|d| format!("{dir} depends on {}", d.name)));
    }
    assert!(bad.is_empty(), "{}\n\n{WHAT_TO_DO}", bad.join("\n"));
}

fn test_tools_outside_of_tests(manifest: &str) -> Vec<String> {
    let all = dependencies(manifest).into_iter();
    all.filter(|d| !d.dev && FOR_TESTS_ONLY.contains(&d.name.as_str()))
        .map(|d| d.name)
        .collect()
}

fn members() -> Vec<String> {
    let text = std::fs::read_to_string(top().join("Cargo.toml")).unwrap();
    let list = text.lines().find_map(|l| l.strip_prefix("members = "));
    let quoted = list.unwrap().split('"').skip(1).step_by(2);
    quoted.map(str::to_owned).collect()
}

#[test]
fn architecture_the_far_machine_is_for_tests_only() {
    let line = "clerse-far = { path = \"../clerse-far\" }";
    for table in [
        "dependencies",
        "build-dependencies",
        "target.'cfg(unix)'.dependencies",
    ] {
        let manifest = format!("[{table}]\n{line}");
        assert_eq!(test_tools_outside_of_tests(&manifest), ["clerse-far"]);
    }
    let in_tests = format!("[dev-dependencies]\n{line}");
    assert!(test_tools_outside_of_tests(&in_tests).is_empty());

    let members = members();
    assert!(members.iter().any(|dir| dir == "crates/clerse-far"));
    for dir in members {
        let manifest = std::fs::read_to_string(top().join(&dir).join("Cargo.toml")).unwrap();
        let bad = test_tools_outside_of_tests(&manifest);
        assert!(bad.is_empty(), "{dir} ships {bad:?}: only tests may use it");
    }
}

fn files_with(word: &str, dir: &str) -> Vec<String> {
    let mut dirs = vec![top().join(dir)];
    let mut found = vec![];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if std::fs::read_to_string(&path).is_ok_and(|t| t.contains(word)) {
                let path = path.strip_prefix(top()).unwrap();
                found.push(path.display().to_string());
            }
        }
    }
    found.sort();
    found
}

#[test]
fn architecture_only_integration_tests_of_the_ui_start_a_daemon() {
    let mut bad = files_with("clerse_daemon", "crates/clerse-ui/src");
    bad.extend(files_with("clerse_daemon", "crates/clerse-ui/model"));
    assert!(bad.is_empty(), "{}\n\n{WHAT_TO_DO}", bad.join("\n"));
}

#[test]
fn architecture_tests_of_the_daemon_reach_the_database_only_through_the_harness() {
    assert_eq!(
        files_with("rusqlite", "crates/clerse-daemon/tests"),
        ["crates/clerse-daemon/tests/daemon/harness.rs"],
        "use `Env::db` or `Db::open` of the harness; what `Db` cannot do yet belongs there"
    );
}

#[test]
fn architecture_the_workspace_renames_no_crate() {
    let renamed = |text: &str| -> Vec<String> {
        let names_a_package = |line: &&str| {
            let line = line.replace([' ', '\t'], "");
            ["package=\"", "package='"].iter().any(|p| line.contains(p))
        };
        (text.lines().filter(names_a_package).map(str::to_owned)).collect()
    };
    for line in [
        "a = { package = \"b\", version = \"1\" }",
        "a = { package='b' }",
    ] {
        assert_eq!(renamed(line), [line]);
    }
    let text = std::fs::read_to_string(top().join("Cargo.toml")).unwrap();
    assert_eq!(renamed(&text), [""; 0]);
}

const SPRIGS: &str = "crates/sprigs/";
const MAY_NAME_A_SPRIG: [&str; 2] = ["crates/clerse-ui", "crates/clerse-daemon"];

const ABOUT_SPRIGS: &str = "\
The core never names a sprig (docs/spec/SPRIGS.md). Only the lists in main.rs of clerse-ui and \
clerse-daemon do, and what the daemon lists needs no UI. Let the core offer a point, and the sprig use it.";

#[derive(Clone)]
struct Member {
    dir: String,
    name: String,
    needs: Vec<Dependency>,
    sources: Vec<(String, String)>,
}

fn sources(dir: &Path) -> Vec<(String, String)> {
    let mut found = vec![];
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if !path.join("Cargo.toml").exists() {
                found.extend(sources(&path));
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            let name = path.strip_prefix(top()).unwrap().display().to_string();
            found.push((name, std::fs::read_to_string(&path).unwrap()));
        }
    }
    found
}

fn member(dir: String) -> Member {
    let text = std::fs::read_to_string(top().join(&dir).join("Cargo.toml")).unwrap();
    let name = text.lines().find_map(|l| l.strip_prefix("name = \""));
    Member {
        name: name.unwrap().trim_end_matches('"').to_owned(),
        needs: dependencies(&text),
        sources: sources(&top().join(&dir)),
        dir,
    }
}

fn reached_from<'a>(name: &'a str, all: &'a [Member]) -> Vec<&'a str> {
    let mut found = vec![name];
    let mut at = 0;
    while let Some(name) = found.get(at) {
        let member = all.iter().find(|m| m.name == *name);
        for need in member.iter().flat_map(|m| &m.needs).filter(|n| !n.dev) {
            if !found.contains(&need.name.as_str()) {
                found.push(&need.name);
            }
        }
        at += 1;
    }
    found
}

fn sprigs_named_by_the_core(all: &[Member]) -> Vec<String> {
    let (sprigs, core): (Vec<_>, Vec<_>) = all.iter().partition(|m| m.dir.starts_with(SPRIGS));
    let mut bad = vec![];
    for member in core {
        let may = MAY_NAME_A_SPRIG.contains(&member.dir.as_str());
        let list = format!("{}/src/main.rs", member.dir);
        for sprig in &sprigs {
            if !may && member.needs.iter().any(|n| n.name == sprig.name) {
                bad.push(format!("{} depends on {}", member.dir, sprig.name));
            }
            let word = sprig.name.replace('-', "_");
            let named = (member.sources.iter())
                .filter(|(file, text)| text.contains(&word) && !(may && *file == list));
            bad.extend(named.map(|(file, _)| format!("{file} names {}", sprig.name)));
        }
    }
    let of_the_daemon = reached_from(DAEMON[0], all).into_iter();
    let ui = of_the_daemon.filter(|name| UI.contains(name));
    bad.extend(ui.map(|name| format!("the daemon reaches {name}")));
    bad
}

#[test]
fn architecture_the_core_names_no_sprig() {
    let real: Vec<Member> = members().into_iter().map(member).collect();
    assert!(real.iter().any(|m| m.dir == "crates/clerse-sprig"));
    let bad = sprigs_named_by_the_core(&real);
    assert!(bad.is_empty(), "{}\n\n{ABOUT_SPRIGS}", bad.join("\n"));

    let need = |name: &str| Dependency {
        name: name.to_owned(),
        dev: false,
    };
    let sprig = |name: &str, needs: &[&str]| Member {
        dir: format!("{SPRIGS}{name}"),
        name: name.to_owned(),
        needs: needs.iter().map(|n| need(n)).collect(),
        sources: vec![],
    };
    let with = |dir: &str, needs: &[&str], file: &str| {
        let mut all = real.clone();
        let core = all.iter_mut().find(|m| m.dir == dir).unwrap();
        core.needs.extend(needs.iter().map(|n| need(n)));
        if !file.is_empty() {
            let text = format!("use {}::HALF;", "some-text".replace('-', "_"));
            core.sources.push((format!("{dir}/{file}"), text));
        }
        all.push(sprig("some-text", &["clerse-sprig"]));
        all.push(sprig("some-window", &["some-text", "clerse-theme"]));
        all.push(sprig("some-bridge", &["some-window"]));
        sprigs_named_by_the_core(&all)
    };
    for dir in MAY_NAME_A_SPRIG {
        assert_eq!(with(dir, &["some-text"], "src/main.rs"), [""; 0]);
        let refused = format!("{dir}/src/lib.rs names some-text");
        assert_eq!(with(dir, &["some-text"], "src/lib.rs"), [refused]);
    }
    for dir in real.iter().map(|m| &*m.dir) {
        if !MAY_NAME_A_SPRIG.contains(&dir) {
            let refused = [
                format!("{dir} depends on some-text"),
                format!("{dir}/src/main.rs names some-text"),
            ];
            assert_eq!(with(dir, &["some-text"], "src/main.rs"), refused);
        }
    }
    for half in ["some-window", "some-bridge"] {
        let refused = with("crates/clerse-daemon", &[half], "");
        assert!(refused.contains(&"the daemon reaches clerse-theme".to_owned()));
        assert_eq!(with("crates/clerse-ui", &[half], ""), [""; 0]);
    }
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
        ("[dependencies]\n'gpui' = \"1\"", "gpui", false),
        ("[dependencies.'gpui']\nversion = \"1\"", "gpui", false),
        ("[dependencies.ui]\npackage = 'gpui'", "gpui", false),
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
