use super::session_files::open_regular;
use crate::drivers::claude::is_only_ours;
use crate::drivers::process;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs::DirEntry;
use std::io::{self, BufReader, ErrorKind};
use std::path::Path;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunningClaude {
    pid: u32,
    session_id: String,
    proc_start: String,
    pid_domain: String,
    #[serde(default)]
    entrypoint: Value,
}

pub fn others_with_session_open(
    login_folder: &Path,
    session_id: &str,
    our_pids: &[u32],
) -> io::Result<BTreeSet<u32>> {
    with_session_open(login_folder, session_id, |c| !our_pids.contains(&c.pid))
}

pub(crate) fn is_open_elsewhere(
    login_folder: &Path,
    session_id: &str,
    our_pids: &[u32],
) -> io::Result<bool> {
    let is_other = |c: &RunningClaude| {
        !our_pids.contains(&c.pid) && !c.entrypoint.as_str().is_some_and(is_only_ours)
    };
    Ok(!with_session_open(login_folder, session_id, is_other)?.is_empty())
}

fn with_session_open(
    login_folder: &Path,
    session_id: &str,
    counts: impl Fn(&RunningClaude) -> bool,
) -> io::Result<BTreeSet<u32>> {
    let files = match std::fs::read_dir(login_folder.join("sessions")) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(BTreeSet::new()),
        files => files?,
    };
    let (mut others, mut unknown) = (BTreeSet::new(), None);
    for file in files {
        let pid = file.and_then(|file| read(&file)).and_then(|claude| {
            let other = claude.filter(|c| c.session_id == session_id && counts(c));
            match other {
                Some(claude) => claude.running_pid(process::pid_namespace()),
                None => Ok(None),
            }
        });
        match pid {
            Ok(pid) => others.extend(pid),
            Err(e) => unknown = Some(e),
        }
    }
    match unknown {
        Some(e) if others.is_empty() => Err(e),
        _ => Ok(others),
    }
}

fn read(file: &DirEntry) -> io::Result<Option<RunningClaude>> {
    let name = file.file_name();
    let pid = name.to_str().and_then(|name| name.strip_suffix(".json"));
    let Some(pid) = pid.and_then(|pid| pid.parse().ok()) else {
        return Ok(None);
    };
    if !file.file_type()?.is_file() {
        return Ok(None);
    }
    match read_entry(&file.path()) {
        Err(_) if process::has_ended(pid) => Ok(None),
        read => read,
    }
}

fn read_entry(path: &Path) -> io::Result<Option<RunningClaude>> {
    let file = match open_regular(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        file => file?,
    };
    match serde_json::from_reader(BufReader::new(file)) {
        Ok(claude) => Ok(Some(claude)),
        Err(e) if e.is_data() => Ok(None),
        Err(_) => Err(io::Error::other("an open session's file is not whole")),
    }
}

impl RunningClaude {
    fn running_pid(&self, namespace: Option<String>) -> io::Result<Option<u32>> {
        let namespace = namespace
            .ok_or_else(|| io::Error::other("the system does not name our pid namespace"))?;
        let runs = self.pid_domain.ends_with(&namespace)
            && (self.proc_start.parse())
                .is_ok_and(|started| process::runs_since(self.pid, started));
        Ok(runs.then_some(self.pid))
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::RunningClaude;
    use crate::others_with_session_open;
    use rustix::fs::inotify::{self, CreateFlags, WatchFlags};
    use serde_json::{Value, json};
    use std::fs::File;
    use std::io::{ErrorKind, Read};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command};
    use tokio::signal::unix::{SignalKind, signal};

    const SESSION: &str = "11111111-1111-4111-8111-111111111111";
    const OTHER_SESSION: &str = "22222222-2222-4222-8222-222222222222";

    struct StandIn(Child);

    impl StandIn {
        fn start() -> Self {
            Self(Command::new("sleep").arg("600").spawn().unwrap())
        }

        fn pid(&self) -> u32 {
            self.0.id()
        }

        fn stat(&self) -> String {
            std::fs::read_to_string(format!("/proc/{}/stat", self.pid())).unwrap()
        }

        fn row(&self) -> Value {
            let stat = self.stat();
            let (_, after_name) = stat.rsplit_once(')').unwrap();
            let start = after_name.split_whitespace().nth(19).unwrap();
            let namespace = std::fs::read_link("/proc/self/ns/pid").unwrap();
            json!({
                "pid": self.pid(),
                "sessionId": SESSION,
                "cwd": "/tmp/project",
                "procStart": start,
                "version": "2.1.358",
                "kind": "interactive",
                "entrypoint": "cli",
                "pidDomain": format!("linux:0123456789abcdef:{}", namespace.display()),
                "status": "idle",
            })
        }

        async fn end_without_reaping(&mut self) {
            let mut ended = signal(SignalKind::child()).unwrap();
            self.0.kill().unwrap();
            while !self.stat().contains(") Z ") {
                ended.recv().await.unwrap();
            }
        }

        fn end(&mut self) {
            self.0.kill().unwrap();
            self.0.wait().unwrap();
        }
    }

    impl Drop for StandIn {
        fn drop(&mut self) {
            self.end();
        }
    }

    struct Login(tempfile::TempDir);

    impl Login {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            std::fs::create_dir(dir.path().join("sessions")).unwrap();
            Self(dir)
        }

        fn with(process: &StandIn, row: &Value) -> Self {
            let login = Self::new();
            login.write(&format!("{}.json", process.pid()), &row.to_string());
            login
        }

        fn write(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.path().join("sessions").join(name);
            std::fs::write(&path, text).unwrap();
            path
        }

        fn others(&self, ours: &[u32]) -> Vec<u32> {
            let others = others_with_session_open(self.0.path(), SESSION, ours).unwrap();
            others.into_iter().collect()
        }
    }

    struct Opens(File);

    impl Opens {
        fn watch(paths: &[&Path]) -> Self {
            let events = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).unwrap();
            for path in paths {
                inotify::add_watch(&events, *path, WatchFlags::OPEN).unwrap();
            }
            Self(File::from(events))
        }

        fn any(&mut self) -> bool {
            match self.0.read(&mut [0; 4096]) {
                Ok(_) => true,
                Err(e) if e.kind() == ErrorKind::WouldBlock => false,
                Err(e) => panic!("{e}"),
            }
        }
    }

    #[tokio::test]
    async fn a_session_is_open_until_its_process_ends() {
        let mut process = StandIn::start();
        let login = Login::with(&process, &process.row());
        assert_eq!(login.others(&[]), [process.pid()]);
        let other = others_with_session_open(login.0.path(), OTHER_SESSION, &[]).unwrap();
        assert!(other.is_empty());
        process.end_without_reaping().await;
        assert!(login.others(&[]).is_empty());
    }

    #[test]
    fn every_program_that_has_the_session_open_is_named() {
        let (one, two) = (StandIn::start(), StandIn::start());
        let login = Login::with(&one, &one.row());
        login.write(&format!("{}.json", two.pid()), &two.row().to_string());
        let mut both = [one.pid(), two.pid()];
        both.sort_unstable();
        assert_eq!(login.others(&[]), both);
    }

    #[test]
    fn a_file_left_behind_by_a_dead_process_does_not_count() {
        let mut process = StandIn::start();
        let login = Login::with(&process, &process.row());
        process.end();
        assert!(login.others(&[]).is_empty());
    }

    #[test]
    fn a_pid_used_again_does_not_count() {
        let process = StandIn::start();
        let mut row = process.row();
        let start: u64 = row["procStart"].as_str().unwrap().parse().unwrap();
        row["procStart"] = json!((start - 1).to_string());
        assert!(Login::with(&process, &row).others(&[]).is_empty());
    }

    #[test]
    fn a_pid_of_another_container_does_not_count() {
        let process = StandIn::start();
        let mut row = process.row();
        row["pidDomain"] = json!("linux:0123456789abcdef:pid:[1]");
        assert!(Login::with(&process, &row).others(&[]).is_empty());
    }

    #[test]
    fn our_own_processes_do_not_count() {
        let (ours, other) = (StandIn::start(), StandIn::start());
        let login = Login::with(&ours, &ours.row());
        assert!(login.others(&[ours.pid()]).is_empty());
        login.write(&format!("{}.json", other.pid()), &other.row().to_string());
        assert_eq!(login.others(&[ours.pid()]), [other.pid()]);
    }

    #[test]
    fn a_broken_file_hides_no_good_one() {
        let process = StandIn::start();
        let login = Login::with(&process, &process.row());
        login.write("1.json", "{\"pid\": 1, \"sessionId\"");
        login.write("2.json", "");
        std::fs::create_dir(login.0.path().join("sessions/3.json")).unwrap();
        assert_eq!(login.others(&[]), [process.pid()]);
    }

    #[tokio::test]
    async fn an_entry_that_cannot_be_read_counts_only_while_its_process_runs() {
        use std::os::unix::fs::PermissionsExt;

        for (text, mode) in [("", 0o600), ("{\"pid\": 7, \"sess", 0o600), ("{}", 0o200)] {
            let (mut ends, mut runs) = (StandIn::start(), StandIn::start());
            let login = Login::new();
            for process in [&ends, &runs] {
                let entry = login.write(&format!("{}.json", process.pid()), text);
                std::fs::set_permissions(entry, PermissionsExt::from_mode(mode)).unwrap();
            }
            let is_known = || others_with_session_open(login.0.path(), SESSION, &[]).is_ok();
            assert!(!is_known(), "{text:?}: both run");
            ends.end_without_reaping().await;
            assert!(!is_known(), "{text:?}: one runs");
            runs.end();
            assert!(login.others(&[]).is_empty(), "{text:?}: none runs");
        }
    }

    #[test]
    fn a_missing_field_means_not_open() {
        let process = StandIn::start();
        for field in ["pid", "sessionId", "procStart", "pidDomain"] {
            let mut row = process.row();
            row.as_object_mut().unwrap().remove(field).unwrap();
            let others = Login::with(&process, &row).others(&[]);
            assert!(others.is_empty(), "without {field}");
        }
    }

    #[test]
    fn the_program_an_entry_names_does_not_change_that_it_is_open() {
        let process = StandIn::start();
        let mut row = process.row();
        for program in [json!("clerse"), json!(7), json!(null)] {
            row["entrypoint"] = program;
            let others = Login::with(&process, &row).others(&[]);
            assert_eq!(others, [process.pid()], "{row}");
        }
        row.as_object_mut().unwrap().remove("entrypoint").unwrap();
        let others = Login::with(&process, &row).others(&[]);
        assert_eq!(others, [process.pid()], "without one");
    }

    #[test]
    fn without_a_name_for_our_pids_nobody_can_say_whether_it_is_open() {
        let process = StandIn::start();
        let claude: RunningClaude = serde_json::from_value(process.row()).unwrap();
        assert!(claude.running_pid(None).is_err());
        let ours = crate::drivers::process::pid_namespace();
        assert_eq!(claude.running_pid(ours).unwrap(), Some(process.pid()));
    }

    #[test]
    fn no_folder_means_not_open() {
        let login = tempfile::tempdir().unwrap();
        assert!(
            others_with_session_open(login.path(), SESSION, &[])
                .unwrap()
                .is_empty()
        );
        let missing = login.path().join("missing");
        assert!(
            others_with_session_open(&missing, SESSION, &[])
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn only_regular_files_named_by_a_number_are_opened() {
        let process = StandIn::start();
        let (login, row) = (Login::new(), process.row().to_string());
        let key = login.write(&format!("{}.0123abcd.key", process.pid()), &row);
        let named = login.write("settings.json", &row);
        let secret = login.0.path().join(".credentials.json");
        std::fs::write(&secret, &row).unwrap();
        let link = login.0.path().join("sessions/4.json");
        std::os::unix::fs::symlink(&secret, link).unwrap();

        let mut opens = Opens::watch(&[&key, &named, &secret]);
        assert!(login.others(&[]).is_empty());
        assert!(!opens.any());
        File::open(&key).unwrap();
        assert!(opens.any(), "the watch sees an open");
    }
}
