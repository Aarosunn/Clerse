use std::fs::{File, Metadata, Permissions};
use std::io;
use std::os::unix::fs::{MetadataExt, fchown};
use std::path::Path;

use rustix::buffer::spare_capacity;
use rustix::fs::{XattrFlags, fremovexattr, fsetxattr, getxattr};
use rustix::io::Errno;

const ACL: &str = "system.posix_acl_access";
const LARGEST_ATTRIBUTE: usize = 64 * 1024;

#[derive(Debug, PartialEq)]
pub(super) struct Rights {
    owner: u32,
    group: u32,
    mode: Permissions,
    acl: Option<Vec<u8>>,
}

impl Rights {
    pub(super) fn of(file: &Path, meta: &Metadata) -> io::Result<Rights> {
        let mut acl = Vec::with_capacity(LARGEST_ATTRIBUTE);
        let has_acl = unless_absent(getxattr(file, ACL, spare_capacity(&mut acl)))?.is_some();
        Ok(Rights {
            owner: meta.uid(),
            group: meta.gid(),
            mode: meta.permissions(),
            acl: has_acl.then_some(acl),
        })
    }

    pub(super) fn give(&self, to: &File) -> io::Result<()> {
        let own = to.metadata()?;
        if (own.uid(), own.gid()) != (self.owner, self.group) {
            fchown(to, Some(self.owner), Some(self.group))?;
        }
        match &self.acl {
            Some(acl) => fsetxattr(to, ACL, acl, XattrFlags::empty())?,
            None => {
                unless_absent(fremovexattr(to, ACL))?;
            }
        }
        to.set_permissions(self.mode.clone())
    }
}

fn unless_absent<T>(answer: Result<T, Errno>) -> io::Result<Option<T>> {
    match answer {
        Ok(found) => Ok(Some(found)),
        Err(Errno::NODATA | Errno::NOTSUP) => Ok(None),
        #[cfg(target_vendor = "apple")]
        Err(Errno::NOATTR) => Ok(None),
        Err(e) => Err(e.into()),
    }
}
