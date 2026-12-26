use std::fs::{File, Metadata, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

const MAX_KEY: u64 = 1024;
const KEY_LEN: usize = 64;
const MARK: &str = "clerse-key-";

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
    if !is_ours(&there) {
        return Err(no("it belongs to another user"));
    }
    let mut key = String::new();
    file.take(MAX_KEY + 1).read_to_string(&mut key)?;
    if key.len() as u64 > MAX_KEY {
        return Err(no("it is too long for a key"));
    }
    Ok(key)
}

pub fn new_key() -> io::Result<String> {
    let mut bytes = [0u8; KEY_LEN / 2];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn make_key(path: &Path) -> io::Result<String> {
    if let Ok(there) = std::fs::symlink_metadata(path) {
        if !is_old_key(path, &there) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "it is in the way (it is not a key of Clerse): move it away, then try again",
            ));
        }
        std::fs::remove_file(path)?;
    }
    let key = format!("{MARK}{}", new_key()?);
    let mut new = OpenOptions::new();
    let mut file = new.write(true).create_new(true).mode(0o600).open(path)?;
    let whatever_the_umask_says = Permissions::from_mode(0o600);
    file.set_permissions(whatever_the_umask_says)?;
    file.write_all(key.as_bytes())?;
    Ok(key)
}

fn is_old_key(path: &Path, there: &Metadata) -> bool {
    let mode = there.permissions().mode() & 0o777;
    let cut_off = there.is_file() && is_ours(there) && there.len() == 0 && mode & !0o600 == 0;
    let whole = |text: String| {
        let key = text.strip_prefix(MARK);
        key.is_some_and(|key| key.len() == KEY_LEN && key.bytes().all(|b| b.is_ascii_hexdigit()))
    };
    cut_off || mode == 0o600 && read_key(path).is_ok_and(whole)
}

fn is_ours(there: &Metadata) -> bool {
    there.uid() == rustix::process::geteuid().as_raw()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_replaces_the_key_of_the_last_one_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("my.sock.key");
        let set = |mode| std::fs::set_permissions(&path, Permissions::from_mode(mode)).unwrap();
        let mode = || std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        let first = make_key(&path).unwrap();
        assert_eq!((first.len(), mode()), (MARK.len() + KEY_LEN, 0o600));
        let second = make_key(&path).unwrap();
        assert_ne!(first, second);
        assert_eq!(read_key(&path).unwrap(), second);
        for cut_off in [0o600, 0o200] {
            std::fs::write(&path, "").unwrap();
            set(cut_off);
            make_key(&path).expect("a start that was cut off left it empty");
        }

        let refused = || {
            let why = make_key(&path).unwrap_err();
            assert!(why.to_string().contains("in the way"), "{why}");
        };
        let checksum = "0123456789abcdef".repeat(4);
        for theirs in ["precious", "clerse-key-", &checksum] {
            std::fs::write(&path, theirs).unwrap();
            refused();
            assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs);
        }
        for shown_to_others in ["", second.as_str()] {
            std::fs::write(&path, shown_to_others).unwrap();
            set(0o644);
            refused();
        }
        let other = dir.path().join("other");
        std::fs::rename(&path, &other).unwrap();
        std::fs::set_permissions(&other, Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&other, &path).unwrap();
        refused();
        assert!(std::fs::symlink_metadata(&path).unwrap().is_symlink());
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        refused();
    }

    #[test]
    fn a_key_can_be_read_whatever_the_umask_takes_away() {
        use rustix::{fs::Mode, process::umask};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("k");
        let before = umask(Mode::RUSR);
        let key = make_key(&path);
        umask(before);
        assert_eq!(read_key(&path).unwrap(), key.unwrap());
    }
}
