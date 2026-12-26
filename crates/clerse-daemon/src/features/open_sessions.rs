#[cfg(all(test, target_os = "linux"))]
mod tests {
    use crate::others_with_session_open;
    use serde_json::{Value, json};
    use std::fs::{File, FileTimes};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command};
    use std::time::SystemTime;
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
            let others = others_with_session_open(self.0.path(), SESSION, ours);
            others.into_iter().collect()
        }
    }

    fn forget_reads(path: &Path) {
        let never = FileTimes::new().set_accessed(SystemTime::UNIX_EPOCH);
        File::open(path).unwrap().set_times(never).unwrap();
    }

    fn was_read(path: &Path) -> bool {
        path.metadata().unwrap().accessed().unwrap() != SystemTime::UNIX_EPOCH
    }

    #[tokio::test]
    async fn a_session_is_open_until_its_process_ends() {
        let mut process = StandIn::start();
        let login = Login::with(&process, &process.row());
        assert_eq!(login.others(&[]), [process.pid()]);
        let other = others_with_session_open(login.0.path(), OTHER_SESSION, &[]);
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
    fn no_folder_means_not_open() {
        let login = tempfile::tempdir().unwrap();
        assert!(others_with_session_open(login.path(), SESSION, &[]).is_empty());
        let missing = login.path().join("missing");
        assert!(others_with_session_open(&missing, SESSION, &[]).is_empty());
    }

    #[test]
    fn only_regular_files_named_by_a_number_are_read() {
        let process = StandIn::start();
        let (login, row) = (Login::new(), process.row().to_string());
        let key = login.write(&format!("{}.0123abcd.key", process.pid()), &row);
        let named = login.write("settings.json", &row);
        let secret = login.0.path().join(".credentials.json");
        std::fs::write(&secret, &row).unwrap();
        let link = login.0.path().join("sessions/4.json");
        std::os::unix::fs::symlink(&secret, link).unwrap();

        let others = [&key, &named, &secret];
        others.iter().for_each(|path| forget_reads(path));
        assert!(login.others(&[]).is_empty());
        assert!(!others.iter().any(|path| was_read(path)));
        std::fs::read(&key).unwrap();
        assert!(
            was_read(&key),
            "the disk of this test keeps no access times"
        );
    }
}
