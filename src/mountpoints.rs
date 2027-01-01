//! The filesystems a host has mounted.

use std::collections::BTreeMap;

use serde::Serialize;

/// What a system says of its mounts.
pub(crate) struct Mounts {
    pub(crate) mountpoints: Listing,
    /// The filesystems it can mount or has mounted, with commas between.
    pub(crate) filesystems: Option<String>,
}

/// What's mounted, by path, or why it couldn't be listed. A system whose
/// mounts aren't read has none to give.
pub(crate) type Listing = Option<Result<BTreeMap<String, Mountpoint>, String>>;

/// A filesystem that's mounted, which the facts list under the path it's
/// mounted at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Mountpoint {
    /// What's mounted there: a device such as `/dev/sda1`, or a share such as
    /// `files:/home`.
    pub device: String,
    /// The kind of filesystem it is, such as `ext4`, `apfs` or `nfs4`.
    pub filesystem: String,
    /// How it's mounted, such as `rw` and `noatime` on Linux or `local` and
    /// `readonly` on a Mac. A Mac leaves it out of a mount with none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// How much it holds and how full it is. One that won't say, or on Linux
    /// doesn't within a second, is given as holding nothing.
    #[serde(flatten)]
    pub space: Space,
}

/// How much a filesystem holds and how full it is, in bytes and as facter
/// words each for people, such as `1.82 TiB`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Space {
    pub size_bytes: u64,
    /// What's free to whoever isn't root.
    pub available_bytes: u64,
    pub used_bytes: u64,
    /// How full it is, such as `45.23%`.
    pub capacity: String,
    pub size: String,
    pub available: String,
    pub used: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mount_is_written_as_facter_names_it() {
        let mut mountpoint = Mountpoint {
            device: "/dev/sda1".to_string(),
            filesystem: "ext4".to_string(),
            options: vec!["rw".to_string()],
            space: Space {
                size_bytes: 4096,
                available_bytes: 1024,
                used_bytes: 3072,
                capacity: "75.00%".to_string(),
                size: "4.00 KiB".to_string(),
                available: "1.00 KiB".to_string(),
                used: "3.00 KiB".to_string(),
            },
        };
        let written = serde_json::to_value(&mountpoint).unwrap();
        let expected = serde_json::json!({
            "device": "/dev/sda1",
            "filesystem": "ext4",
            "options": ["rw"],
            "size_bytes": 4096,
            "available_bytes": 1024,
            "used_bytes": 3072,
            "capacity": "75.00%",
            "size": "4.00 KiB",
            "available": "1.00 KiB",
            "used": "3.00 KiB",
        });
        assert_eq!(written, expected);

        // One that's mounted with nothing to say of how.
        mountpoint.options.clear();
        let written = serde_json::to_value(&mountpoint).unwrap();
        assert!(written.get("options").is_none());
        assert_eq!(written["device"], "/dev/sda1");
    }
}
