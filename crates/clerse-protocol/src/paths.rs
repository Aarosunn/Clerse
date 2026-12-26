use std::fs::File;
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const MAX_KEY: u64 = 1024;

pub fn socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os("CLERSE_SOCKET") {
        return p.into();
    }
    let dirs = project_dirs();
    dirs.runtime_dir()
        .unwrap_or_else(|| dirs.data_local_dir())
        .join("clerse.sock")
}

pub fn key_path(socket: &Path) -> PathBuf {
    let mut path = socket.as_os_str().to_owned();
    path.push(".key");
    path.into()
}

pub fn read_key(path: &Path) -> io::Result<String> {
    use rustix::fs::{Mode, OFlags, open};
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let no = |why| io::Error::new(io::ErrorKind::InvalidData, why);
    let file = match open(path, flags, Mode::empty()) {
        Err(rustix::io::Errno::LOOP) => return Err(no("it is a link, not a key file")),
        opened => File::from(opened?),
    };
    let there = file.metadata()?;
    if !there.is_file() {
        return Err(no("it is not a file"));
    }
    if there.uid() != rustix::process::geteuid().as_raw() {
        return Err(no("it belongs to another user"));
    }
    let mut key = String::new();
    file.take(MAX_KEY + 1).read_to_string(&mut key)?;
    if key.len() as u64 > MAX_KEY {
        return Err(no("it is too long for a key"));
    }
    Ok(key)
}

pub fn data_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("CLERSE_DATA_DIR") {
        return p.into();
    }
    project_dirs().data_dir().to_path_buf()
}

fn project_dirs() -> directories::ProjectDirs {
    directories::ProjectDirs::from("dev", "clerse", "clerse")
        .expect("no home directory; set CLERSE_DATA_DIR and CLERSE_SOCKET")
}
