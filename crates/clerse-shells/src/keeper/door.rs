use rustix::fs::{AtFlags, CWD, StatxFlags, statx};
use rustix::io::Errno;
use std::io;
use std::path::{Path, PathBuf};

const MOUNTS: &str = "/proc/self/mountinfo";
const LOCKS: &str = "/proc/locks";
const LOOKS: usize = 3;

pub(super) struct Door {
    database: PathBuf,
}

impl Door {
    pub(super) fn of(folder: &Path) -> Self {
        Self {
            database: folder.join("canvas.db"),
        }
    }

    pub(super) fn holder(&self) -> io::Result<Option<i32>> {
        let database = self.database.canonicalize();
        let mut lock = database
            .unwrap_or_else(|_| self.database.clone())
            .into_os_string();
        lock.push(".lock");
        match holder(Path::new(&lock)) {
            Err(e) if !is_out_of_descriptors(&e) => Ok(None),
            holder => holder,
        }
    }
}

fn is_out_of_descriptors(e: &io::Error) -> bool {
    matches!(Errno::from_io_error(e), Some(Errno::MFILE | Errno::NFILE))
}

fn holder(lock: &Path) -> io::Result<Option<i32>> {
    let Some(file) = name_in_the_list(lock)? else {
        return Ok(None);
    };
    for _ in 0..LOOKS {
        let locks = std::fs::read_to_string(LOCKS)?;
        let holder = locks.lines().find_map(|line| holder_in(line, &file));
        if holder.is_some() {
            return Ok(holder);
        }
    }
    Ok(None)
}

fn name_in_the_list(lock: &Path) -> io::Result<Option<String>> {
    let wanted = StatxFlags::INO | StatxFlags::MNT_ID;
    let file = statx(CWD, lock, AtFlags::empty(), wanted)?;
    if file.stx_mask & wanted.bits() != wanted.bits() {
        return Ok(None);
    }
    let mounts = std::fs::read(MOUNTS)?;
    let mounts = String::from_utf8_lossy(&mounts);
    let device = mounts
        .lines()
        .find_map(|line| device_in(line, file.stx_mnt_id));
    Ok(device.map(|(major, minor)| format!("{major:02x}:{minor:02x}:{}", file.stx_ino)))
}

fn device_in(line: &str, mount: u64) -> Option<(u32, u32)> {
    let mut words = line.split(' ');
    let is_it = words.next()?.parse() == Ok(mount);
    let (major, minor) = words.nth(1)?.split_once(':')?;
    is_it.then_some((major.parse().ok()?, minor.parse().ok()?))
}

fn holder_in(line: &str, file: &str) -> Option<i32> {
    let words: Vec<_> = line.split_whitespace().collect();
    match words[..] {
        [_, "FLOCK", _, "WRITE", pid, of, ..] if of == file => {
            pid.parse().ok().filter(|&pid| pid > 0)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_held_lock_of_this_very_file_names_its_holder() {
        const FILE: &str = "00:25:70340309";
        let holder = |line: &str| holder_in(line, FILE);
        let held = "12: FLOCK  ADVISORY  WRITE 4711 00:25:70340309 0 EOF";
        assert_eq!(holder(held), Some(4711));
        for other in [
            "12: -> FLOCK  ADVISORY  WRITE 4711 00:25:70340309 0 EOF",
            "12: FLOCK  ADVISORY  READ 4711 00:25:70340309 0 EOF",
            "12: POSIX  ADVISORY  WRITE 4711 00:25:70340309 0 EOF",
            "12: FLOCK  ADVISORY  WRITE 4711 00:26:70340309 0 EOF",
            "12: FLOCK  ADVISORY  WRITE 4711 00:25:7034030 0 EOF",
            "12: FLOCK  ADVISORY  WRITE -1 00:25:70340309 0 EOF",
            "12: FLOCK",
            "",
        ] {
            assert_eq!(holder(other), None, "{other}");
        }
    }

    #[test]
    fn a_mount_names_the_device_that_the_list_of_locks_names() {
        let line = "98 1 0:37 /@home /home rw,noatime shared:1 - btrfs /dev/sda1 rw,subvol=/@home";
        assert_eq!(device_in(line, 98), Some((0, 37)));
        assert_eq!(device_in(line, 1), None);
        assert_eq!(device_in("", 98), None);
    }
}
