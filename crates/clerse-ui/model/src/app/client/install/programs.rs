use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, ErrorKind, Read};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

const DAEMON: &str = "clerse-daemon";
const SHELLS: &str = "clerse-shells";
const BUILD_LEN: usize = 16;

pub(in crate::app::client) type Glibc = (u32, u32);

#[derive(Debug)]
pub(in crate::app::client) struct Programs {
    pub(super) all: Vec<Program>,
    pub(super) build: Hex,
    seal: Hex,
    pub(super) glibc: Glibc,
}

#[derive(Debug)]
pub(super) struct Program {
    pub(super) name: &'static str,
    pub(super) here: PathBuf,
    pub(super) bytes: u64,
    pub(super) sum: Hex,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Hex(String);

impl Hex {
    fn of(bytes: &[u8]) -> Hex {
        let mut hex = String::new();
        for byte in bytes {
            let _ = write!(hex, "{byte:02x}");
        }
        Hex(hex)
    }

    fn cut(mut self, digits: usize) -> Hex {
        self.0.truncate(digits);
        self
    }

    pub(super) fn random() -> io::Result<Hex> {
        let mut bytes = [0; 8];
        File::open("/dev/urandom")?.read_exact(&mut bytes)?;
        Ok(Hex::of(&bytes))
    }

    pub(super) fn as_str(&self) -> &str {
        &self.0
    }
}

impl Programs {
    pub(in crate::app::client) fn in_folder(folder: &Path) -> Result<Programs, String> {
        let daemon = folder.join(DAEMON);
        let no = |e: io::Error| format!("{} can't be copied: {e}", daemon.display());
        let mut all = vec![Program::read(DAEMON, &daemon).map_err(no)?];
        let glibc = needed_glibc(&File::open(&daemon).map_err(no)?).map_err(no)?;
        let shells = folder.join(SHELLS);
        if shells.exists() {
            let no = |e: io::Error| format!("{} can't be copied: {e}", shells.display());
            all.push(Program::read(SHELLS, &shells).map_err(no)?);
        }
        let sums = all.iter().map(|p| format!("{}  {}\n", p.sum.0, p.name));
        let seal = Hex::of(&Sha256::digest(sums.collect::<String>()));
        Ok(Programs {
            all,
            build: seal.clone().cut(BUILD_LEN),
            seal,
            glibc,
        })
    }

    pub(super) fn seal(&self) -> &Hex {
        &self.seal
    }

    pub(in crate::app::client) fn names(&self) -> Vec<&'static str> {
        self.all.iter().map(|p| p.name).collect()
    }

    pub(in crate::app::client) fn bytes(&self) -> u64 {
        self.all.iter().map(|p| p.bytes).sum()
    }
}

impl Program {
    fn read(name: &'static str, here: &Path) -> io::Result<Program> {
        let mut file = File::open(here)?;
        let mut sum = Sha256::new();
        let bytes = io::copy(&mut file, &mut sum)?;
        Ok(Program {
            name,
            here: here.to_owned(),
            bytes,
            sum: Hex::of(&sum.finalize()),
        })
    }
}

struct Elf<'a>(&'a File);

impl Elf<'_> {
    fn number<const N: usize>(&self, at: u64) -> io::Result<u64> {
        let (mut read, mut number) = ([0; N], [0; 8]);
        self.0.read_exact_at(&mut read, at)?;
        number[..N].copy_from_slice(&read);
        Ok(u64::from_le_bytes(number))
    }

    fn text(&self, at: u64) -> io::Result<String> {
        let mut bytes = [0; 64];
        let n = self.0.read_at(&mut bytes, at)?;
        let text = bytes[..n].split(|b| *b == 0).next().unwrap_or_default();
        Ok(String::from_utf8_lossy(text).into_owned())
    }
}

pub(super) fn needed_glibc(program: &File) -> io::Result<Glibc> {
    const NEEDS: u64 = 0x6fff_fffe;
    const WEAK: u64 = 2;
    const MOST: u64 = 4096;
    let elf = Elf(program);
    let no = |why| io::Error::new(ErrorKind::InvalidData, why);
    if elf.number::<4>(0)? != u64::from(u32::from_le_bytes(*b"\x7fELF")) || elf.number::<1>(4)? != 2
    {
        return Err(no("it is no 64-bit Linux program"));
    }
    let (sections, size, count) = (
        elf.number::<8>(40)?,
        elf.number::<2>(58)?,
        elf.number::<2>(60)?,
    );
    let mut newest = None;
    for section in (0..count).map(|nth| sections + nth * size) {
        if elf.number::<4>(section + 4)? != NEEDS {
            continue;
        }
        let names = sections + elf.number::<4>(section + 40)? * size;
        let names = elf.number::<8>(names + 24)?;
        let mut library = elf.number::<8>(section + 24)?;
        for _ in 0..MOST {
            let mut version = library + elf.number::<4>(library + 8)?;
            for _ in 0..elf.number::<2>(library + 2)? {
                let is_weak = elf.number::<2>(version + 4)? & WEAK != 0;
                let name = elf.text(names + elf.number::<4>(version + 8)?)?;
                if !is_weak && let Some(name) = name.strip_prefix("GLIBC_") {
                    let needs = match name {
                        "ABI_DT_RELR" => Some((2, 36)),
                        _ => number(name),
                    };
                    let needs = needs.ok_or_else(|| no("it needs an unknown glibc"))?;
                    newest = newest.max(Some(needs));
                }
                version += elf.number::<4>(version + 12)?;
            }
            match elf.number::<4>(library + 12)? {
                0 => break,
                next => library += next,
            }
        }
    }
    newest.ok_or_else(|| no("it does not say which glibc it needs"))
}

pub(super) fn number(version: &str) -> Option<Glibc> {
    let mut parts = version.split('.');
    let (major, minor) = (parts.next()?, parts.next()?);
    Some((major.parse().ok()?, minor.parse().ok()?))
}
