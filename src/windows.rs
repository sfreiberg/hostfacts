//! Windows, which records most of this about itself in the registry.

use sysinfo::System;
use windows_registry::LOCAL_MACHINE;

use crate::os::{self, Os, Release, Windows};

pub(crate) const KERNEL: &str = "windows";

pub(crate) fn os(_kernelrelease: Option<&str>) -> Os {
    Os {
        name: KERNEL.to_string(),
        family: KERNEL.to_string(),
        release: System::os_version().ok().as_deref().and_then(release),
        architecture: architecture().map(|reported| os::architecture(&reported)),
        distro: None,
        macosx: None,
        windows: Some(Windows {
            product_name: System::long_os_version().ok(),
            display_version: display_version(),
        }),
    }
}

/// Windows' version without its build: `11` of `11 (26100)`.
fn release(version: &str) -> Option<Release> {
    Release::of(version.split(" (").next().unwrap_or(version))
}

const CURRENT_VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
const PROCESSORS: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor";

/// The kernel's version with its build, such as `10.0.26100`.
pub(crate) fn kernel_release() -> Option<String> {
    let version = LOCAL_MACHINE.open(CURRENT_VERSION).ok()?;
    let major = version.get_u32("CurrentMajorVersionNumber").ok()?;
    let minor = version.get_u32("CurrentMinorVersionNumber").ok()?;
    let build = version.get_string("CurrentBuildNumber").ok()?;
    Some(format!("{major}.{minor}.{build}"))
}

/// The update Windows is on, such as `24H2`.
fn display_version() -> Option<String> {
    let version = LOCAL_MACHINE.open(CURRENT_VERSION).ok()?;
    version.get_string("DisplayVersion").ok()
}

/// The architecture of the processor itself, by Windows' name for it. An x64
/// program on Arm is told it's on x64, so the processor isn't asked.
fn architecture() -> Option<String> {
    LOCAL_MACHINE
        .open(r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment")
        .and_then(|key| key.get_string("PROCESSOR_ARCHITECTURE"))
        .ok()
}

/// The name of each processor, as Windows records them. Windows on Arm runs an
/// x64 program by translating it, and tells it the processor is the x64 one it
/// pretends to be, so asking the processor would describe that instead.
pub(crate) fn processor_models(_system: &System) -> Vec<String> {
    let Ok(processors) = LOCAL_MACHINE.open(PROCESSORS) else {
        return Vec::new();
    };
    let Ok(numbers) = processors.keys() else {
        return Vec::new();
    };
    numbers
        .filter_map(|number| {
            processors
                .open(number)
                .and_then(|key| key.get_string("ProcessorNameString"))
                .ok()
        })
        .collect()
}

/// The services Windows has installed. Drivers are left out.
pub(crate) fn services() -> Option<Vec<String>> {
    // Any of these bits makes it a service of its own or sharing a process,
    // rather than a driver.
    const SERVICE: u32 = 0x10 | 0x20;
    let services = LOCAL_MACHINE
        .open(r"SYSTEM\CurrentControlSet\Services")
        .ok()?;
    let mut names: Vec<String> = services
        .keys()
        .ok()?
        .filter(|name| {
            services
                .open(name)
                .and_then(|key| key.get_u32("Type"))
                .is_ok_and(|kind| kind & SERVICE != 0)
        })
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    Some(names)
}

/// How its processors are made up isn't read yet.
pub(crate) fn topology() -> crate::Topology {
    crate::Topology::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releases_leave_out_the_build() {
        let eleven = release("11 (26100)").unwrap();
        assert_eq!((eleven.full.as_str(), eleven.major.as_str()), ("11", "11"));
        assert_eq!(eleven.minor, None);
        assert_eq!(release("2022").unwrap().full, "2022");
        assert_eq!(release(""), None);
    }

    #[test]
    fn windows_says_what_it_is() {
        assert!(kernel_release().unwrap().starts_with("10."));
        assert!(!services().unwrap().is_empty());
        assert!(!processor_models(&System::new().unwrap()).is_empty());
    }
}
