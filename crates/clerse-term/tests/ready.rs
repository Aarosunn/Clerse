use std::path::{Path, PathBuf};
use std::process::Command;

fn folder() -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ready");
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn path_whose_zig_fails() -> std::ffi::OsString {
    let tools = folder().join("no-zig");
    std::fs::create_dir_all(&tools).unwrap();
    match std::os::unix::fs::symlink("/bin/false", tools.join("zig")) {
        Err(why) if why.kind() != std::io::ErrorKind::AlreadyExists => panic!("{why}"),
        _ => {}
    }
    let before = std::env::var_os("PATH").unwrap();
    let all = std::iter::once(tools).chain(std::env::split_paths(&before));
    std::env::join_paths(all).unwrap()
}

fn assert_stops(library: &Path, target: &str, why: &str) {
    let built = Command::new(env!("CARGO"))
        .args(["check", "--offline", "--locked", "--target", target])
        .args([
            "--manifest-path",
            concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"),
        ])
        .arg("--target-dir")
        .arg(folder().join("target"))
        .env("CLERSE_VT_LIBRARY", library)
        .env("PATH", path_whose_zig_fails())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&built.stderr);
    let sentence =
        format!("CLERSE_VT_LIBRARY: {why}; without this variable, Zig builds the library.");
    assert!(!built.status.success(), "{said}");
    assert!(said.contains(&sentence), "not said: {sentence}\n{said}");
}

const HERE: &str = "x86_64-unknown-linux-gnu";

#[test]
fn a_path_that_names_no_file_stops_the_build() {
    let missing = folder().join("missing.a");
    for library in [missing.as_path(), Path::new("")] {
        let why = format!(
            "{:?} cannot be read (No such file or directory (os error 2))",
            library
        );
        assert_stops(library, HERE, &why);
    }
}

#[test]
fn a_file_with_another_checksum_stops_the_build() {
    let other = folder().join("other.a");
    std::fs::write(&other, "another library").unwrap();
    let sum = "8450b4c5fbdac3a99d72a55131e8e20cc2ba850333c64a30c244a392f543b058";
    let why = format!("{other:?} has the sha256 {sum}, not the pinned one");
    assert_stops(&other, HERE, &why);
}

#[test]
fn a_ready_library_is_only_taken_for_x86_64_linux_with_glibc() {
    let library = folder().join("unread.a");
    for target in ["x86_64-unknown-linux-musl", "aarch64-unknown-linux-gnu"] {
        let why = format!("the ready library is for {HERE} only, not for {target}");
        assert_stops(&library, target, &why);
    }
}
