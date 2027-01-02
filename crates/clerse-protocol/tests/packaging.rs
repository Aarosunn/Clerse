use std::fs;
use std::path::Path;
use std::process::Command;

const READY: &str = "CLERSE_VT_LIBRARY";

const TEXTS: [(&str, &str); 14] = [
    ("LICENSE", "Aaron Sun"),
    ("fig-commands.txt", "withfig/autocomplete"),
    ("icons.txt", "Lucide"),
    ("geist-fonts.txt", "The Geist Project Authors"),
    ("stix-two-math-font.txt", "The STIX Fonts Project Authors"),
    ("ghostty.txt", "Ghostty"),
    ("simdutf.txt", "The simdutf authors"),
    (
        "simdutf-pytorch.txt",
        "Copyright (c) 2016-     Facebook, Inc",
    ),
    ("highway.txt", "The Highway Project Authors"),
    ("uucode.txt", "Jacob Sandlund"),
    ("uucode-unicode.txt", "Copyright © 1991-2025 Unicode, Inc."),
    (
        "hoehrmann-utf8.txt",
        "Copyright (c) 2008-2009 Bjoern Hoehrmann",
    ),
    ("wuffs.txt", "The Wuffs Authors"),
    ("translate_c.txt", "Zig contributors"),
];

const PACKAGE: &str = r#"
install() {
  case $2 in
    */.target/release/*) command install "$1" /dev/null "$3" ;;
    *) command install "$@" ;;
  esac
}
package
"#;

fn with_the_recipe(script: &str, pkgdir: &Path, library: Option<&str>) -> String {
    let recipe = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dev/packaging/PKGBUILD");
    let mut bash = Command::new("bash");
    bash.args(["-eo", "pipefail", "-c"])
        .arg(format!("source \"$1\"\n{script}"))
        .arg("bash")
        .arg(recipe)
        .current_dir(pkgdir)
        .env("pkgdir", pkgdir)
        .env_remove(READY);
    if let Some(library) = library {
        bash.env(READY, library);
    }
    let done = bash.output().unwrap();
    assert!(done.status.success(), "{done:?}");
    String::from_utf8(done.stdout).unwrap()
}

#[test]
fn packaging_carries_the_licence_of_every_part() {
    let pkgdir = tempfile::tempdir().unwrap();
    with_the_recipe(PACKAGE, pkgdir.path(), None);
    let folder = pkgdir.path().join("usr/share/licenses/clerse");
    let is_missing = |(name, owner): &(&str, &str)| {
        let text = fs::read_to_string(folder.join(name)).unwrap_or_default();
        !text.contains(owner)
    };
    let missing: Vec<_> = TEXTS.into_iter().filter(is_missing).collect();
    assert!(missing.is_empty(), "not in the package: {missing:?}");
}

#[test]
fn packaging_asks_for_zig_only_without_a_ready_library() {
    let folder = tempfile::tempdir().unwrap();
    let asked = |library| {
        let said = with_the_recipe("echo \"${makedepends[*]}\"", folder.path(), library);
        said.trim().to_owned()
    };
    assert_eq!(asked(None), "cargo zig");
    assert_eq!(asked(Some("/ready/libghostty-vt.a")), "cargo");
}
