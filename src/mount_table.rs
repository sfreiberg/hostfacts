//! What a Mac and the BSDs have mounted, which their kernels list alike, each
//! mount with what's set on it as bits of a number.

use std::collections::BTreeMap;
use std::ffi::{CStr, c_char};

use crate::{Mountpoint, mounts};

/// A mount as the kernel lists it.
pub(crate) struct Listed {
    pub(crate) path: String,
    pub(crate) device: String,
    pub(crate) filesystem: String,
    /// What's set on it, each thing a bit.
    pub(crate) flags: u64,
    pub(crate) size_bytes: Option<u64>,
}

/// How one of these systems words its mounts.
pub(crate) struct Wording {
    /// Filesystems that are the kernel's own or are kept in memory, and so
    /// aren't part of what the host is.
    pub(crate) kernels_own: &'static [&'static str],
    /// The bit that's set on a filesystem that's on this host. One without it
    /// is a share, whose size is its server's to say.
    pub(crate) local: u64,
    /// What each bit is called, in the order `mount` says them.
    pub(crate) options: &'static [(u64, &'static str)],
}

/// The mounts to list, by path, from those the kernel lists.
pub(crate) fn mountpoints(listed: Vec<Listed>, wording: &Wording) -> BTreeMap<String, Mountpoint> {
    let mounted = listed
        .into_iter()
        .filter(|mount| !wording.kernels_own.contains(&mount.filesystem.as_str()))
        .map(|mount| {
            let set = wording
                .options
                .iter()
                .filter(|(bit, _)| mount.flags & bit != 0);
            let mountpoint = Mountpoint {
                device: mount.device,
                filesystem: mount.filesystem,
                options: set.map(|(_, name)| (*name).to_string()).collect(),
                size_bytes: mount
                    .size_bytes
                    .filter(|_| mount.flags & wording.local != 0),
            };
            (mount.path, mountpoint)
        });
    mounts::listed(mounted)
}

/// The text in one of the kernel's fields, which ends with a NUL if it's
/// shorter than the field.
pub(crate) fn text(field: &[c_char]) -> String {
    // SAFETY: a `c_char` is a byte, so the same memory is read as bytes.
    let bytes = unsafe { std::slice::from_raw_parts(field.as_ptr().cast::<u8>(), field.len()) };
    match CStr::from_bytes_until_nul(bytes) {
        Ok(text) => text.to_string_lossy().into_owned(),
        Err(_) => String::from_utf8_lossy(bytes).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCAL: u64 = 0x1000;
    const WORDING: Wording = Wording {
        kernels_own: &["devfs"],
        local: LOCAL,
        options: &[(LOCAL, "local"), (0x1, "read-only"), (0x8, "nosuid")],
    };

    fn listed(path: &str, filesystem: &str, flags: u64) -> Listed {
        Listed {
            path: path.to_string(),
            device: format!("device of {path}"),
            filesystem: filesystem.to_string(),
            flags,
            size_bytes: Some(4096),
        }
    }

    #[test]
    fn mounts_are_listed_with_what_is_set_on_them_in_words() {
        let kernel = vec![
            listed("/", "ufs", LOCAL | 0x1),
            listed("/dev", "devfs", LOCAL),
            listed("/home", "nfs", 0x8),
        ];
        let mountpoints = mountpoints(kernel, &WORDING);
        let paths: Vec<&str> = mountpoints.keys().map(String::as_str).collect();
        assert_eq!(paths, ["/", "/home"]);
        let root = &mountpoints["/"];
        assert_eq!(root.device, "device of /");
        assert_eq!(root.filesystem, "ufs");
        assert_eq!(root.options, ["local", "read-only"]);
        assert_eq!(root.size_bytes, Some(4096));
        // A share has no size of its own.
        let home = &mountpoints["/home"];
        assert_eq!(home.options, ["nosuid"]);
        assert_eq!(home.size_bytes, None);
    }

    #[test]
    fn a_field_is_read_up_to_its_nul_or_its_end() {
        let field = |text: &[u8]| text.iter().map(|byte| *byte as c_char).collect::<Vec<_>>();
        assert_eq!(text(&field(b"/dev/ada0p2\0\0\0")), "/dev/ada0p2");
        assert_eq!(text(&field(b"full")), "full");
        assert_eq!(text(&field(b"\0")), "");
    }
}
