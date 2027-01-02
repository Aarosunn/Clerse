use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, ExitStatus, Stdio};

use sha2::{Digest, Sha256};

const RELEASES: &str = "https://release.files.ghostty.org/libghostty-vt";
const VERSION: &str = "1.1.0";
const SOURCE: Archive = Archive {
    suffix: "",
    sha256: "e6bc7f1299b57c74c61fbf8d8a05cc102974d0a848731dae568bb7a362eee570",
};
const PACKAGES: Archive = Archive {
    suffix: "-deps",
    sha256: "a4165a3ad16193a0740eb77d1b1379d43cfd90f42d42a89bf74ce21794eb5ac8",
};
const ZIG: &str = "0.17";
const ZIG_OPTIONS: [&str; 2] = ["-Doptimize=ReleaseFast", "-Dcpu=baseline"];
const LIBRARY: &str = "libghostty-vt.a";
const READY: &str = "CLERSE_VT_LIBRARY";
const READY_SHA256: &str = "b5ca2ad0f45c1784721f4345ca8bccc3e6de25461bbbb75a80e1ce1b5e960570";
const READY_TARGET: &str = "x86_64-unknown-linux-gnu";

struct Archive {
    suffix: &'static str,
    sha256: &'static str,
}

impl Archive {
    fn folder(&self) -> String {
        format!("libghostty-vt-{VERSION}{}", self.suffix)
    }
}

fn main() -> ExitCode {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed={READY}");
    match provide_library() {
        Ok(folder) => {
            println!("cargo::rustc-link-search=native={}", folder.display());
            println!("cargo::rustc-link-lib=static=ghostty-vt");
            ExitCode::SUCCESS
        }
        Err(why) => {
            println!("cargo::error={why}");
            ExitCode::FAILURE
        }
    }
}

fn provide_library() -> Result<PathBuf, String> {
    let out = PathBuf::from(variable("OUT_DIR")?);
    let ready = std::env::var_os(READY);
    let ready = ready
        .map(|file| ready_library(Path::new(&file)))
        .transpose()?;
    let work = target_folder(&out)?.join(work_folder());
    let headers = work.join(SOURCE.folder()).join("include");
    println!("cargo::rustc-env=GHOSTTY_HEADERS={}", headers.display());
    at(&work, fs::create_dir_all(&work))?;
    let lock_file = work.join("lock");
    let lock = at(&lock_file, File::create(&lock_file))?;
    at(&lock_file, lock.lock())?;

    let library = out.join(LIBRARY);
    if let Some(bytes) = ready {
        unpack_archives(&[SOURCE], &work)?;
        at(&library, fs::write(&library, bytes))?;
    } else {
        let built = work.join(LIBRARY);
        if !built.exists() {
            build_library(&work, &built)?;
        }
        at(&built, fs::copy(&built, &library))?;
    }
    Ok(out)
}

fn ready_library(file: &Path) -> Result<Vec<u8>, String> {
    println!("cargo::rerun-if-changed={}", file.display());
    let target = variable("TARGET")?;
    let checked = || {
        if target != READY_TARGET {
            return Err(format!(
                "the ready library is for {READY_TARGET} only, not for {target}"
            ));
        }
        let bytes = fs::read(file).map_err(|why| format!("{file:?} cannot be read ({why})"))?;
        let sum = sha256(&bytes);
        if sum != READY_SHA256 {
            return Err(format!("{file:?} has the sha256 {sum}, not the pinned one"));
        }
        Ok(bytes)
    };
    checked()
        .map_err(|why| format!("{READY}: {why}; without this variable, Zig builds the library."))
}

fn target_folder(out: &Path) -> Result<&Path, String> {
    let mut from_build = out.ancestors().skip_while(|f| !f.ends_with("build"));
    let [_build, _profile, target] = [from_build.next(), from_build.next(), from_build.next()];
    target.ok_or_else(|| format!("{} is not in a target folder of cargo", out.display()))
}

fn work_folder() -> String {
    let mut pinned = vec![SOURCE.sha256, PACKAGES.sha256];
    pinned.extend(ZIG_OPTIONS);
    let recipe = sha256(pinned.join(" ").as_bytes());
    format!("ghostty-vt-{VERSION}-{}", &recipe[..12])
}

fn build_library(work: &Path, library: &Path) -> Result<(), String> {
    check_zig()?;
    unpack_archives(&[SOURCE, PACKAGES], work)?;
    let installed = work.join("installed");
    run(Command::new("zig")
        .arg("build")
        .arg(format!("-j{}", variable("NUM_JOBS")?))
        .arg("--system")
        .arg(work.join(PACKAGES.folder()))
        .args(ZIG_OPTIONS)
        .arg("--prefix")
        .arg(&installed)
        .current_dir(work.join(SOURCE.folder()))
        .env("ZIG_GLOBAL_CACHE_DIR", work.join("zig-global-cache"))
        .env("ZIG_LOCAL_CACHE_DIR", work.join("zig-local-cache")))?;
    let built = installed.join("lib").join(LIBRARY);
    at(&built, fs::rename(&built, library))
}

fn check_zig() -> Result<(), String> {
    let found = match Command::new("zig").arg("version").output() {
        Ok(output) => {
            let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            let patch = version.strip_prefix(ZIG).and_then(|v| v.strip_prefix('.'));
            if patch.is_some_and(|p| p.parse::<u32>().is_ok()) {
                return Ok(());
            }
            format!("the one in PATH says {version:?}")
        }
        Err(why) => format!("none starts from PATH: {why}"),
    };
    Err(format!(
        "Clerse's terminal needs Zig {ZIG}.x, from https://ziglang.org/download/ ({found})."
    ))
}

fn unpack_archives(archives: &[Archive], work: &Path) -> Result<(), String> {
    let checked = archives
        .iter()
        .map(|archive| Ok((archive.folder(), checked_archive(archive, work)?)))
        .collect::<Result<Vec<_>, String>>()?;
    for (folder, bytes) in &checked {
        unpack(bytes, work).map_err(|why| format!("{folder} was not unpacked: {why}"))?;
    }
    Ok(())
}

fn checked_archive(archive: &Archive, work: &Path) -> Result<Vec<u8>, String> {
    let name = format!("{}.tar.gz", archive.folder());
    let file = work.join(&name);
    if file.exists() {
        let bytes = at(&file, fs::read(&file))?;
        if sha256(&bytes) == archive.sha256 {
            return Ok(bytes);
        }
    }
    let url = format!("{RELEASES}/{VERSION}/{name}");
    let unchecked = work.join(format!("{name}.unchecked"));
    run(Command::new("curl")
        .args(["--fail", "--location", "--silent", "--show-error"])
        .args(["--connect-timeout", "30", "--max-time", "900", "--output"])
        .arg(&unchecked)
        .arg(&url))?;
    let bytes = at(&unchecked, fs::read(&unchecked))?;
    let sum = sha256(&bytes);
    if sum != archive.sha256 {
        let expected = archive.sha256;
        return Err(format!(
            "{url} has the sha256 {sum}, expected was {expected}; nothing was unpacked."
        ));
    }
    at(&file, fs::rename(&unchecked, &file))?;
    Ok(bytes)
}

fn unpack(archive: &[u8], into: &Path) -> Result<(), String> {
    let mut command = Command::new("tar");
    command.arg("-xzf").arg("-").arg("-C").arg(into);
    command.stdin(Stdio::piped());
    let mut tar = command.spawn().map_err(|why| format!("tar: {why}"))?;
    let fed = tar.stdin.take().map(|mut input| input.write_all(archive));
    let status = tar.wait().map_err(|why| format!("tar: {why}"))?;
    match fed {
        Some(Err(why)) => Err(format!("tar took no more: {why} ({status})")),
        _ => ended_well(&command, status),
    }
}

fn run(command: &mut Command) -> Result<(), String> {
    let program = command.get_program().display().to_string();
    let status = command.status();
    ended_well(command, status.map_err(|why| format!("{program}: {why}"))?)
}

fn ended_well(command: &Command, status: ExitStatus) -> Result<(), String> {
    let failed = || format!("{command:?} failed: {status}");
    status.success().then_some(()).ok_or_else(failed)
}

fn sha256(bytes: &[u8]) -> String {
    let sum = Sha256::digest(bytes);
    sum.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn variable(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|why| format!("cargo did not set {name}: {why}"))
}

fn at<T>(path: &Path, result: io::Result<T>) -> Result<T, String> {
    result.map_err(|why| format!("{}: {why}", path.display()))
}
