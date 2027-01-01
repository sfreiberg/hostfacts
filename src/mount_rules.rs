//! How facter reads mounts on Linux and the BSDs, which is one way for all of
//! them and another for a Mac.

use crate::Space;
use crate::mount_space::Usage;

/// Whether a mount is one facter doesn't list on Linux or the BSDs: what's
/// under `/proc` and `/sys`, unless it's a `tmpfs`, and what's waiting to be
/// mounted when it's asked for.
pub(crate) fn unlisted(path: &str, filesystem: &str) -> bool {
    let under = |folder: &str| {
        let inside = path.strip_prefix(folder);
        inside.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    filesystem == "autofs" || (filesystem != "tmpfs" && (under("/proc") || under("/sys")))
}

/// How full a filesystem is, from three sizes in bytes: all of it, what's
/// free, and what's free to whoever isn't root. What's used is all that isn't
/// free, out of that and what whoever isn't root could use.
pub(crate) fn how_full(size: u64, free: u64, available: u64) -> Space {
    let used = size.saturating_sub(free);
    let usage = Usage {
        size_bytes: size,
        available_bytes: available,
        used_bytes: used,
        out_of: used.saturating_add(available),
    };
    usage.space()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_under_proc_and_sys_is_not_listed_unless_it_is_a_tmpfs() {
        assert!(unlisted("/proc", "proc"));
        assert!(unlisted("/proc/sys/fs/binfmt_misc", "binfmt_misc"));
        assert!(unlisted("/sys", "sysfs"));
        assert!(unlisted("/sys/kernel/debug", "debugfs"));
        assert!(!unlisted("/sys/fs/cgroup", "tmpfs"));
        assert!(unlisted("/net", "autofs"));
        assert!(!unlisted("/", "ext4"));
        assert!(!unlisted("/dev", "devtmpfs"));
        assert!(!unlisted("/run", "tmpfs"));
        // Only what's under them, not what starts as they're spelled.
        assert!(!unlisted("/sysroot", "ext4"));
        assert!(!unlisted("/process", "ext4"));
    }

    #[test]
    fn what_is_used_is_all_that_is_not_free() {
        let space = how_full(1000, 400, 300);
        assert_eq!((space.size_bytes, space.available_bytes), (1000, 300));
        assert_eq!(space.used_bytes, 600);
        // Out of what's used and what others could use, which is 900.
        assert_eq!(space.capacity, "66.67%");
        assert_eq!(how_full(0, 0, 0).capacity, "100%");
    }
}
