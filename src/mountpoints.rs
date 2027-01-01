//! The filesystems a host has mounted.

use serde::Serialize;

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
    /// How much it holds and how full it is. Left out for a share on Linux,
    /// which would have to ask the server, and a server that's gone never
    /// answers.
    #[serde(flatten)]
    pub space: Option<Space>,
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
            space: Some(Space {
                size_bytes: 4096,
                available_bytes: 1024,
                used_bytes: 3072,
                capacity: "75.00%".to_string(),
                size: "4.00 KiB".to_string(),
                available: "1.00 KiB".to_string(),
                used: "3.00 KiB".to_string(),
            }),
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

        // A share that isn't asked, mounted with nothing to say of how.
        mountpoint.space = None;
        mountpoint.options.clear();
        let written = serde_json::to_value(&mountpoint).unwrap();
        let expected = serde_json::json!({ "device": "/dev/sda1", "filesystem": "ext4" });
        assert_eq!(written, expected);
    }
}
