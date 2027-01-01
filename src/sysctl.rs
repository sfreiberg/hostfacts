//! What the kernel says under a name, as the `sysctl` command prints.

use std::ffi::CStr;
use std::ptr;

/// The bytes kept under a name.
pub(crate) fn bytes(name: &CStr) -> Option<Vec<u8>> {
    let mut size = 0;
    // SAFETY: the name ends in a NUL, and with no buffer only the size is written.
    let sized = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            ptr::null_mut(),
            &mut size,
            ptr::null_mut(),
            0,
        )
    };
    if sized != 0 {
        return None;
    }
    let mut value = vec![0_u8; size];
    // SAFETY: the buffer is `size` bytes long, which is what the kernel is told,
    // and it writes back how many of them it filled.
    let read = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            value.as_mut_ptr().cast(),
            &mut size,
            ptr::null_mut(),
            0,
        )
    };
    if read != 0 {
        return None;
    }
    value.truncate(size);
    Some(value)
}

/// Text the kernel keeps under a name.
pub(crate) fn text(name: &CStr) -> Option<String> {
    let value = bytes(name)?;
    let text = String::from_utf8(value).ok()?;
    let text = text.trim_end_matches('\0').trim();
    (!text.is_empty()).then(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernel_answers_by_name() {
        assert!(!bytes(c"kern.ostype").unwrap().is_empty());
        assert!(!text(c"kern.ostype").unwrap().ends_with('\0'));
        assert_eq!(text(c"no.such.name"), None);
    }
}
