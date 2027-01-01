//! Asks the kernel of a Mac or of FreeBSD what's mounted, which both answer
//! with `getfsstat`.

use std::mem::MaybeUninit;

use crate::mount_table::{Listed, text};
use crate::unix::wide;

/// Every mount the kernel lists, or why it wouldn't list them. It's asked for
/// what it already knows of each, so a share whose server is gone isn't waited
/// for.
pub(crate) fn listed() -> Result<Vec<Listed>, String> {
    let failed = || std::io::Error::last_os_error().to_string();
    // SAFETY: with nowhere to write them, it only says how many there are.
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    let count = usize::try_from(count).map_err(|_| failed())?;
    // Room for a few more, in case something is mounted meanwhile.
    let mut mounts = Vec::<MaybeUninit<libc::statfs>>::with_capacity(count + 8);
    let room = mounts.capacity() * size_of::<libc::statfs>();
    // SAFETY: it's told how much room there is, and writes no more than fits.
    let filled =
        unsafe { libc::getfsstat(mounts.as_mut_ptr().cast(), room as _, libc::MNT_NOWAIT) };
    let filled = usize::try_from(filled).map_err(|_| failed())?;
    // SAFETY: it said how many it filled in, which is no more than there's
    // room for.
    unsafe { mounts.set_len(filled.min(mounts.capacity())) };

    let described = mounts.into_iter().map(|mount| {
        // SAFETY: it's one of those the kernel filled in.
        let mount = unsafe { mount.assume_init() };
        Listed {
            path: text(&mount.f_mntonname),
            device: text(&mount.f_mntfromname),
            filesystem: text(&mount.f_fstypename),
            flags: wide(mount.f_flags),
            size_bytes: wide(mount.f_blocks).checked_mul(wide(mount.f_bsize)),
        }
    });
    Ok(described.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernel_lists_the_root_and_what_is_mounted_there() {
        let listed = listed().unwrap();
        let root = listed.iter().find(|mount| mount.path == "/").unwrap();
        assert!(!root.device.is_empty());
        assert!(!root.filesystem.is_empty());
        assert!(root.size_bytes.unwrap() > 0);
    }
}
