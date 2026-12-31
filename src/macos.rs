//! macOS, which facter knows by its kernel, Darwin.

use std::ffi::CStr;
use std::ptr;

use sysinfo::System;

use crate::Topology;
use crate::os::{MacVersion, Macosx, Os, Release};

pub(crate) use crate::unix::{kernel_release, processor_models, services};

pub(crate) const KERNEL: &str = "Darwin";

/// The release is Darwin's, and the version people know is under `macosx`.
pub(crate) fn os(kernelrelease: Option<&str>) -> Os {
    Os {
        name: KERNEL.to_string(),
        family: KERNEL.to_string(),
        release: kernelrelease.and_then(Release::of),
        architecture: Some(crate::unix::architecture()),
        distro: None,
        macosx: Some(Macosx {
            product: "macOS".to_string(),
            build: text(c"kern.osversion"),
            version: System::os_version().ok().as_deref().and_then(version),
        }),
        windows: None,
    }
}

/// facter reads the cores and threads from the same places. Its `physicalcount`
/// is the number of cores, where this is the number of sockets, as it is on
/// other systems.
pub(crate) fn topology() -> Topology {
    let cores = number(c"machdep.cpu.core_count").filter(|cores| *cores > 0);
    let threads = number(c"machdep.cpu.thread_count");
    Topology {
        physicalcount: number(c"hw.packages"),
        cores,
        threads: cores.zip(threads).map(|(cores, threads)| threads / cores),
    }
}

/// A version's numbers as facter splits them. Mac OS X 10 kept its second number
/// for years, so it's part of the major version there.
fn version(full: &str) -> Option<MacVersion> {
    let parts: Vec<&str> = full.trim().split('.').collect();
    let part = |index: usize| parts.get(index).map(|part| (*part).to_string());
    let first = part(0).filter(|first| !first.is_empty())?;
    let version = if first == "10" {
        MacVersion {
            full: full.trim().to_string(),
            major: parts.iter().take(2).copied().collect::<Vec<_>>().join("."),
            minor: part(parts.len() - 1).unwrap_or_default(),
            patch: None,
        }
    } else {
        MacVersion {
            full: full.trim().to_string(),
            major: first,
            minor: part(1).unwrap_or_else(|| "0".to_string()),
            patch: Some(part(2).unwrap_or_else(|| "0".to_string())),
        }
    };
    Some(version)
}

/// What the kernel says under a name, as `sysctl` prints.
fn sysctl(name: &CStr) -> Option<Vec<u8>> {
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

fn number(name: &CStr) -> Option<usize> {
    let value = sysctl(name)?;
    let number = match value.len() {
        4 => i64::from(i32::from_ne_bytes(value.try_into().ok()?)),
        8 => i64::from_ne_bytes(value.try_into().ok()?),
        _ => return None,
    };
    usize::try_from(number).ok()
}

fn text(name: &CStr) -> Option<String> {
    let value = sysctl(name)?;
    let text = String::from_utf8(value).ok()?;
    let text = text.trim_end_matches('\0').trim();
    (!text.is_empty()).then(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(full: &str) -> (String, String, Option<String>) {
        let version = version(full).unwrap();
        assert_eq!(version.full, full);
        (version.major, version.minor, version.patch)
    }

    #[test]
    fn versions_are_split_as_facter_splits_them() {
        let all = |major: &str, minor: &str, patch: Option<&str>| {
            (
                major.to_string(),
                minor.to_string(),
                patch.map(String::from),
            )
        };
        assert_eq!(numbers("26.6.2"), all("26", "6", Some("2")));
        assert_eq!(numbers("15.0"), all("15", "0", Some("0")));
        assert_eq!(numbers("14"), all("14", "0", Some("0")));
        assert_eq!(numbers("10.15.7"), all("10.15", "7", None));
        assert_eq!(version(""), None);
    }

    #[test]
    fn this_mac_says_how_its_processors_are_made_up() {
        let topology = topology();
        assert!(topology.physicalcount.unwrap() >= 1);
        assert!(topology.cores.unwrap() >= 1);
        assert!(topology.threads.unwrap() >= 1);
    }

    #[test]
    fn this_mac_says_its_build() {
        let build = text(c"kern.osversion").unwrap();
        assert!(
            build
                .chars()
                .all(|character| character.is_ascii_alphanumeric()),
            "{build}"
        );
        assert_eq!(number(c"no.such.name"), None);
    }
}
