//! A number the kernel keeps under a name.

use std::ffi::CStr;

use crate::sysctl::bytes;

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
    fn the_kernel_answers_with_a_number() {
        assert!(number(c"hw.ncpu").unwrap() >= 1);
        assert_eq!(number(c"no.such.name"), None);
    }
}
