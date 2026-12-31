use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use std::{env, ffi::OsString, fs};

use tempfile::TempDir;

const PROGRAMS: [&str; 8] = [
    "sudo",
    "apt-get",
    "sysctl",
    "rustup",
    "curl",
    "tar",
    "zstd",
    "sha256sum",
];
const CURL: &str = r#"
for url; do :; done
[ "$1" = -LsSf ] && while [ $# -gt 1 ] && [ "$1" != -o ]; do shift; done
case "$url" in
  https://ziglang.org/*)
    mkdir "${2%.tar.xz}"
    printf '#!/bin/sh\n' >"${2%.tar.xz}/zig"
    chmod +x "${2%.tar.xz}/zig" ;;
esac
"#;
const NO_ZIG: &str = r#"
case "$*" in *ziglang.org*) echo "curl: (6) no such host" >&2; exit 6 ;; esac
"#;
const NO_APT: &str = r#"
n=0
while [ $n -lt 300 ]; do n=$((n + 1)); echo "Get: 100% of package $n"; done
echo "E: the last line" >&2
exit 100
"#;
const HANGS: &str = "exec sleep 40";
const HANGS_AND_STAYS: &str = "trap '' TERM\nexec sleep 40";

struct Runner(TempDir);

struct Ended {
    code: Option<i32>,
    said: String,
    after: Duration,
}

impl Ended {
    fn error(&self) -> &str {
        let errors = self.said.lines().filter(|line| line.contains("::error"));
        let errors: Vec<&str> = errors.collect();
        assert_eq!(errors.len(), 1, "{}", self.said);
        let told = errors[0].strip_prefix("::error title=setup failed::");
        told.expect(errors[0])
    }
}

impl Runner {
    fn new() -> Self {
        let runner = Self(tempfile::tempdir().unwrap());
        for folder in ["home/.cargo/bin", "tmp", "stand-ins"] {
            fs::create_dir_all(runner.at(folder)).unwrap();
        }
        for name in PROGRAMS {
            runner.stand_in(name, "");
        }
        runner.stand_in("sudo", r#"exec "$@""#);
        runner.stand_in("curl", CURL);
        runner
    }

    fn at(&self, path: &str) -> PathBuf {
        self.0.path().join(path)
    }

    fn stand_in(&self, name: &str, does: &str) {
        let file = self.at("stand-ins").join(name);
        let text = format!("#!/bin/sh\necho \"{name} $*\" >>\"$CALLS\"\n{does}\n");
        fs::write(&file, text).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn path(&self) -> OsString {
        let mut path = vec![self.at("stand-ins")];
        path.extend(env::split_paths(&env::var_os("PATH").unwrap()));
        let path = env::join_paths(path).unwrap();
        for name in PROGRAMS {
            let found = Command::new("bash")
                .args(["-c", "type -P \"$0\"", name])
                .env("PATH", &path)
                .output()
                .unwrap();
            let found = String::from_utf8(found.stdout).unwrap();
            assert_eq!(Path::new(found.trim()), self.at("stand-ins").join(name));
        }
        path
    }

    fn set_up(&self, seconds: u32) -> Ended {
        let top = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let began = Instant::now();
        let done = Command::new("bash")
            .arg(top.join("dev/scripts/ci/tools.sh"))
            .current_dir(self.at("tmp"))
            .env("PATH", self.path())
            .env("HOME", self.at("home"))
            .env("TMPDIR", self.at("tmp"))
            .env("CALLS", self.at("calls"))
            .env("GITHUB_ENV", self.at("later/steps"))
            .env("RUST", "1.0.0")
            .env("SETUP_SECONDS", seconds.to_string())
            .output()
            .unwrap();
        Ended {
            code: done.status.code(),
            said: String::from_utf8([done.stdout, done.stderr].concat()).unwrap(),
            after: began.elapsed(),
        }
    }

    fn calls(&self, start: &str) -> usize {
        let calls = fs::read_to_string(self.at("calls")).unwrap();
        calls.lines().filter(|call| call.starts_with(start)).count()
    }
}

#[test]
fn a_setup_that_fails_says_which_command() {
    let runner = Runner::new();
    runner.stand_in("apt-get", NO_APT);
    let ended = runner.set_up(600);
    assert_eq!(ended.code, Some(1), "{}", ended.said);
    let error = ended.error();
    let (command, output) = error.split_once("%0A").unwrap();
    assert!(command.starts_with("apt-get "), "{command}");
    assert!(command.ends_with(" update: failed with code 100"));
    assert!(output.ends_with("Get: 100%25 of package 300%0AE: the last line%0A"));
    let shown = error.replace("%0A", "\n").replace("%25", "%");
    assert!(shown.len() < 4096, "{}", shown.len());
    assert_eq!(runner.calls("apt-get "), 3);
}

#[test]
fn a_setup_that_hangs_ends_in_time() {
    let runner = Runner::new();
    runner.stand_in("apt-get", HANGS);
    let ended = runner.set_up(5);
    assert_eq!(ended.code, Some(1), "{}", ended.said);
    let command = ended.error().split("%0A").next().unwrap();
    assert!(command.starts_with("apt-get "), "{command}");
    assert!(command.ends_with(" update: out of time"), "{command}");
    assert!(ended.after < Duration::from_secs(30), "{:?}", ended.after);
}

#[test]
fn a_command_with_one_try_that_hangs_is_out_of_time() {
    for hangs in [HANGS, HANGS_AND_STAYS] {
        let runner = Runner::new();
        runner.stand_in("sysctl", hangs);
        let ended = runner.set_up(5);
        assert_eq!(ended.code, Some(1), "{}", ended.said);
        let command = ended.error().split("%0A").next().unwrap();
        assert!(command.starts_with("sysctl "), "{command}");
        assert!(command.ends_with(": out of time"), "{command}");
        assert!(ended.after < Duration::from_secs(30), "{:?}", ended.after);
    }
}

#[test]
fn a_zig_that_fails_alone_is_told() {
    let runner = Runner::new();
    fs::create_dir(runner.at("later")).unwrap();
    runner.stand_in("curl", NO_ZIG);
    let ended = runner.set_up(600);
    assert_eq!(ended.code, Some(1), "{}", ended.said);
    let (command, output) = ended.error().split_once("%0A").unwrap();
    assert!(command.contains("https://ziglang.org/"), "{command}");
    assert!(command.ends_with(": failed with code 6"), "{command}");
    assert!(output.ends_with("curl: (6) no such host%0A"), "{output}");
}

#[test]
fn two_failures_are_told_once() {
    let runner = Runner::new();
    runner.stand_in("curl", NO_ZIG);
    runner.stand_in("apt-get", NO_APT);
    let ended = runner.set_up(600);
    assert_eq!(ended.code, Some(1), "{}", ended.said);
    assert!(ended.error().starts_with("apt-get "), "{}", ended.said);
}

#[test]
fn a_failure_between_the_commands_is_told_too() {
    let ended = Runner::new().set_up(600);
    assert_eq!(ended.code, Some(1), "{}", ended.said);
    assert_eq!(ended.error(), "the setup ended with code 1%0A");
}

#[test]
fn a_second_try_is_enough() {
    let runner = Runner::new();
    fs::create_dir(runner.at("later")).unwrap();
    let once = r#"[ -e "$HOME/tried" ] || { : >"$HOME/tried"; exit 100; }"#;
    runner.stand_in("apt-get", once);
    let ended = runner.set_up(600);
    assert_eq!(ended.code, Some(0), "{}", ended.said);
    assert!(!ended.said.contains("::error"), "{}", ended.said);
    assert_eq!(runner.calls("apt-get "), 3);
}

#[test]
fn a_failure_shows_only_its_own_output() {
    let runner = Runner::new();
    let once = r#"[ -e "$HOME/tried" ] || { : >"$HOME/tried"; echo "of apt" >&2; exit 100; }"#;
    runner.stand_in("apt-get", once);
    runner.stand_in("sysctl", "echo \"of sysctl\" >&2\nexit 1");
    let ended = runner.set_up(600);
    let (command, output) = ended.error().split_once("%0A").unwrap();
    assert!(command.starts_with("sysctl "), "{command}");
    assert_eq!(output, "of sysctl%0A");
}
