//! Which mounts facter leaves out on Linux and the BSDs. It lists every one a
//! Mac has.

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
}
