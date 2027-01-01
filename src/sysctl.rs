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

pub(crate) fn number(name: &CStr) -> Option<usize> {
    let value = bytes(name)?;
    let number = match value.len() {
        4 => i64::from(i32::from_ne_bytes(value.try_into().ok()?)),
        8 => i64::from_ne_bytes(value.try_into().ok()?),
        _ => return None,
    };
    usize::try_from(number).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernel_answers_by_name() {
        assert!(number(c"hw.ncpu").unwrap() >= 1);
        assert!(!bytes(c"kern.ostype").unwrap().is_empty());
        assert_eq!(number(c"no.such.name"), None);
    }
}
