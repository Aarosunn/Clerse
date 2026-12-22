//! The command line of `clerse`, read before anything else: `--help`, `--version` and a mistake end
//! the process without a window, a daemon or a file.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub const HELP: &str = "\
Usage: clerse [folder]

Opens the workspace of the folder, or of the one it is started in. A folder that has none
gets one. The folder is taken as it is: inside a repository it is not the repository's root.

Started in the home folder itself or in /, as from the app menu, it opens the menu's Home,
where you choose. To work in one of these two, name it: `clerse ~`.

Options:
      --home     open the menu's Home, whatever the folder
  -h, --help     print this and exit
  -V, --version  print the version and exit

For development:
      --fixture <name>              show a made-up scene, without a daemon
      --replay <tape> [--speed <f>] play a recorded session (needs a build with it)
";

#[derive(Debug, PartialEq)]
pub enum Asked {
    Help,
    Version,
    Run(Args),
}

#[derive(Debug, Default, PartialEq)]
pub struct Args {
    pub folder: Option<PathBuf>,
    pub home: bool,
    /// The name after `--fixture`; empty when there is none.
    pub fixture: Option<String>,
    pub replay: Option<String>,
    /// How fast `--replay` plays.
    pub speed: Option<f32>,
}

/// What the live app opens first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    /// The menu's Home.
    Home,
    /// The canvas of this folder (absolute).
    Folder(String),
}

/// Read `args`, the program's name left out. `Err` is the one line to say.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Asked, String> {
    let mut out = Args::default();
    let mut args = args.into_iter();
    let mut options = true;
    while let Some(arg) = args.next() {
        let word = arg.to_string_lossy().into_owned();
        if !options || !word.starts_with('-') {
            if out.folder.replace(arg.into()).is_some() {
                return Err(format!("one folder at a time: what is {word:?}?"));
            }
            continue;
        }
        let mut value = || args.next().map(|v| v.to_string_lossy().into_owned());
        match word.as_str() {
            "-h" | "--help" => return Ok(Asked::Help),
            "-V" | "--version" => return Ok(Asked::Version),
            "--" => options = false,
            "--home" => out.home = true,
            "--fixture" => out.fixture = Some(value().unwrap_or_default()),
            "--replay" => out.replay = Some(value().ok_or("--replay needs a tape")?),
            "--speed" => {
                let speed = value().and_then(|v| v.parse().ok());
                let speed = speed.filter(|f: &f32| *f > 0. && f.is_finite());
                out.speed = Some(speed.ok_or("--speed needs a number > 0")?);
            }
            _ => {
                return Err(format!(
                    "unknown option {word:?} (clerse --help lists them)"
                ));
            }
        }
    }
    if out.home && out.folder.is_some() {
        return Err("--home and a folder: only one of them".into());
    }
    Ok(Asked::Run(out))
}

impl Args {
    /// What to open, for an app started in `cwd` by a user whose home folder is `home`. A tape
    /// knows only the folders it was recorded with, so it starts on Home.
    pub fn start(
        &self,
        cwd: std::io::Result<PathBuf>,
        home: Option<&Path>,
    ) -> Result<Start, String> {
        if let Some(folder) = &self.folder {
            return folder_at(folder);
        }
        match cwd {
            Ok(cwd) if !self.home && self.replay.is_none() && !is_nowhere(&cwd, home) => {
                folder_at(&cwd)
            }
            // Also in a folder that was removed meanwhile.
            _ => Ok(Start::Home),
        }
    }
}

/// Where a desktop starts its apps: no folder anybody chose.
fn is_nowhere(cwd: &Path, home: Option<&Path>) -> bool {
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    cwd.parent().is_none() || home.is_some_and(|home| real(home) == real(cwd))
}

fn folder_at(folder: &Path) -> Result<Start, String> {
    let named = folder.display();
    let path = folder.canonicalize().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("there is no folder {named:?}"),
        _ => format!("can't open {named:?}: {e}"),
    })?;
    if !path.is_dir() {
        return Err(format!("{named:?} is not a folder"));
    }
    // The protocol is JSON: it has no words for such a path.
    let path = path.into_os_string().into_string();
    path.map(Start::Folder)
        .map_err(|_| format!("the name of {named:?} is not UTF-8"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(args: &[&str]) -> Result<Asked, String> {
        parse(args.iter().map(OsString::from))
    }

    fn run(args: &[&str]) -> Args {
        match asked(args) {
            Ok(Asked::Run(args)) => args,
            other => panic!("{args:?}: {other:?}"),
        }
    }

    #[test]
    fn help_and_version_win_over_what_follows() {
        for help in ["-h", "--help"] {
            assert_eq!(asked(&[help, "--nonsense"]), Ok(Asked::Help));
        }
        for version in ["-V", "--version"] {
            assert_eq!(asked(&["/w", version]), Ok(Asked::Version));
        }
        for option in [
            "--home",
            "--help",
            "--version",
            "--fixture",
            "--replay",
            "--speed",
        ] {
            assert!(HELP.contains(option), "{option}");
        }
    }

    #[test]
    fn a_mistake_is_one_line() {
        for wrong in [
            &["--halp"][..],
            &["-x"],
            &["-"],
            &["a", "b"],
            &["--home", "a"],
            &["--replay"],
            &["--speed", "0"],
            &["--speed", "fast"],
        ] {
            let said = asked(wrong).unwrap_err();
            assert!(
                !said.is_empty() && !said.contains('\n'),
                "{wrong:?}: {said}"
            );
        }
    }

    #[test]
    fn options_and_a_folder_are_told_apart() {
        assert_eq!(run(&[]), Args::default());
        assert_eq!(run(&["w"]).folder, Some("w".into()));
        assert_eq!(run(&["--", "--w"]).folder, Some("--w".into()));
        assert_eq!(
            run(&["--fixture", "splash"]).fixture.as_deref(),
            Some("splash")
        );
        assert_eq!(run(&["--fixture"]).fixture.as_deref(), Some(""));
        let tape = run(&["--replay", "t", "--speed", "2"]);
        assert_eq!((tape.replay.as_deref(), tape.speed), (Some("t"), Some(2.)));
    }

    /// A home folder with a repository in it, and a folder in that one.
    fn disk() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let home = tempfile::tempdir().unwrap();
        let repo = home.path().canonicalize().unwrap().join("repo");
        let sub = repo.join("sub");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(repo.join("file"), "").unwrap();
        (home, repo, sub)
    }

    fn folder(path: &Path) -> Result<Start, String> {
        Ok(Start::Folder(path.to_str().unwrap().into()))
    }

    #[test]
    fn it_opens_the_folder_it_is_started_in_as_it_is() {
        let (home, repo, sub) = disk();
        let started = |cwd: &Path| run(&[]).start(Ok(cwd.into()), Some(home.path()));
        assert_eq!(started(&repo), folder(&repo));
        assert_eq!(started(&sub), folder(&sub), "not the repository above it");
    }

    #[test]
    fn started_nowhere_it_opens_home() {
        let (home, repo, _) = disk();
        let started = |args: &[&str], cwd| run(args).start(cwd, Some(home.path()));
        assert_eq!(started(&[], Ok(home.path().into())), Ok(Start::Home));
        assert_eq!(started(&[], Ok("/".into())), Ok(Start::Home));
        let removed = std::io::ErrorKind::NotFound.into();
        assert_eq!(started(&[], Err(removed)), Ok(Start::Home));
        assert_eq!(started(&["--home"], Ok(repo.clone())), Ok(Start::Home));
        assert_eq!(
            started(&["--replay", "t"], Ok(repo.clone())),
            Ok(Start::Home)
        );
        // A home folder reached by another name is still the home folder.
        let link = repo.join("link");
        std::os::unix::fs::symlink(home.path(), &link).unwrap();
        assert_eq!(
            run(&[]).start(Ok(home.path().into()), Some(&link)),
            Ok(Start::Home)
        );
    }

    #[test]
    fn a_named_folder_is_opened_wherever_it_is_started() {
        let (home, repo, sub) = disk();
        let started = |named: &Path| {
            let args = run(&[named.to_str().unwrap()]);
            args.start(Ok("/".into()), Some(home.path()))
        };
        assert_eq!(started(&sub), folder(&sub));
        assert_eq!(started(&sub.join("..")), folder(&repo));
        // Relative: to where the process is (a test cannot move it).
        let here = std::env::current_dir().unwrap().canonicalize().unwrap();
        assert_eq!(started(Path::new(".")), folder(&here));
        let own = home.path().canonicalize().unwrap();
        assert_eq!(started(&own), folder(&own), "home, when it is named");
        for (wrong, says) in [("gone", "there is no folder"), ("file", "is not a folder")] {
            let said = started(&repo.join(wrong)).unwrap_err();
            assert!(said.contains(says) && !said.contains('\n'), "{said}");
        }
        assert!(
            started(Path::new("")).is_err(),
            "an empty name is no folder"
        );
    }
}
