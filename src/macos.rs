//! macOS, which facter knows by its kernel, Darwin.

use std::net::Ipv4Addr;
use std::process::Command;

use sysinfo::System;

use crate::Processors;
use crate::os::{MacVersion, Macosx, Os};
use crate::sysctl::{bytes, number};
use crate::unix::Topology;

pub(crate) use crate::unix::{AI_CANONNAME, kernel_release, services};

pub(crate) const KERNEL: &str = "Darwin";

/// The release is Darwin's, and the version people know is under `macosx`.
pub(crate) fn os(kernelrelease: Option<&str>) -> Os {
    Os {
        name: KERNEL.to_string(),
        family: KERNEL.to_string(),
        release: kernelrelease.and_then(crate::unix::release),
        architecture: Some(architecture()),
        distro: None,
        macosx: Some(Macosx {
            product: "macOS".to_string(),
            build: text(c"kern.osversion"),
            version: System::os_version().ok().as_deref().and_then(version),
        }),
        windows: None,
    }
}

/// The DHCP server an interface's address came from. Only root can read the
/// leases, so `ipconfig` is asked, as facter asks it.
pub(crate) fn dhcp_server(interface: &str, _addresses: &[Ipv4Addr]) -> Option<Ipv4Addr> {
    let asked = Command::new("/usr/sbin/ipconfig")
        .args(["getoption", interface, "server_identifier"])
        .output()
        .ok()?;
    String::from_utf8(asked.stdout).ok()?.trim().parse().ok()
}

/// The processor's own architecture. A program built for Intel runs on Apple's
/// processors by being translated, and is told it's on Intel.
fn architecture() -> String {
    if number(c"sysctl.proc_translated") == Some(1) {
        "arm64".to_string()
    } else {
        crate::unix::architecture()
    }
}

pub(crate) fn processors(system: &System) -> Processors {
    crate::unix::processors(system, topology())
}

/// Read from where facter reads them, so `physicalcount` is the number of cores.
fn topology() -> Topology {
    let cores = number(c"machdep.cpu.core_count").filter(|cores| *cores > 0);
    let threads = number(c"machdep.cpu.thread_count");
    Topology {
        physicalcount: number(c"hw.physicalcpu_max"),
        cores,
        threads: cores
            .zip(threads)
            .map(|(cores, threads)| threads.div_ceil(cores)),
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

/// Text the kernel keeps under a name.
fn text(name: &std::ffi::CStr) -> Option<String> {
    let value = bytes(name)?;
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
        let plain = |character: char| character.is_ascii_alphanumeric();
        assert!(build.chars().all(plain), "{build}");
        assert_eq!(text(c"no.such.name"), None);
    }

    #[test]
    fn the_architecture_is_the_processors_own() {
        // Apple's processors say so whatever the program was built for.
        if number(c"hw.optional.arm64") == Some(1) {
            assert_eq!(architecture(), "arm64");
        } else {
            assert_eq!(architecture(), "x86_64");
        }
    }

    #[test]
    fn an_interface_with_no_lease_has_no_dhcp_server() {
        assert_eq!(dhcp_server("lo0", &[]), None);
        assert_eq!(dhcp_server("no-such-interface", &[]), None);
    }
}
