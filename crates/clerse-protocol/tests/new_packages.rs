use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{env, ffi::OsString, fs};

use tempfile::TempDir;

const CHECKER: &str = "dev/scripts/ci/new-packages.py";
const PART: &str = "dev/scripts/ci/part.sh";
const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";
const DAY: u64 = 24 * 60 * 60;

const CURL: &str = r#"#!/bin/sh
echo "$*" >>"$STAND_INS/asked"
for url; do :; done
[ ! -e "$STAND_INS/offline" ] || { echo "curl: (6) no such host" >&2; exit 6; }
exec cat "$STAND_INS/index/${url##*/}"
"#;
const CARGO_DENY: &str = r#"#!/usr/bin/env python3
import json, os, sys, tomllib
told = os.environ["STAND_INS"]
if os.path.exists(f"{told}/broken"):
    sys.exit("failed to fetch advisory database")
with open("Cargo.lock", "rb") as file:
    lock = {(p["name"], p["version"]) for p in tomllib.load(file)["package"]}
found = 0
for line in open(f"{told}/faults"):
    name, version, code, severity, id = line.split()
    if (name, version) in lock:
        found += severity == "error"
        fields = {"code": code, "severity": severity, "message": f"{name} is bad", "graphs": [{"Krate": {"name": name, "version": version}}]}
        if id != "-":
            fields["advisory"] = {"id": id}
        print(json.dumps({"type": "diagnostic", "fields": fields}), file=sys.stderr)
print(json.dumps({"type": "summary", "fields": {}}), file=sys.stderr)
sys.exit(found > 0)
"#;

fn in_the_repo(path: &str) -> String {
    let top = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::read_to_string(top.join(path)).unwrap()
}

fn program(file: &Path, text: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
}

fn with_stand_ins(folder: &Path) -> OsString {
    let path = env::var_os("PATH").unwrap();
    let all = [folder.to_owned()]
        .into_iter()
        .chain(env::split_paths(&path));
    env::join_paths(all).unwrap()
}

fn date(days_ago: u64) -> String {
    let now = SystemTime::now() - Duration::from_secs(days_ago * DAY);
    let now = now.duration_since(UNIX_EPOCH).unwrap().as_secs();
    let done = Command::new("date")
        .args(["-u", "-d", &format!("@{now}"), "+%Y-%m-%dT%H:%M:%SZ"])
        .output()
        .unwrap();
    String::from_utf8(done.stdout).unwrap().trim().to_owned()
}

fn lock(packages: &[(&str, &str)]) -> String {
    let mut text = "version = 4\n".to_owned();
    for (name, version) in packages {
        text += &format!(
            "[[package]]\nname = \"{name}\"\nversion = \"{version}\"\nsource = \"{CRATES_IO}\"\n"
        );
    }
    text
}

fn crate_with(name: &str, more: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n{more}")
}

struct Repo(TempDir);

struct Ended {
    code: Option<i32>,
    said: String,
}

impl Ended {
    #[track_caller]
    fn stopped(&self, by: &str) {
        assert_eq!(self.code, Some(1), "{}", self.said);
        let error = self.said.lines().find(|l| l.starts_with("::error title="));
        let error = error.unwrap_or_else(|| panic!("{}", self.said));
        assert!(error.contains(by), "no {by:?} in {error}");
    }

    #[track_caller]
    fn passed(&self) {
        assert_eq!(self.code, Some(0), "{}", self.said);
    }

    #[track_caller]
    fn told(&self, what: &str) {
        let mut warnings = self.said.lines().filter(|l| l.starts_with("::warning"));
        assert!(warnings.any(|l| l.contains(what)), "{}", self.said);
    }
}

impl Repo {
    fn new() -> Self {
        let repo = Self(tempfile::tempdir().unwrap());
        program(&repo.at("stand-ins/curl"), CURL);
        program(&repo.at("stand-ins/cargo-deny"), CARGO_DENY);
        fs::write(repo.at("stand-ins/faults"), "").unwrap();
        fs::create_dir(repo.at("stand-ins/index")).unwrap();
        repo.git(".", &["init", "-q", "--bare", "origin"]);
        repo.git(".", &["init", "-q", "-b", "dock", "work"]);
        program(&repo.at("work").join(CHECKER), &in_the_repo(CHECKER));
        program(&repo.at("work").join(PART), &in_the_repo(PART));
        repo.write("deny.toml", "");
        repo.write("Cargo.toml", "[workspace]\nmembers = []\n");
        repo.write("daemon/Cargo.toml", &crate_with("clerse-daemon", ""));
        repo.write("math/Cargo.toml", &crate_with("clerse-math", ""));
        repo.write("Cargo.lock", &lock(&[("old", "1.0.0")]));
        repo.commit("dock");
        repo.git("work", &["remote", "add", "origin", "../origin"]);
        repo.git("work", &["push", "-q", "origin", "dock"]);
        repo.git("work", &["checkout", "-q", "-b", "job"]);
        repo
    }

    fn at(&self, path: &str) -> PathBuf {
        self.0.path().join(path)
    }

    fn git(&self, folder: &str, args: &[&str]) -> String {
        let done = self.run(folder, "git", args, &[]);
        assert!(done.status.success(), "{args:?}: {done:?}");
        String::from_utf8(done.stdout).unwrap().trim().to_owned()
    }

    fn run(&self, folder: &str, what: &str, args: &[&str], envs: &[(&str, &str)]) -> Output {
        let mut command = Command::new(what);
        command.args(args).current_dir(self.at(folder));
        for who in ["AUTHOR", "COMMITTER"] {
            command.env(format!("GIT_{who}_NAME"), "test");
            command.env(format!("GIT_{who}_EMAIL"), "test@clerse.invalid");
        }
        command
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("STAND_INS", self.at("stand-ins"))
            .env("PATH", with_stand_ins(&self.at("stand-ins")))
            .envs(envs.iter().copied());
        command.output().unwrap()
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.at("work").join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn commit(&self, message: &str) {
        self.git("work", &["add", "-A"]);
        self.git("work", &["commit", "-q", "-m", message]);
    }

    fn on_dock(&self, crates: &[(&str, &str, &str)]) {
        for (folder, name, more) in crates {
            self.write(&format!("{folder}/Cargo.toml"), &crate_with(name, more));
        }
        self.commit("dock");
        self.git("work", &["branch", "-f", "dock"]);
        self.git("work", &["push", "-q", "origin", "dock"]);
    }

    fn fault(&self, line: &str) {
        fs::write(self.at("stand-ins/faults"), line).unwrap();
    }

    fn published(&self, name: &str, version: &str, days_ago: u64) {
        let line = format!(
            "{{\"vers\":\"{version}\",\"pubtime\":\"{}\"}}\n",
            date(days_ago)
        );
        fs::write(self.at("stand-ins/index").join(name), line).unwrap();
    }

    fn yes(&self, entry: &str) {
        let script = in_the_repo(CHECKER);
        let list = "\nOWNER_SAID_YES = {";
        assert_eq!(script.matches(list).count(), 1);
        let given = script.replace(list, &format!("{list}{entry}, "));
        self.write(CHECKER, &given);
    }

    fn merged(&self, onto: &str) -> String {
        let job = self.git("work", &["rev-parse", "HEAD"]);
        let tree = self.git("work", &["rev-parse", "HEAD^{tree}"]);
        let args = ["commit-tree", &tree, "-p", onto, "-p", &job, "-m", "Merge"];
        self.git("work", &args)
    }

    fn on_github(&self, commit: &str, branch: &str) -> Ended {
        let to = format!("{commit}:refs/heads/{branch}");
        self.git("work", &["push", "-q", "origin", &to]);
        let from = format!("file://{}", self.at("origin").display());
        self.git(
            ".",
            &["clone", "-q", "--depth=1", "-b", branch, &from, "runner"],
        );
        let envs = [("GITHUB_ACTIONS", "true"), ("GITHUB_REF_NAME", branch)];
        let done = self.run("runner", PART, &["packages"], &envs);
        let said = [done.stdout, done.stderr].concat();
        Ended {
            code: done.status.code(),
            said: String::from_utf8(said).unwrap(),
        }
    }

    fn job(&self) -> Ended {
        self.commit("job");
        self.on_github(&self.merged("dock"), "ci/job")
    }
}

fn takes(packages: &[(&str, &str)]) -> Repo {
    let repo = Repo::new();
    for (name, version) in packages {
        repo.published(name, version, 400);
    }
    repo.write("Cargo.lock", &lock(packages));
    repo
}

const BAD: &str = "bad 1.0.0 vulnerability error RUSTSEC-2027-0001\n";
const OLD_IS_BAD: &str = "old 1.0.0 vulnerability error RUSTSEC-2027-0002\n";

#[test]
fn packages_a_fault_that_was_there_before_the_job_is_only_told() {
    for code in ["vulnerability", "unsound", "yanked"] {
        let repo = Repo::new();
        repo.fault(&format!("old 1.0.0 {code} error -\n"));
        repo.write("notes", "");
        let ended = repo.job();
        ended.passed();
        ended.told("old 1.0.0");
    }
}

#[test]
fn packages_a_job_that_brings_a_version_with_a_known_fault_is_stopped() {
    for found in [
        "vulnerability error",
        "vulnerability note",
        "unsound error",
        "unsound note",
        "yanked error",
        "yanked-ignored note",
    ] {
        let repo = takes(&[("old", "1.0.0"), ("bad", "1.0.0")]);
        repo.fault(&format!("bad 1.0.0 {found} -\n"));
        repo.job().stopped("bad 1.0.0");
    }
}

#[test]
fn packages_a_crate_that_begins_to_use_a_faulty_package_is_stopped() {
    let repo = Repo::new();
    repo.fault(OLD_IS_BAD);
    let uses = "[package.metadata.why]\nold = \"reads\"\n[dependencies]\nold = \"1\"\n";
    repo.write("math/Cargo.toml", &crate_with("clerse-math", uses));
    repo.job().stopped("RUSTSEC-2027-0002");
}

#[test]
fn packages_before_a_release_a_fault_that_nobody_has_named_stops() {
    let repo = Repo::new();
    let alone = ["commit-tree", "dock^{tree}", "-p", "dock", "-m", "run"];
    let run = repo.git("work", &alone);
    repo.fault(OLD_IS_BAD);
    let ended = repo.on_github(&run, "ci/ready-v1");
    ended.stopped("RUSTSEC-2027-0002");
    let repo = Repo::new();
    let run = repo.git("work", &alone);
    repo.fault(&OLD_IS_BAD.replace("error", "note"));
    repo.on_github(&run, "ci/ready-v1").passed();
}

#[test]
fn packages_what_else_cargo_deny_refuses_always_stops() {
    for code in ["rejected", "source-not-allowed", "a-new-one"] {
        let repo = Repo::new();
        repo.fault(&format!("old 1.0.0 {code} error -\n"));
        repo.write("notes", "");
        repo.job().stopped(code);
    }
}

#[test]
fn packages_without_an_answer_of_cargo_deny_nothing_passes() {
    let repo = Repo::new();
    fs::write(repo.at("stand-ins/broken"), "").unwrap();
    repo.write("notes", "");
    repo.job().stopped("failed to fetch advisory database");
}

#[test]
fn packages_a_version_has_to_be_fourteen_days_old() {
    for (days, passes) in [(1, false), (13, false), (14, true)] {
        let repo = takes(&[("old", "1.1.0")]);
        repo.published("old", "1.1.0", days);
        let ended = repo.job();
        if passes {
            ended.passed();
        } else {
            ended.stopped("old 1.1.0");
        }
    }
}

#[test]
fn packages_without_a_date_nothing_passes() {
    let repo = takes(&[("old", "1.1.0")]);
    fs::write(repo.at("stand-ins/offline"), "").unwrap();
    repo.job().stopped("no such host");
    let asked = fs::read_to_string(repo.at("stand-ins/asked")).unwrap();
    assert_eq!(asked.lines().count(), 1);
    for given in ["--retry 2", "--max-time 20", "--retry-max-time 60"] {
        assert!(asked.contains(given), "{asked}");
    }

    let repo = takes(&[("old", "1.1.0")]);
    repo.published("old", "1.0.0", 400);
    repo.job().stopped("old 1.1.0");
}

const YOUNG: &str = "[workspace]\nmembers = []\n[workspace.metadata.young]\n";

#[test]
fn packages_a_fix_of_a_fault_may_be_young_when_its_reason_is_written_down() {
    let given = |reason: &str| {
        let repo = takes(&[("old", "1.1.0")]);
        repo.published("old", "1.1.0", 1);
        repo.fault(OLD_IS_BAD);
        repo.write(
            "Cargo.toml",
            &format!("{YOUNG}\"old@1.1.0\" = \"{reason}\"\n"),
        );
        repo.job()
    };
    let ended = given("RUSTSEC-2027-0002: a message could stop the app");
    ended.passed();
    ended.told("RUSTSEC-2027-0002: a message could stop the app");
    given("RUSTSEC-2027-0002").stopped("old 1.1.0");
    given("RUSTSEC-2027-0009: not the one").stopped("old 1.1.0");
    given("it is urgent").stopped("old 1.1.0");
}

#[test]
fn packages_a_reason_for_haste_needs_a_fault_that_the_job_mends() {
    let repo = takes(&[("old", "1.0.0"), ("other", "1.1.0")]);
    repo.published("other", "1.1.0", 1);
    repo.fault(OLD_IS_BAD);
    let reason = "\"other@1.1.0\" = \"RUSTSEC-2027-0002: for old\"\n";
    repo.write("Cargo.toml", &format!("{YOUNG}{reason}"));
    repo.job().stopped("other 1.1.0");
}

#[test]
fn packages_only_come_from_crates_io() {
    for source in [
        "git+https://example.invalid/new?rev=1#1",
        "registry+https://example.invalid/index",
    ] {
        let repo = Repo::new();
        let text = lock(&[("old", "1.0.0"), ("new", "1.0.0")]);
        let (before, after) = text.rsplit_once(CRATES_IO).unwrap();
        repo.write("Cargo.lock", &format!("{before}{source}{after}"));
        repo.job().stopped(source);
    }
}

#[test]
fn packages_a_new_one_in_a_core_crate_needs_the_owners_yes() {
    for table in [
        "[dependencies]\nold = \"1\"",
        "[dev-dependencies.old]\nversion = \"1\"",
        "[target.'cfg(unix)'.build-dependencies]\nx = { package = \"old\", version = \"1\" }",
        "[dependencies]\nold.workspace = true",
    ] {
        let uses = format!("[package.metadata.why]\nold = \"it is good\"\n{table}\n");
        let repo = Repo::new();
        repo.write("daemon/Cargo.toml", &crate_with("clerse-daemon", &uses));
        repo.job().stopped("clerse-daemon old");

        let repo = Repo::new();
        repo.write("daemon/Cargo.toml", &crate_with("clerse-daemon", &uses));
        repo.yes(r#""clerse-daemon old": "2 January 2027: it reads the files""#);
        let ended = repo.job();
        ended.passed();
        ended.told("2 January 2027: it reads the files");
    }
}

#[test]
fn packages_a_renamed_one_is_known_by_its_own_name() {
    let repo = Repo::new();
    let root = "[workspace]\nmembers = []\n[workspace.dependencies]\nx = { package = \"old\", version = \"1\" }\n";
    repo.write("Cargo.toml", root);
    let uses = "[dependencies]\nx.workspace = true\n";
    repo.write("daemon/Cargo.toml", &crate_with("clerse-daemon", uses));
    repo.job().stopped("clerse-daemon old");
}

#[test]
fn packages_a_crate_that_no_list_names_counts_as_core() {
    let repo = Repo::new();
    let uses = "[package.metadata.why]\nold = \"why\"\n[dependencies]\nold = \"1\"\n";
    repo.write("new/Cargo.toml", &crate_with("clerse-new", uses));
    repo.job().stopped("clerse-new old");
}

const USES_OLD: &str = "[dependencies]\nold = \"1\"\n";
const TESTS_WITH_OLD: &str = "[dev-dependencies]\nold = \"1\"\n";

#[test]
fn packages_a_new_crate_may_use_what_a_core_crate_used_before() {
    for name in ["clerse-new", "clerse-genui"] {
        let repo = Repo::new();
        repo.on_dock(&[("daemon", "clerse-daemon", USES_OLD)]);
        repo.write("daemon/Cargo.toml", &crate_with("clerse-daemon", ""));
        repo.write("new/Cargo.toml", &crate_with(name, USES_OLD));
        let ended = repo.job();
        ended.passed();
        ended.told(&format!("{name} is a new crate"));
        ended.told("old");
    }
}

#[test]
fn packages_a_crate_that_was_there_needs_the_yes_also_for_what_another_used() {
    let repo = Repo::new();
    let ui = ("ui", "clerse-ui", "");
    repo.on_dock(&[("daemon", "clerse-daemon", USES_OLD), ui]);
    repo.write("ui/Cargo.toml", &crate_with("clerse-ui", USES_OLD));
    repo.job().stopped("clerse-ui old");
}

#[test]
fn packages_a_new_crate_needs_the_yes_for_what_only_crates_outside_the_core_used() {
    for (folder, name) in [
        ("math", "clerse-math"),
        ("crates/vendor/gpui", "gpui"),
        ("crates/vendor/copy", "clerse-daemon"),
    ] {
        let repo = Repo::new();
        repo.on_dock(&[(folder, name, USES_OLD)]);
        repo.write("new/Cargo.toml", &crate_with("clerse-new", USES_OLD));
        repo.job().stopped("clerse-new old");
    }
}

#[test]
fn packages_a_new_crate_needs_the_yes_to_ship_what_only_tests_used() {
    let given = |before: &str, after: &str| {
        let repo = Repo::new();
        repo.on_dock(&[("daemon", "clerse-daemon", before)]);
        repo.write("new/Cargo.toml", &crate_with("clerse-new", after));
        repo.job()
    };
    given(TESTS_WITH_OLD, USES_OLD).stopped("clerse-new old");
    given(TESTS_WITH_OLD, &[TESTS_WITH_OLD, USES_OLD].concat()).stopped("clerse-new old");
    given(TESTS_WITH_OLD, TESTS_WITH_OLD).passed();
    given(USES_OLD, TESTS_WITH_OLD).passed();
}

#[test]
fn packages_a_new_crate_is_stopped_by_a_fault_in_what_it_takes_over() {
    let repo = Repo::new();
    repo.on_dock(&[("daemon", "clerse-daemon", USES_OLD)]);
    repo.fault(OLD_IS_BAD);
    repo.write("new/Cargo.toml", &crate_with("clerse-new", USES_OLD));
    repo.job().stopped("RUSTSEC-2027-0002");
}

#[test]
fn packages_elsewhere_a_new_one_needs_a_line_that_says_why() {
    let given = |why: &str| {
        let repo = Repo::new();
        let uses = format!("[package.metadata.why]\n{why}\n[dependencies]\nold = \"1\"\n");
        repo.write("math/Cargo.toml", &crate_with("clerse-math", &uses));
        repo.job()
    };
    given("").stopped("clerse-math old");
    given("old = \" \"").stopped("clerse-math old");
    let ended = given("old = \"draws the letters\"");
    ended.passed();
    ended.told("draws the letters");
}

#[test]
fn packages_our_own_crates_are_no_packages_from_outside() {
    let repo = Repo::new();
    let uses = "[dependencies]\nclerse-math = { path = \"../math\" }\n";
    repo.write("daemon/Cargo.toml", &crate_with("clerse-daemon", uses));
    repo.job().passed();
}

#[test]
fn packages_a_run_on_top_of_another_job_checks_both() {
    let repo = takes(&[("old", "1.0.0"), ("bad", "1.0.0")]);
    repo.fault(BAD);
    repo.commit("first");
    let first = repo.merged("dock");
    repo.write("notes", "");
    repo.commit("second");
    let run = repo.merged(&first);
    repo.on_github(&run, "ci/second")
        .stopped("RUSTSEC-2027-0001");
}

#[test]
fn packages_what_came_to_dock_meanwhile_is_not_the_jobs() {
    let repo = Repo::new();
    repo.write("notes", "");
    repo.commit("job");
    let run = repo.merged("dock");
    repo.git("work", &["checkout", "-q", "dock"]);
    repo.write("Cargo.lock", &lock(&[("old", "1.0.0"), ("bad", "1.0.0")]));
    repo.commit("another job");
    repo.git("work", &["push", "-q", "origin", "dock"]);
    repo.on_github(&run, "ci/job").passed();
}

#[test]
fn packages_without_a_base_nothing_passes() {
    let repo = Repo::new();
    repo.write("notes", "");
    repo.commit("job");
    let run = repo.merged("dock");
    repo.git("origin", &["update-ref", "-d", "refs/heads/dock"]);
    repo.on_github(&run, "ci/job").stopped("dock");

    let repo = Repo::new();
    repo.git("work", &["checkout", "-q", "--orphan", "stranger"]);
    repo.commit("no parent");
    let run = repo.git("work", &["rev-parse", "HEAD"]);
    repo.on_github(&run, "ci/job").stopped("dock");
}

#[test]
fn packages_are_a_part_of_every_run_on_github() {
    let ci = in_the_repo(".github/workflows/ci.yml");
    let parts = ci.lines().find_map(|l| l.trim().strip_prefix("part: ["));
    let parts = parts.unwrap().trim_end_matches(']');
    assert!(parts.split(", ").any(|part| part == "packages"), "{parts}");
    assert!(ci.contains("PART: ${{ matrix.part }}"));
}

fn tools(part: Option<&str>, sum_is_right: bool) -> (bool, Vec<String>) {
    let folder = tempfile::tempdir().unwrap();
    let calls = folder.path().join("calls");
    fs::create_dir_all(folder.path().join(".cargo/bin")).unwrap();
    let stand_ins = folder.path().join("stand-ins");
    for name in ["sudo", "curl", "rustup", "tar", "zstd", "sha256sum", "bash"] {
        let code = i32::from(name == "sha256sum" && !sum_is_right);
        let text = format!("#!/bin/sh\necho {name} \"$@\" >>\"$CALLS\"\nexit {code}\n");
        program(&stand_ins.join(name), &text);
    }
    let mut command = Command::new("/bin/bash");
    command
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dev/scripts/ci/tools.sh"))
        .env("CALLS", &calls)
        .env("HOME", folder.path())
        .env("RUST", "1.101.0")
        .env("GITHUB_ENV", folder.path().join("env"))
        .env("PATH", with_stand_ins(&stand_ins))
        .env_remove("PART")
        .envs(part.map(|part| ("PART", part)));
    let done = command.output().unwrap();
    let calls = fs::read_to_string(calls).unwrap();
    (
        done.status.success(),
        calls.lines().map(str::to_owned).collect(),
    )
}

#[test]
fn packages_the_setup_of_this_part_is_rust_and_a_compared_cargo_deny() {
    let (ok, calls) = tools(Some("packages"), true);
    assert!(ok, "{calls:?}");
    let names: Vec<_> = calls.iter().filter_map(|c| c.split(' ').next()).collect();
    assert_eq!(names, ["rustup", "rustup", "curl", "sha256sum", "tar"]);
    assert!(
        calls[2].contains("/cargo-deny/releases/download/"),
        "{calls:?}"
    );
    let (ok, calls) = tools(Some("packages"), false);
    assert!(!ok);
    assert!(!calls.iter().any(|c| c.starts_with("tar")), "{calls:?}");
}

#[test]
fn packages_the_other_setups_do_not_load_cargo_deny() {
    for part in [None, Some("lint")] {
        let (_, calls) = tools(part, true);
        assert!(calls.iter().any(|c| c.contains("apt-get")), "{calls:?}");
        assert!(!calls.iter().any(|c| c.contains("cargo-deny")), "{calls:?}");
    }
}
