//! What Linux has mounted, which the kernel lists in a file, and the
//! filesystems it can mount.

use std::collections::BTreeMap;
use std::ffi::CString;
use std::mem::MaybeUninit;

use crate::mountpoints::Space;
use crate::unix::wide;
use crate::unlisted_mounts::unlisted;
use crate::{Mountpoint, mounts};

/// Filesystems that are somewhere else. To say how full one is, the kernel
/// asks its server, and a server that's gone never answers, so these aren't
/// asked and the facts can't be held up by one.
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

/// What the kernel calls the root's device where nothing in `/dev` has the
/// name.
const ROOT: &str = "/dev/root";

/// What's mounted, by path, or why it couldn't be listed.
pub(crate) fn mountpoints() -> Option<Result<BTreeMap<String, Mountpoint>, String>> {
    let table = std::fs::read("/proc/self/mounts").map_err(|error| error.to_string());
    Some(table.map(|table| {
        // A name that isn't text still leaves the others readable.
        let table = String::from_utf8_lossy(&table);
        let root = root_device();
        let mounted = table
            .lines()
            .filter_map(|line| mounted(line, root.as_deref()));
        mounted.collect()
    }))
}

/// One line of the kernel's list, such as
/// `/dev/sda1 /boot ext4 rw,relatime 0 0`, as a mount to list. `root` is the
/// device the kernel was started from, if it was told one.
fn mounted(line: &str, root: Option<&str>) -> Option<(String, Mountpoint)> {
    let mut fields = line.split(' ');
    let device = unescaped(fields.next()?);
    let path = unescaped(fields.next()?);
    let filesystem = fields.next()?.to_string();
    let options = fields.next()?.split(',').map(unescaped).collect();
    if unlisted(&path, &filesystem) {
        return None;
    }
    let mountpoint = Mountpoint {
        device: match root {
            Some(root) if device == ROOT => root.to_string(),
            _ => device,
        },
        space: (!is_share(&filesystem)).then(|| space_of(&path)),
        filesystem,
        options,
    };
    Some((path, mountpoint))
}

/// The device the kernel was told to start from, such as `/dev/sda1`, which
/// is what `/dev/root` stands for. One it was told by a label or an ID isn't
/// looked up.
fn root_device() -> Option<String> {
    let started_with = std::fs::read_to_string("/proc/cmdline").ok()?;
    named_root(&started_with)
}

fn named_root(started_with: &str) -> Option<String> {
    let mut words = started_with.split_whitespace();
    let root = words.find_map(|word| word.strip_prefix("root="))?;
    (!root.is_empty() && !root.contains('=')).then(|| root.to_string())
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
        let escaped = after.get(..3).filter(|_| byte == b'\\').and_then(|digits| {
            let digits = std::str::from_utf8(digits).ok()?;
            u8::from_str_radix(digits, 8).ok()
        });
        match escaped {
            Some(escaped) => {
                name.push(escaped);
                rest = &after[3..];
            }
            None => {
                name.push(byte);
                rest = after;
            }
        }
    }
    String::from_utf8_lossy(&name).into_owned()
}

/// How much the filesystem mounted at a path holds and how full it is. One
/// that won't say is given as holding nothing, as facter has it.
fn space_of(path: &str) -> Space {
    let Some(described) = described(path) else {
        return mounts::space(0, 0, 0, 0);
    };
    let block = wide(described.f_frsize);
    let bytes = |blocks: u64| blocks.saturating_mul(block);
    let size = bytes(wide(described.f_blocks));
    let available = bytes(wide(described.f_bavail));
    let used = size.saturating_sub(bytes(wide(described.f_bfree)));
    // How full it is to whoever isn't root, who can't use what's kept back.
    mounts::space(size, available, used, used.saturating_add(available))
}

/// What the filesystem mounted at a path says of itself.
fn described(path: &str) -> Option<libc::statvfs> {
    let path = CString::new(path).ok()?;
    let mut described = MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: the path ends with a NUL, and there's room for all it fills in.
    let asked = unsafe { libc::statvfs(path.as_ptr(), described.as_mut_ptr()) };
    // SAFETY: it said it filled it in.
    (asked == 0).then(|| unsafe { described.assume_init() })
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
        let line = "/dev/sda1 / ext4 rw,relatime,discard 0 0";
        let (path, mountpoint) = mounted(line, None).unwrap();
        assert_eq!(path, "/");
        assert_eq!(mountpoint.device, "/dev/sda1");
        assert_eq!(mountpoint.filesystem, "ext4");
        assert_eq!(mountpoint.options, ["rw", "relatime", "discard"]);
        // Whatever this host has at its root holds something.
        let space = mountpoint.space.unwrap();
        assert!(space.size_bytes > 0);
        assert!(space.used_bytes <= space.size_bytes);
        assert!(space.available_bytes <= space.size_bytes);
        assert!(space.capacity.ends_with('%'), "{}", space.capacity);
        assert_eq!(mounted("/dev/sda1", None), None);
        assert_eq!(mounted("", None), None);
    }

    #[test]
    fn the_mounts_facter_leaves_out_are_left_out() {
        assert_eq!(mounted("proc /proc proc rw,nosuid 0 0", None), None);
        assert_eq!(mounted("sysfs /sys sysfs rw 0 0", None), None);
        assert_eq!(mounted("systemd-1 /net autofs rw,relatime 0 0", None), None);
        // What's kept in memory is listed.
        let (path, mountpoint) = mounted("tmpfs /nowhere/at/all tmpfs rw 0 0", None).unwrap();
        assert_eq!(path, "/nowhere/at/all");
        assert_eq!(mountpoint.filesystem, "tmpfs");
    }

    #[test]
    fn the_root_device_is_the_one_the_kernel_was_started_from() {
        let line = "/dev/root / ext4 rw 0 0";
        let device = |root| mounted(line, root).unwrap().1.device;
        assert_eq!(device(Some("/dev/vda1")), "/dev/vda1");
        assert_eq!(device(None), "/dev/root");
        // Only what's called the root's device stands for it.
        let (_, other) = mounted("/dev/sdb1 / ext4 rw 0 0", Some("/dev/vda1")).unwrap();
        assert_eq!(other.device, "/dev/sdb1");

        let started = "BOOT_IMAGE=/vmlinuz root=/dev/vda1 ro quiet";
        assert_eq!(named_root(started).as_deref(), Some("/dev/vda1"));
        assert_eq!(named_root("ro root=UUID=0a1b-2c3d quiet"), None);
        assert_eq!(named_root("ro root=PARTUUID=0a1b-02"), None);
        assert_eq!(named_root("ro quiet"), None);
        assert_eq!(named_root("ro root= quiet"), None);
    }

    #[test]
    fn a_share_is_not_asked_how_full_it_is() {
        // The root is there to be asked, and as a share it isn't.
        let line = "files.example.invalid:/ / nfs4 rw,hard 0 0";
        let (path, mountpoint) = mounted(line, None).unwrap();
        assert_eq!(path, "/");
        assert_eq!(mountpoint.device, "files.example.invalid:/");
        assert_eq!(mountpoint.space, None);

        assert!(is_share("cifs"));
        assert!(is_share("fuse.sshfs"));
        assert!(is_share("fuse"));
        assert!(!is_share("fuseblk"));
        assert!(!is_share("ext4"));
    }

    #[test]
    fn a_mount_that_will_not_say_is_given_as_holding_nothing() {
        let (_, mountpoint) = mounted("/dev/sdz9 /nowhere/at/all ext4 rw 0 0", None).unwrap();
        let space = mountpoint.space.unwrap();
        assert_eq!(space.size_bytes, 0);
        assert_eq!(space.size, "0 bytes");
        assert_eq!(space.capacity, "100%");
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
        // Digits that follow anything else are only digits.
        assert_eq!(unescaped("/mnt/a040"), "/mnt/a040");

        let line = r"//files/share /mnt/my\040share cifs rw,domain=MY\040DOMAIN 0 0";
        let (path, mountpoint) = mounted(line, None).unwrap();
        assert_eq!(path, "/mnt/my share");
        assert_eq!(mountpoint.options, ["rw", "domain=MY DOMAIN"]);
    }

    #[test]
    fn this_hosts_mounts_are_listed_without_proc() {
        let mountpoints = mountpoints().unwrap().unwrap();
        assert!(!mountpoints.is_empty());
        assert!(!mountpoints.contains_key("/proc"));
    }

    #[test]
    fn the_filesystems_kept_on_disks_are_picked_from_the_kernels_list() {
        let known = "nodev\tsysfs\nnodev\ttmpfs\n\text3\n\text4\n\tfuseblk\nnodev\tfuse\n\tbtrfs\n";
        assert_eq!(on_disks(known), "btrfs,ext3,ext4");
        assert_eq!(on_disks("nodev\tproc\n"), "");
    }
}
