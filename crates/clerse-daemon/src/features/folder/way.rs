//! Where a path in a folder leads, link by link. The CLI looks there itself, later and as another process:
//! what cannot be told for sure is never "nothing there" (ADR 0032).

use std::cell::Cell;
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::Metadata;
use std::io::{Error, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest, Sha256};

/// Calls to the file system in one look (ADR 0032).
const MAX_STEPS: u32 = 500_000;
/// As many as the kernel follows.
const MAX_LINKS: usize = 40;
/// No file system here has longer names.
const MAX_NAME: usize = 255;

/// When it is over, all that is asked for is "nothing": whoever looks must ask [`Steps::are_over`] and say so.
pub(super) struct Steps {
    left: Cell<u32>,
    stop: Arc<AtomicBool>,
}

impl Steps {
    pub fn new(stop: Arc<AtomicBool>) -> Self {
        let left = Cell::new(MAX_STEPS);
        Self { left, stop }
    }

    pub fn take(&self) -> bool {
        let is_left = !self.are_over();
        self.left.set(self.left.get().saturating_sub(1));
        is_left
    }

    pub fn are_over(&self) -> bool {
        self.left.get() == 0 || self.is_stopped()
    }

    pub fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    pub fn taken(&self) -> u32 {
        MAX_STEPS - self.left.get()
    }
}

#[derive(Debug)]
pub(super) enum Way {
    Nothing,
    /// Its real path, never a link.
    To(PathBuf, Metadata),
    Unsure(Unsure),
}

/// Something is there, but not what: another process may find a file where this one finds none.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Unsure {
    /// The link, or the folder that cannot be looked into.
    pub at: PathBuf,
    pub why: String,
    /// Another one when the link, or one that it leads to, is another.
    pub print: String,
}

impl Unsure {
    /// A pipe, a device or a socket.
    pub fn no_file(at: PathBuf) -> Self {
        let why = super::NO_FILE.to_owned();
        Self {
            at,
            print: format!("not read: {why}"),
            why,
        }
    }

    pub fn unread(at: &Path, e: &Error) -> Self {
        let why = format!("could not be read ({e})");
        Self {
            at: at.to_owned(),
            print: format!("not read: {why}"),
            why,
        }
    }
}

#[derive(Default)]
struct Chain {
    /// Where each stands, and what it says.
    links: Vec<(PathBuf, PathBuf)>,
}

impl Chain {
    /// `at`: the name in the folder that led here.
    fn unsure(&self, at: PathBuf, reason: &str) -> Way {
        let mut hash = Sha256::new();
        for part in self.links.iter().flat_map(|(link, to)| [link, to]) {
            hash.update(part.as_os_str().as_bytes());
            hash.update([0]);
        }
        hash.update(reason);
        let mut seen = HashSet::new();
        let each = self.links.iter().filter(|(link, _)| seen.insert(link));
        let targets: Vec<_> = each.map(|(_, to)| super::text(to)).collect();
        let why = match targets.is_empty() {
            true => format!("cannot be followed by Clerse ({reason})"),
            false => format!(
                "is a link Clerse cannot follow: {} ({reason})",
                targets.join(" \u{2192} ")
            ),
        };
        Way::Unsure(Unsure {
            at,
            why,
            print: format!("not followed: {}", super::hex(&hash.finalize())),
        })
    }
}

struct Step {
    name: OsString,
    /// From the text of a link, not from the path that was asked for.
    of_link: bool,
}

/// `base`: a real path. Opens nothing.
pub(super) fn way(steps: &Steps, base: &Path, path: &Path) -> Way {
    let names = |path: &Path, of_link| -> Vec<Step> {
        let names = path.components().rev().filter_map(|c| match c {
            Component::Normal(_) | Component::ParentDir => Some(Step {
                name: c.as_os_str().to_owned(),
                of_link,
            }),
            _ => None,
        });
        names.collect()
    };
    let root = || PathBuf::from("/");
    let mut here = if path.is_absolute() {
        root()
    } else {
        base.to_owned()
    };
    // As somebody in the folder would write it.
    let mut asked = here.clone();
    let mut left = names(path, false);
    let (mut chain, mut links) = (Chain::default(), 0);
    let mut last = None;
    while let Some(Step { name, of_link }) = left.pop() {
        if !steps.take() {
            return Way::Nothing;
        }
        if !of_link {
            chain = Chain::default();
        }
        if name == ".." {
            if !of_link && asked == here {
                asked.pop();
            } else if !of_link {
                asked.push("..");
            }
            here.pop();
            last = None;
            continue;
        }
        if !of_link {
            asked.push(&name);
        }
        if name.len() > MAX_NAME {
            return match chain.links.is_empty() {
                true => Way::Nothing,
                false => chain.unsure(asked, "it ends nowhere"),
            };
        }
        let at = here.join(&name);
        let meta = match std::fs::symlink_metadata(&at) {
            Ok(meta) => meta,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                return match chain.links.is_empty() {
                    true => Way::Nothing,
                    false => chain.unsure(asked, "it ends nowhere"),
                };
            }
            Err(e) if chain.links.is_empty() => {
                asked.pop();
                return Way::Unsure(Unsure::unread(&asked, &e));
            }
            Err(e) => return chain.unsure(asked, &e.to_string()),
        };
        // Who follows a link there comes to a place of his own (`/proc/self/cwd`, `/dev/fd/3`).
        let is_link = meta.is_symlink();
        let place = if is_link { &here } else { &at };
        if (is_link || links > 0) && answers_by_who_asks(place) {
            let at = match chain.links.is_empty() {
                true => base.join(path),
                false => asked,
            };
            return chain.unsure(at, "it leads elsewhere for each program");
        }
        if is_link {
            let to = match std::fs::read_link(&at) {
                Ok(to) => to,
                Err(e) => return Way::Unsure(Unsure::unread(&asked, &e)),
            };
            if to.is_absolute() {
                here = root();
            }
            left.extend(names(&to, true));
            chain.links.push((at, to));
            links += 1;
            if links > MAX_LINKS {
                return chain.unsure(asked, "it leads in a circle, or through too many links");
            }
            last = None;
            continue;
        }
        if let Some(next) = left.last()
            && !meta.is_dir()
        {
            return match next.of_link {
                true => chain.unsure(asked, "it ends nowhere"),
                false if meta.is_file() => Way::Nothing,
                false => Way::Unsure(Unsure::no_file(asked)),
            };
        }
        here = at;
        last = Some(meta);
    }
    let meta = match last.map_or_else(|| std::fs::symlink_metadata(&here), Ok) {
        Ok(meta) => meta,
        Err(e) => return Way::Unsure(Unsure::unread(&asked, &e)),
    };
    // The kernel has the last word: it may know links that say something else than where they lead.
    if links > 0 && !is_same(&base.join(path), &here) {
        return chain.unsure(asked, "it does not lead where it says");
    }
    Way::To(here, meta)
}

fn is_same(path: &Path, real: &Path) -> bool {
    let id = |m: Metadata| (m.dev(), m.ino());
    let look = || {
        let there = std::fs::metadata(path).ok().map(id)?;
        Some(there == std::fs::symlink_metadata(real).ok().map(id)?)
    };
    (0..3).any(|_| look() == Some(true))
}

/// Whether a path there means something else for each process. That is procfs, wherever it is mounted;
/// `/dev/fd` and `/dev/stdin` are links into it.
#[cfg(target_os = "linux")]
fn answers_by_who_asks(at: &Path) -> bool {
    let Ok(path) = std::ffi::CString::new(at.as_os_str().as_bytes()) else {
        return true;
    };
    // SAFETY: plain numbers, for which 0 is a value; the call fills them in.
    let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: a C string and a struct that live through the call.
    let known = unsafe { libc::statfs(path.as_ptr(), &mut fs) } == 0;
    !known || fs.f_type == libc::PROC_SUPER_MAGIC
}

#[cfg(not(target_os = "linux"))]
fn answers_by_who_asks(at: &Path) -> bool {
    at.starts_with("/dev") || at.starts_with("/proc")
}
