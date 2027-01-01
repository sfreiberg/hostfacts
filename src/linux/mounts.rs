//! What Linux has mounted, which the kernel lists in a file, and the
//! filesystems it can mount.

use std::collections::BTreeMap;
use std::ffi::CString;
use std::mem::MaybeUninit;

use crate::unix::wide;
use crate::{Mountpoint, mounts};

/// Filesystems that are the kernel's own or are kept in memory, and so aren't
/// part of what the host is. Most hold nothing and wouldn't be listed anyway.
/// `autofs` is among them so that it isn't asked its size, which would mount
/// whatever it's waiting to.
const KERNELS_OWN: [&str; 8] = [
    "autofs",
    "devtmpfs",
    "efivarfs",
    "hugetlbfs",
    "proc",
    "ramfs",
    "sysfs",
    "tmpfs",
];

/// Filesystems that are somewhere else, whose size is the server's to say. A
/// server that's gone would never answer, and the facts would wait for it.
const SHARES: [&str; 12] = [
    "9p",
    "afs",
    "ceph",
    "cifs",
    "davfs",
    "fuse",
    "glusterfs",
    "lustre",
    "ncpfs",
    "nfs",
    "nfs4",
    "smb3",
];

/// What's mounted, by path, or why it couldn't be listed.
pub(crate) fn mountpoints() -> Option<Result<BTreeMap<String, Mountpoint>, String>> {
    let table = std::fs::read_to_string("/proc/self/mounts").map_err(|error| error.to_string());
    Some(table.map(|table| mounts::listed(table.lines().filter_map(mounted))))
}

/// One line of the kernel's list, such as
/// `/dev/sda1 /boot ext4 rw,relatime 0 0`, as a mount to list.
fn mounted(line: &str) -> Option<(String, Mountpoint)> {
    let mut fields = line.split(' ');
    let device = unescaped(fields.next()?);
    let path = unescaped(fields.next()?);
    let filesystem = fields.next()?.to_string();
    let options = fields.next()?.split(',').map(String::from).collect();
    if KERNELS_OWN.contains(&filesystem.as_str()) {
        return None;
    }
    let size_bytes = if is_share(&filesystem) {
        None
    } else {
        size_of(&path)
    };
    let mountpoint = Mountpoint {
        device,
        filesystem,
        options,
        size_bytes,
    };
    Some((path, mountpoint))
}

/// Whether a filesystem is somewhere else. One run by a program, such as
/// `fuse.sshfs`, is taken to be, as the program can stop answering too. A disk
/// read through one, which is `fuseblk`, isn't.
fn is_share(filesystem: &str) -> bool {
    let kind = filesystem.split('.').next().unwrap_or(filesystem);
    SHARES.contains(&kind)
}

/// A name as it is, from how the kernel writes it in its list: a space, a tab,
/// a new line and a backslash are each written as a backslash and three digits.
fn unescaped(written: &str) -> String {
    let mut name = Vec::with_capacity(written.len());
    let mut rest = written.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        let escaped = after.get(..3).and_then(|digits| {
            let digits = std::str::from_utf8(digits).ok()?;
            u8::from_str_radix(digits, 8).ok()
        });
        match escaped {
            Some(escaped) if byte == b'\\' => {
                name.push(escaped);
                rest = &after[3..];
            }
            _ => {
                name.push(byte);
                rest = after;
            }
        }
    }
    String::from_utf8_lossy(&name).into_owned()
}

/// How much the filesystem mounted at a path holds, if it says.
fn size_of(path: &str) -> Option<u64> {
    let path = CString::new(path).ok()?;
    let mut described = MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: the path ends with a NUL, and there's room for all it fills in.
    if unsafe { libc::statvfs(path.as_ptr(), described.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: it said it filled it in.
    let described = unsafe { described.assume_init() };
    wide(described.f_blocks).checked_mul(wide(described.f_frsize))
}

/// The filesystems the kernel can mount from a disk, such as `ext4,xfs`.
pub(crate) fn filesystems() -> Option<String> {
    let known = std::fs::read_to_string("/proc/filesystems").ok()?;
    crate::said(Some(on_disks(&known)))
}

/// The filesystems in the kernel's list that are kept on a disk, in order and
/// with commas between, as facter has them. Each of the others is marked
/// `nodev`. `fuseblk` is left out, as it's a way to read one and not one.
fn on_disks(known: &str) -> String {
    let mut on_disks: Vec<&str> = known
        .lines()
        .filter(|line| !line.starts_with("nodev"))
        .map(str::trim)
        .filter(|name| !name.is_empty() && *name != "fuseblk")
        .collect();
    on_disks.sort_unstable();
    on_disks.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_the_kernels_list_is_a_mount() {
        let (path, mountpoint) = mounted("/dev/root / ext4 rw,relatime,discard 0 0").unwrap();
        assert_eq!(path, "/");
        assert_eq!(mountpoint.device, "/dev/root");
        assert_eq!(mountpoint.filesystem, "ext4");
        assert_eq!(mountpoint.options, ["rw", "relatime", "discard"]);
        // Whatever this host has at its root holds something.
        assert!(mountpoint.size_bytes.unwrap() > 0);
        assert_eq!(mounted("/dev/sda1"), None);
        assert_eq!(mounted(""), None);
    }

    #[test]
    fn the_kernels_own_filesystems_are_not_mounts_to_list() {
        assert_eq!(mounted("proc /proc proc rw,nosuid 0 0"), None);
        assert_eq!(mounted("tmpfs /run tmpfs rw,nosuid,size=800000k 0 0"), None);
        assert_eq!(mounted("systemd-1 /net autofs rw,relatime 0 0"), None);
    }

    #[test]
    fn a_share_is_listed_without_being_asked_its_size() {
        // The server isn't there, and it isn't waited for.
        let line = "files.example.invalid:/home /nowhere/at/all nfs4 rw,hard 0 0";
        let (path, mountpoint) = mounted(line).unwrap();
        assert_eq!(path, "/nowhere/at/all");
        assert_eq!(mountpoint.device, "files.example.invalid:/home");
        assert_eq!(mountpoint.size_bytes, None);

        assert!(is_share("cifs"));
        assert!(is_share("fuse.sshfs"));
        assert!(is_share("fuse"));
        assert!(!is_share("fuseblk"));
        assert!(!is_share("ext4"));
    }

    #[test]
    fn a_mount_that_cannot_be_asked_its_size_is_listed_without_one() {
        let (_, mountpoint) = mounted("/dev/sdz9 /nowhere/at/all ext4 rw 0 0").unwrap();
        assert_eq!(mountpoint.size_bytes, None);
    }

    #[test]
    fn a_name_is_read_back_from_how_the_kernel_writes_it() {
        assert_eq!(unescaped("/mnt/plain"), "/mnt/plain");
        assert_eq!(unescaped(r"/mnt/my\040disk"), "/mnt/my disk");
        assert_eq!(unescaped(r"/mnt/a\011b\012c\134d"), "/mnt/a\tb\nc\\d");
        // A backslash that isn't followed by three digits is itself.
        assert_eq!(unescaped(r"/mnt/a\b"), r"/mnt/a\b");
        assert_eq!(unescaped(r"/mnt/a\04"), r"/mnt/a\04");
        assert_eq!(unescaped("/mnt/données"), "/mnt/données");
    }

    #[test]
    fn this_hosts_root_is_mounted() {
        let mountpoints = mountpoints().unwrap().unwrap();
        for path in mountpoints.keys() {
            assert!(path.starts_with('/'), "{path}");
        }
    }

    #[test]
    fn the_filesystems_kept_on_disks_are_picked_from_the_kernels_list() {
        let known = "nodev\tsysfs\nnodev\ttmpfs\n\text3\n\text4\n\tfuseblk\nnodev\tfuse\n\tbtrfs\n";
        assert_eq!(on_disks(known), "btrfs,ext3,ext4");
        assert_eq!(on_disks("nodev\tproc\n"), "");
    }
}
