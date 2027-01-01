//! What a Mac and the BSDs have mounted, which their kernels list alike, each
//! mount with what's set on it as bits of a number.

use std::collections::BTreeMap;
use std::ffi::{CStr, c_char};

use crate::{Mountpoint, Space};

/// A mount as the kernel lists it.
pub(crate) struct Listed {
    pub(crate) path: String,
    pub(crate) device: String,
    pub(crate) filesystem: String,
    /// What's set on it, each thing a bit.
    pub(crate) flags: u64,
    pub(crate) space: Space,
}

/// What each bit set on a mount is called, in the order they're said.
pub(crate) type Options = [(u64, &'static str)];

/// The mounts the kernel lists, by path, with what's set on each in words.
pub(crate) fn mountpoints(
    listed: impl IntoIterator<Item = Listed>,
    options: &Options,
) -> BTreeMap<String, Mountpoint> {
    let mounted = listed.into_iter().map(|mount| {
        let set = options.iter().filter(|(bit, _)| mount.flags & bit != 0);
        let mountpoint = Mountpoint {
            options: set.map(|(_, name)| (*name).to_string()).collect(),
            space: mount.space,
            device: mount.device,
            filesystem: mount.filesystem,
        };
        (mount.path, mountpoint)
    });
    mounted.collect()
}

/// Everything of one kind that the kernel lists, or why it wouldn't list them.
/// `ask` is given somewhere to write them and how many bytes there's room
/// for, or nowhere and none, and says how many there are, or less than none
/// if it failed.
///
/// # Safety
///
/// `ask` has to write whole ones, as the kernel does, and no more of them
/// than there's room for.
pub(crate) unsafe fn asked<T>(
    ask: impl Fn(*mut T, usize) -> libc::c_int,
) -> Result<Vec<T>, String> {
    let failed = || std::io::Error::last_os_error().to_string();
    // With nowhere to write them, it only says how many there are.
    let count = usize::try_from(ask(std::ptr::null_mut(), 0)).map_err(|_| failed())?;
    // Room for a few more, in case something is mounted meanwhile.
    let mut listed = Vec::<T>::with_capacity(count + 8);
    let room = listed.capacity() * size_of::<T>();
    let filled = usize::try_from(ask(listed.as_mut_ptr(), room)).map_err(|_| failed())?;
    // SAFETY: it wrote as many as it says, which is no more than there's room
    // for.
    unsafe { listed.set_len(filled.min(listed.capacity())) };
    Ok(listed)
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
    use crate::mounts;

    const OPTIONS: &Options = &[(0x1, "read-only"), (0x8, "nosuid"), (0x1000, "local")];

    fn listed(path: &str, flags: u64) -> Listed {
        Listed {
            path: path.to_string(),
            device: format!("device of {path}"),
            filesystem: "ufs".to_string(),
            flags,
            space: mounts::space(1000, 300, 400, 1000),
        }
    }

    #[test]
    fn mounts_are_listed_with_what_is_set_on_them_in_words() {
        let kernels = [listed("/", 0x1000 | 0x1), listed("/home", 0)];
        let mountpoints = mountpoints(kernels, OPTIONS);
        let paths: Vec<&str> = mountpoints.keys().map(String::as_str).collect();
        assert_eq!(paths, ["/", "/home"]);
        let root = &mountpoints["/"];
        assert_eq!(root.device, "device of /");
        assert_eq!(root.filesystem, "ufs");
        assert_eq!(root.options, ["read-only", "local"]);
        assert_eq!(root.space.capacity, "40.00%");
        assert!(mountpoints["/home"].options.is_empty());
    }

    #[test]
    fn a_field_is_read_up_to_its_nul_or_its_end() {
        let field = |text: &[u8]| text.iter().map(|byte| *byte as c_char).collect::<Vec<_>>();
        assert_eq!(text(&field(b"/dev/ada0p2\0\0\0")), "/dev/ada0p2");
        assert_eq!(text(&field(b"full")), "full");
        assert_eq!(text(&field(b"\0")), "");
    }
}
