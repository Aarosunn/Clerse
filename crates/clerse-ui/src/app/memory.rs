//! Keeps pages the process is not using out of its resident set.
//!
//! The kernel maps program text and read-only data from the page cache in 64 KB runs around
//! every page fault, and the app, the Vulkan driver and libc are 40 MB of file pages between
//! them. A few seconds in, 16 MB of the app's own 17 MB of text is mapped although the frame
//! loop touches a fifth of it. Those pages are clean copies of a file: dropping their mappings
//! loses nothing, the next touch maps them again from the page cache. So a thread drops them
//! every second and the resident size follows what the process really uses.
//!
//! `CLERSE_CODE_TRIM=off` leaves the mappings alone (to compare memory with and without); a
//! number sets the seconds between two drops.

use std::time::Duration;

/// Time between two drops. A frame right after a drop pays a few hundred minor faults (about a
/// millisecond), once per period.
const EVERY: Duration = Duration::from_secs(1);

/// Fewer minor page faults than this since the last drop count as a quiet second.
const MIN_NEW_FAULTS: u64 = 40;

/// Starts the thread that drops the mappings. A no-op off Linux or with `CLERSE_CODE_TRIM=off`.
pub fn trim_file_pages() {
    let every = match std::env::var("CLERSE_CODE_TRIM") {
        _ if cfg!(not(target_os = "linux")) => return,
        Ok(v) if v == "off" => return,
        Ok(v) => v.parse().map_or(EVERY, Duration::from_secs_f32),
        Err(_) => EVERY,
    };
    let spawned = std::thread::Builder::new()
        .name("clerse-file-trim".into())
        .spawn(move || {
            let mut faults = 0;
            loop {
                std::thread::sleep(every);
                // Nothing was mapped again since the last drop: nothing to drop, and a quiet
                // app stays quiet instead of faulting its pages back in every second.
                let now = minor_faults().unwrap_or(u64::MAX);
                if now.saturating_sub(faults) < MIN_NEW_FAULTS {
                    continue;
                }
                if let Ok(smaps) = std::fs::read_to_string("/proc/self/smaps") {
                    drop_mappings(&clean_file_ranges(&smaps));
                }
                // Count from after the drop: its own faults are not new work.
                faults = minor_faults().unwrap_or(u64::MAX);
            }
        });
    if let Err(e) = spawned {
        eprintln!("clerse: no file trim thread: {e}");
    }
}

/// Minor page faults of this process so far (`minflt`, field 10 of `/proc/self/stat`).
fn minor_faults() -> Option<u64> {
    minflt(&std::fs::read_to_string("/proc/self/stat").ok()?)
}

/// `minflt` of a `/proc/<pid>/stat` line. The command name in parentheses may hold spaces, so
/// the fields are counted from the closing parenthesis.
fn minflt(stat: &str) -> Option<u64> {
    stat.rsplit_once(')')?
        .1
        .split_ascii_whitespace()
        .nth(7)?
        .parse()
        .ok()
}

/// The `(start, length)` of every mapping that is nothing but a private, read-only view of a
/// file: no page of it was ever written (no `Anonymous` pages, so no relocated data either), so
/// dropping the mapping cannot lose a byte. Memory without a file behind it, writable memory,
/// shared memory and device files are left alone. `smaps` is `/proc/self/smaps`.
fn clean_file_ranges(smaps: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut current = None;
    for line in smaps.lines() {
        if line.starts_with(|c: char| c.is_ascii_digit() || ('a'..='f').contains(&c)) {
            // A new mapping: the lines up to the next one belong to it.
            current = file_mapping(line);
        } else if let Some(n) = line.strip_prefix("Anonymous:")
            && let Some(range) = current.take()
            && n.trim() == "0 kB"
        {
            out.push(range);
        }
    }
    out
}

/// One mapping header of `/proc/self/smaps`: `start-end perms offset dev inode path`. The range
/// when it is a private, read-only file mapping.
fn file_mapping(line: &str) -> Option<(usize, usize)> {
    let mut f = line.split_ascii_whitespace();
    let (range, perms) = (f.next()?, f.next()?);
    let path = f.nth(3)?;
    let perms = perms.as_bytes();
    if perms.len() != 4 || perms[0] != b'r' || perms[1] != b'-' || perms[3] != b'p' {
        return None;
    }
    if !path.starts_with('/')
        || ["/dev/", "/memfd:", "/proc/", "/sys/"]
            .iter()
            .any(|p| path.starts_with(p))
    {
        return None;
    }
    let (start, end) = range.split_once('-')?;
    let start = usize::from_str_radix(start, 16).ok()?;
    let end = usize::from_str_radix(end, 16).ok()?;
    Some((start, end.checked_sub(start)?))
}

#[cfg(target_os = "linux")]
fn drop_mappings(ranges: &[(usize, usize)]) {
    for &(start, len) in ranges {
        // SAFETY: the range is a private, read-only file mapping of this process none of whose
        // pages was written (`clean_file_ranges`). `MADV_DONTNEED` on such a mapping only
        // unmaps its pages; the next access reads them from the file again, so no byte of any
        // live object changes.
        unsafe {
            libc::madvise(start as *mut libc::c_void, len, libc::MADV_DONTNEED);
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn drop_mappings(_: &[(usize, usize)]) {}

#[cfg(test)]
mod tests {
    use super::*;

    /// A trimmed `/proc/self/smaps`: the lines the filter does not read are left out.
    const SMAPS: &str = "\
55d0c0000000-55d0c0200000 r--p 00000000 00:2b 77 /opt/clerse/clerse
Size:               2048 kB
Anonymous:             0 kB
55d0c0200000-55d0c1200000 r-xp 00200000 00:2b 77 /opt/clerse/clerse
Size:              16384 kB
Anonymous:             0 kB
55d0c1200000-55d0c1280000 r--p 01200000 00:2b 77 /opt/clerse/clerse
Anonymous:           512 kB
55d0c1280000-55d0c1300000 rw-p 01280000 00:2b 77 /opt/clerse/clerse
Anonymous:            12 kB
7f0000000000-7f0000100000 r-xp 00000000 00:2b 91 /usr/lib/libc.so.6 (deleted)
Anonymous:             0 kB
7f0000100000-7f0000200000 r-xp 00000000 00:00 0 
Anonymous:             0 kB
7f0000200000-7f0000300000 r-xp 00000000 00:00 0                          [vdso]
Anonymous:             0 kB
7f0000300000-7f0000400000 r--s 00000000 00:2b 92 /dev/dri/renderD128
Anonymous:             0 kB
7f0000400000-7f0000500000 r--p 00000000 00:2b 93 /memfd:jit (deleted)
Anonymous:             0 kB
7f0000500000-7f0000600000 r--s 00000000 00:2b 94 /usr/share/shared.cache
Anonymous:             0 kB
";

    #[test]
    fn only_untouched_private_read_only_files_are_dropped() {
        assert_eq!(
            clean_file_ranges(SMAPS),
            vec![
                (0x55d0c0000000, 0x200000),
                (0x55d0c0200000, 0x1000000),
                (0x7f0000000000, 0x100000),
            ]
        );
    }

    #[test]
    fn minflt_is_read_after_a_command_name_with_spaces() {
        let stat = "123 (clerse (x) y) S 1 123 123 0 -1 4194560 8088 0 3 0 144 43 0 0";
        assert_eq!(minflt(stat), Some(8088));
        assert_eq!(minflt("garbage"), None);
    }

    #[test]
    fn a_line_that_is_not_a_mapping_is_ignored() {
        assert_eq!(file_mapping(""), None);
        assert_eq!(file_mapping("garbage r-xp"), None);
        assert_eq!(file_mapping("Size: 4 kB"), None);
    }
}
