//! Which of the filesystems a system has mounted are listed, which Linux, a Mac
//! and the BSDs decide alike.

use std::collections::BTreeMap;

use crate::Mountpoint;

/// The mounts to list, by path, from all that a system has. One that holds
/// nothing is the system's own, such as `proc`, and isn't listed. Where one is
/// mounted over another, the later is the one that's there.
pub(crate) fn listed(
    mounted: impl IntoIterator<Item = (String, Mountpoint)>,
) -> BTreeMap<String, Mountpoint> {
    let holding = mounted
        .into_iter()
        .filter(|(_, mountpoint)| mountpoint.size_bytes != Some(0));
    holding.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mounted(path: &str, device: &str, size_bytes: Option<u64>) -> (String, Mountpoint) {
        let mountpoint = Mountpoint {
            device: device.to_string(),
            filesystem: "ext4".to_string(),
            options: vec!["rw".to_string()],
            size_bytes,
        };
        (path.to_string(), mountpoint)
    }

    #[test]
    fn a_mount_that_holds_nothing_is_not_listed() {
        let listed = listed([
            mounted("/", "/dev/sda1", Some(4096)),
            mounted("/proc", "proc", Some(0)),
            // A share isn't asked its size, and is listed without one.
            mounted("/home", "files:/home", None),
        ]);
        let paths: Vec<&str> = listed.keys().map(String::as_str).collect();
        assert_eq!(paths, ["/", "/home"]);
        assert_eq!(listed["/home"].size_bytes, None);
    }

    #[test]
    fn a_mount_over_another_is_the_one_listed() {
        let listed = listed([
            mounted("/data", "/dev/sda2", Some(1)),
            mounted("/data", "/dev/sdb1", Some(2)),
        ]);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed["/data"].device, "/dev/sdb1");
    }
}
