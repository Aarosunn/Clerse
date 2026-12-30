use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, os::unix::fs::PermissionsExt};

use tempfile::TempDir;

const VERSION: &str = "0.17.1";
const SUM: &str = "3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a";
const FOLDER: &str = "zig-x86_64-linux-0.17.1";
const URL: &str = "https://ziglang.org/download/0.17.1/zig-x86_64-linux-0.17.1.tar.xz";

const CURL: &str = r#"#!/bin/sh
for url; do :; done
echo "$*" >>"$STAND_INS/calls"
case "$url" in
  https://get.nexte.st/*) exec cat "$STAND_INS/nextest.tar.gz" ;;
  https://ziglang.org/*) while [ "$1" != -o ]; do shift; done; exec cp "$STAND_INS/zig.tar.xz" "$2" ;;
esac
exit 6
"#;
const ZIG: &str = r#"#!/bin/sh
[ "$1" = env ] && [ -d "$(dirname "$(readlink -f "$0")")/lib" ]
"#;

fn script() -> String {
    let top = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::read_to_string(top.join("dev/scripts/ci/tools.sh")).unwrap()
}

fn program(file: &Path, text: &str) {
    fs::write(file, text).unwrap();
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
}

fn stdout(command: &mut Command) -> String {
    let done = command.output().unwrap();
    assert!(done.status.success(), "{command:?}: {done:?}");
    String::from_utf8(done.stdout).unwrap()
}

struct Runner(TempDir);

struct Ended {
    code: Option<i32>,
    said: String,
    zig_downloads: Vec<String>,
}

impl Runner {
    fn new() -> Self {
        let runner = Self(tempfile::tempdir().unwrap());
        for folder in ["home/.cargo/bin", "tmp", "stand-ins"] {
            fs::create_dir_all(runner.at(folder)).unwrap();
        }
        program(&runner.at("stand-ins/sudo"), "#!/bin/sh\n");
        program(&runner.at("stand-ins/rustup"), "#!/bin/sh\n");
        program(&runner.at("stand-ins/curl"), CURL);
        stdout(
            Command::new("tar")
                .arg("czf")
                .arg(runner.at("stand-ins/nextest.tar.gz"))
                .args(["-T", "/dev/null"]),
        );
        runner
    }

    fn at(&self, path: &str) -> PathBuf {
        self.0.path().join(path)
    }

    fn offer_zig(&self, folders: &[&str]) -> String {
        let archive = self.at("stand-ins/zig.tar.xz");
        for folder in folders {
            fs::create_dir_all(self.at("offered").join(folder)).unwrap();
        }
        program(&self.at("offered").join(FOLDER).join("zig"), ZIG);
        stdout(
            Command::new("tar")
                .arg("cJf")
                .arg(&archive)
                .arg("-C")
                .arg(self.at("offered"))
                .arg(FOLDER),
        );
        let sum = stdout(Command::new("sha256sum").arg(&archive));
        sum.split(' ').next().unwrap().to_owned()
    }

    fn set_up(&self, script: &str) -> Ended {
        fs::write(self.at("tools.sh"), script).unwrap();
        let mut path = vec![self.at("stand-ins")];
        path.extend(env::split_paths(&env::var_os("PATH").unwrap()));
        let done = Command::new("bash")
            .arg(self.at("tools.sh"))
            .current_dir(self.at("tmp"))
            .env("HOME", self.at("home"))
            .env("TMPDIR", self.at("tmp"))
            .env("STAND_INS", self.at("stand-ins"))
            .env("PATH", env::join_paths(path).unwrap())
            .env("RUST", "1.0.0")
            .output()
            .unwrap();
        let calls = fs::read_to_string(self.at("stand-ins/calls")).unwrap();
        Ended {
            code: done.status.code(),
            said: String::from_utf8([done.stdout, done.stderr].concat()).unwrap(),
            zig_downloads: calls
                .lines()
                .filter(|call| call.contains("ziglang.org"))
                .map(str::to_owned)
                .collect(),
        }
    }

    fn zigs(&self) -> String {
        stdout(
            Command::new("find")
                .arg(self.at("home"))
                .args(["-name", "zig"]),
        )
    }
}

#[test]
fn a_wrong_checksum_ends_the_setup_before_unpacking() {
    let runner = Runner::new();
    runner.offer_zig(&[&format!("{FOLDER}/lib")]);
    let ended = runner.set_up(&script());
    assert_eq!(ended.code, Some(1), "{}", ended.said);
    let sentence = format!("the checksum of Zig {VERSION} is wrong");
    assert!(ended.said.contains(&sentence), "{}", ended.said);
    assert_eq!(ended.zig_downloads.len(), 1, "{:?}", ended.zig_downloads);
    assert_eq!(runner.zigs(), "");
}

#[test]
fn a_download_that_fails_three_times_ends_the_setup() {
    let runner = Runner::new();
    let ended = runner.set_up(&script());
    assert_eq!(ended.code, Some(1), "{}", ended.said);
    assert_eq!(ended.zig_downloads.len(), 3, "{:?}", ended.zig_downloads);
    for call in &ended.zig_downloads {
        assert!(call.contains("--max-time "), "no time limit: {call}");
    }
    assert!(!ended.said.contains("checksum"), "{}", ended.said);
}

#[test]
fn the_setup_names_one_zig() {
    let script = script();
    assert_eq!(script.matches(VERSION).count(), 1);
    assert_eq!(script.matches(SUM).count(), 1);
    let ended = Runner::new().set_up(&script);
    let asked = ended.zig_downloads.first().expect("Zig is downloaded");
    assert_eq!(asked.split(' ').next_back(), Some(URL));
}

#[test]
fn a_right_checksum_puts_zig_beside_cargo_with_its_lib() {
    let runner = Runner::new();
    let sum = runner.offer_zig(&[&format!("{FOLDER}/lib")]);
    let ended = runner.set_up(&script().replace(SUM, &sum));
    assert_eq!(ended.code, Some(0), "{}", ended.said);
    let zig = fs::canonicalize(runner.at("home/.cargo/bin/zig")).unwrap();
    assert!(zig.with_file_name("lib").is_dir(), "{}", zig.display());
}

#[test]
fn a_zig_that_does_not_find_its_lib_ends_the_setup() {
    let runner = Runner::new();
    let sum = runner.offer_zig(&[FOLDER]);
    let ended = runner.set_up(&script().replace(SUM, &sum));
    assert_eq!(ended.code, Some(1), "{}", ended.said);
}
