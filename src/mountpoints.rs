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
    /// How it's mounted, in the system's own words, such as `rw` and `noatime`
    /// on Linux or `local` and `read-only` on a Mac.
    pub options: Vec<String>,
    /// How much it holds. Left out for a share, whose size is its server's to
    /// say, and where the system wouldn't say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mount_is_written_as_facter_names_it() {
        let mountpoint = |device: &str, size_bytes| Mountpoint {
            device: device.to_string(),
            filesystem: "ext4".to_string(),
            options: vec!["rw".to_string()],
            size_bytes,
        };
        let written = serde_json::to_value(mountpoint("/dev/sda1", Some(4096))).unwrap();
        let expected = serde_json::json!({
            "device": "/dev/sda1",
            "filesystem": "ext4",
            "options": ["rw"],
            "size_bytes": 4096,
        });
        assert_eq!(written, expected);
        let written = serde_json::to_value(mountpoint("files:/home", None)).unwrap();
        assert!(written.get("size_bytes").is_none());
    }
}
