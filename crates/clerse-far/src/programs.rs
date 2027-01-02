use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

pub(crate) struct Programs {
    pub(crate) daemon: PathBuf,
    pub(crate) fake_claude: PathBuf,
}

fn top() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub(crate) fn fixture(name: &str) -> PathBuf {
    let file = top().join(format!("dev/fixtures/claude/{name}.ndjson"));
    assert!(file.is_file(), "{} is missing", file.display());
    file
}

pub fn daemon() -> &'static Path {
    &built().daemon
}

pub(crate) fn built() -> &'static Programs {
    static BUILT: OnceLock<Programs> = OnceLock::new();
    BUILT.get_or_init(|| {
        let test = std::env::current_exe().unwrap();
        let mut above = test.ancestors();
        let target = above.find(|dir| dir.join("CACHEDIR.TAG").is_file());
        let target = target.expect("cargo's target folder").join("clerse-far");
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let done = Command::new(cargo)
            .args(["build", "--locked", "--package", "clerse-daemon"])
            .args(["--bin", "clerse-daemon", "--bin", "clerse-fake-claude"])
            .args(["--config", "profile.dev.debug=0", "--target-dir"])
            .arg(&target)
            .current_dir(top())
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&done.stderr);
        assert!(done.status.success(), "the daemon does not build: {errors}");
        Programs {
            daemon: target.join("debug/clerse-daemon"),
            fake_claude: target.join("debug/clerse-fake-claude"),
        }
    })
}
