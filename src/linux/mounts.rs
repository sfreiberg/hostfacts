//! What Linux has mounted, which the kernel lists in a file, and the
//! filesystems it can mount.

use std::collections::BTreeMap;

use crate::Mountpoint;
use crate::linux::space::{LIMIT, Spaces};
use crate::mount_rules::unlisted;
use crate::mountpoints::{Listing, Mounts};

/// What the kernel calls the root's device where nothing in `/dev` has the
/// name.
const ROOT: &str = "/dev/root";

/// What's mounted, and the filesystems the kernel can mount from a disk.
pub(crate) fn mounts() -> Mounts {
    Mounts {
        mountpoints: mountpoints(),
        filesystems: filesystems(),
    }
}

fn mountpoints() -> Listing {
    let table = std::fs::read("/proc/self/mounts").map_err(|error| error.to_string());
    Some(table.map(|table| {
        // A name that isn't text still leaves the others readable.
        let table = String::from_utf8_lossy(&table);
        listed(&table, root_device().as_deref(), Spaces::within(LIMIT))
    }))
}

/// The mounts to list, by path, from the kernel's list of them. `root` is the
/// device the kernel was started from, if it was told one, and `spaces` is
/// how each is asked how full it is.
fn listed(table: &str, root: Option<&str>, mut spaces: Spaces) -> BTreeMap<String, Mountpoint> {
    let mounted = table
        .lines()
        .filter_map(|line| mounted(line, root, &mut spaces));
    // Where one is mounted over another, the later is the one that's there.
    mounted.collect()
}

/// One line of the kernel's list, such as
/// `/dev/sda1 /boot ext4 rw,relatime 0 0`, as a mount to list, with how full
/// it is from `spaces`.
fn mounted(line: &str, root: Option<&str>, spaces: &mut Spaces) -> Option<(String, Mountpoint)> {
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
        space: spaces.at(&path),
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

/// The filesystems the kernel can mount from a disk, such as `ext4,xfs`.
fn filesystems() -> Option<String> {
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

    /// Asks how full each filesystem is and gives it as long as it needs to
    /// say, however busy this host is.
    fn patient() -> Spaces {
        Spaces::within(std::time::Duration::from_secs(60))
    }

    /// One line of the kernel's list as a mount, asking this host how full
    /// what's at its path is.
    fn read(line: &str, root: Option<&str>) -> Option<(String, Mountpoint)> {
        mounted(line, root, &mut patient())
    }

    #[test]
    fn a_line_of_the_kernels_list_is_a_mount() {
        let line = "/dev/sda1 / ext4 rw,relatime,discard 0 0";
        let (path, mountpoint) = read(line, None).unwrap();
        assert_eq!(path, "/");
        assert_eq!(mountpoint.device, "/dev/sda1");
        assert_eq!(mountpoint.filesystem, "ext4");
        assert_eq!(mountpoint.options, ["rw", "relatime", "discard"]);
        // Whatever this host has at its root holds something.
        assert!(mountpoint.space.size_bytes > 0);
        assert_eq!(read("/dev/sda1", None), None);
        assert_eq!(read("", None), None);
    }

    #[test]
    fn the_mounts_facter_leaves_out_are_left_out() {
        assert_eq!(read("proc /proc proc rw,nosuid 0 0", None), None);
        assert_eq!(read("sysfs /sys sysfs rw 0 0", None), None);
        assert_eq!(read("systemd-1 /net autofs rw,relatime 0 0", None), None);
        // What's kept in memory is listed.
        let (path, mountpoint) = read("tmpfs /nowhere/at/all tmpfs rw 0 0", None).unwrap();
        assert_eq!(path, "/nowhere/at/all");
        assert_eq!(mountpoint.filesystem, "tmpfs");
    }

    #[test]
    fn the_root_device_is_the_one_the_kernel_was_started_from() {
        let line = "/dev/root / ext4 rw 0 0";
        let device = |root| read(line, root).unwrap().1.device;
        assert_eq!(device(Some("/dev/vda1")), "/dev/vda1");
        assert_eq!(device(None), "/dev/root");
        // Only what's called the root's device stands for it.
        let (_, other) = read("/dev/sdb1 / ext4 rw 0 0", Some("/dev/vda1")).unwrap();
        assert_eq!(other.device, "/dev/sdb1");

        let started = "BOOT_IMAGE=/vmlinuz root=/dev/vda1 ro quiet";
        assert_eq!(named_root(started).as_deref(), Some("/dev/vda1"));
        assert_eq!(named_root("ro root=UUID=0a1b-2c3d quiet"), None);
        assert_eq!(named_root("ro root=PARTUUID=0a1b-02"), None);
        assert_eq!(named_root("ro quiet"), None);
        assert_eq!(named_root("ro root= quiet"), None);
    }

    #[test]
    fn a_mount_over_another_is_the_one_listed() {
        let table = "/dev/sda2 / ext4 rw 0 0\nproc /proc proc rw 0 0\n/dev/sdb1 / xfs ro 0 0\n";
        let listed = listed(table, None, patient());
        assert_eq!(listed.len(), 1);
        assert_eq!(listed["/"].device, "/dev/sdb1");
        assert_eq!(listed["/"].filesystem, "xfs");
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
        let (path, mountpoint) = read(line, None).unwrap();
        assert_eq!(path, "/mnt/my share");
        assert_eq!(mountpoint.options, ["rw", "domain=MY DOMAIN"]);
    }

    #[test]
    fn every_mount_this_host_has_is_listed_but_those_facter_leaves_out() {
        let mountpoints = mountpoints().unwrap().unwrap();
        assert!(!mountpoints.contains_key("/proc"));
        let table = std::fs::read("/proc/self/mounts").unwrap();
        for line in String::from_utf8_lossy(&table).lines() {
            let mut fields = line.split(' ').skip(1);
            let path = unescaped(fields.next().unwrap());
            let filesystem = fields.next().unwrap();
            let listed = mountpoints.contains_key(&path);
            assert_eq!(listed, !unlisted(&path, filesystem), "{line}");
        }
    }

    #[test]
    fn the_filesystems_kept_on_disks_are_picked_from_the_kernels_list() {
        let known = "nodev\tsysfs\nnodev\ttmpfs\n\text3\n\text4\n\tfuseblk\nnodev\tfuse\n\tbtrfs\n";
        assert_eq!(on_disks(known), "btrfs,ext3,ext4");
        assert_eq!(on_disks("nodev\tproc\n"), "");
    }
}
