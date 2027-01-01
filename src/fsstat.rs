//! Asks the kernel of a Mac or of FreeBSD what's mounted, which both answer
//! with `getfsstat`.

use crate::Space;
use crate::bsd_mounts::{self, Listed, text};
use crate::unix::unsigned;

/// Works out how full a mount is from three sizes in bytes: all of it, what's
/// free, and what's free to whoever isn't root. facter does it one way for a
/// Mac, which makes nothing of the second, and another for FreeBSD.
pub(crate) type HowFull = fn(u64, u64, u64) -> Space;

/// Every mount the kernel lists, or why it wouldn't list them. It's asked for
/// what it already knows of each, so a share whose server is gone isn't waited
/// for. `how_full` works out how full each is.
pub(crate) fn listed(how_full: HowFull) -> Result<Vec<Listed>, String> {
    // SAFETY: it writes whole mounts where it's told to, and no more of them
    // than there's room for.
    let mounts = unsafe {
        bsd_mounts::asked(|mounts: *mut libc::statfs, room| {
            libc::getfsstat(mounts, room as _, libc::MNT_NOWAIT)
        })
    }?;

    let described = mounts.into_iter().map(|mount| {
        let bytes = |blocks: u64| blocks.saturating_mul(unsigned(mount.f_bsize));
        Listed {
            path: text(&mount.f_mntonname),
            device: text(&mount.f_mntfromname),
            filesystem: text(&mount.f_fstypename),
            flags: unsigned(mount.f_flags),
            space: how_full(
                bytes(unsigned(mount.f_blocks)),
                bytes(unsigned(mount.f_bfree)),
                bytes(unsigned(mount.f_bavail)),
            ),
        }
    });
    Ok(described.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sizes_alone(size: u64, _free: u64, available: u64) -> Space {
        let usage = crate::mount_space::Usage {
            size_bytes: size,
            available_bytes: available,
            used_bytes: 0,
            out_of: size,
        };
        usage.space()
    }

    #[test]
    fn the_kernel_lists_the_root_and_what_is_mounted_there() {
        let listed = listed(sizes_alone).unwrap();
        let root = listed.iter().find(|mount| mount.path == "/").unwrap();
        assert!(!root.device.is_empty());
        assert!(!root.filesystem.is_empty());
        assert!(root.space.size_bytes > 0);
        assert!(root.space.available_bytes <= root.space.size_bytes);
    }
}
