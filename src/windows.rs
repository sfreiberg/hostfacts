//! Windows, which records most of this about itself in the registry.

use std::ptr;

use sysinfo::System;
use windows_registry::LOCAL_MACHINE;
use windows_sys::Win32::System::SystemInformation::{
    GetLogicalProcessorInformationEx, RelationProcessorPackage,
};

use crate::Topology;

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

/// The name of each processor fitted, as facter lists them. Windows records a
/// name for each one it schedules on, so one is taken for each socket. Windows on
/// Arm runs an x64 program by translating it, and tells it the processor is the
/// x64 one it pretends to be, so asking the processor would describe that instead.
pub(crate) fn processor_models(system: &System) -> Vec<String> {
    let names = scheduled_models();
    let sockets = sockets().unwrap_or(1);
    let each = (system.cpus().len() / sockets).max(1);
    names.into_iter().step_by(each).take(sockets).collect()
}

fn scheduled_models() -> Vec<String> {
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
        .map(|name| name.trim().to_string())
        .collect()
}

pub(crate) fn topology(system: &System) -> Topology {
    let Some(sockets) = sockets() else {
        return Topology::default();
    };
    let cores = System::physical_core_count().ok();
    made_up(sockets, cores, system.cpus().len())
}

/// The cores of each processor and the threads of each core, worked out as
/// facter does from how many of each the whole host has.
fn made_up(sockets: usize, cores: Option<usize>, scheduled: usize) -> Topology {
    let cores = cores
        .map(|cores| cores / sockets)
        .filter(|cores| *cores > 0);
    let threads = cores.map(|cores| {
        if cores >= scheduled {
            1
        } else {
            scheduled / (cores * sockets)
        }
    });
    Topology {
        physicalcount: Some(sockets),
        cores,
        threads,
    }
}

/// How many processors are fitted. Windows describes each in a record that
/// starts with what it's about and how long it is.
fn sockets() -> Option<usize> {
    let mut length = 0;
    // SAFETY: with no buffer, only the length that one would need is written.
    unsafe {
        GetLogicalProcessorInformationEx(RelationProcessorPackage, ptr::null_mut(), &mut length);
    }
    // Whole words, so the records are lined up as Windows writes them.
    let mut buffer = vec![0_u64; (length as usize).div_ceil(8)];
    if buffer.is_empty() {
        return None;
    }
    // SAFETY: the buffer is at least `length` bytes, which is what Windows is
    // told, and it writes back how many of them it filled.
    let filled = unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorPackage,
            buffer.as_mut_ptr().cast(),
            &mut length,
        )
    };
    if filled == 0 {
        return None;
    }
    let bytes: Vec<u8> = buffer.iter().flat_map(|word| word.to_ne_bytes()).collect();
    let records = bytes.get(..length as usize)?;
    Some(counted(records)).filter(|sockets| *sockets > 0)
}

/// How many records there are, each saying its own length in its second number.
fn counted(mut records: &[u8]) -> usize {
    let mut count = 0;
    while let Some(size) = records.get(4..8) {
        let size = u32::from_ne_bytes([size[0], size[1], size[2], size[3]]) as usize;
        if size == 0 || size > records.len() {
            break;
        }
        count += 1;
        records = &records[size..];
    }
    count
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
        let system = {
            let mut system = System::new().unwrap();
            system.refresh_cpu_list(sysinfo::CpuRefreshKind::nothing());
            system
        };
        assert!(!processor_models(&system).is_empty());
        let topology = topology(&system);
        assert!(topology.physicalcount.unwrap() >= 1);
        assert!(topology.cores.unwrap() >= 1);
        assert!(topology.threads.unwrap() >= 1);
    }

    #[test]
    fn cores_and_threads_are_worked_out_as_facter_does() {
        let all = |sockets, cores, threads| Topology {
            physicalcount: Some(sockets),
            cores: Some(cores),
            threads: Some(threads),
        };
        // Two processors of eight cores, each core with two threads.
        assert_eq!(made_up(2, Some(16), 32), all(2, 8, 2));
        // One of four cores with no second threads.
        assert_eq!(made_up(1, Some(4), 4), all(1, 4, 1));
        assert_eq!(made_up(1, None, 4).cores, None);
    }

    #[test]
    fn records_are_counted_by_their_own_lengths() {
        let record = |size: u32| {
            let mut record = vec![0_u8; size as usize];
            record[4..8].copy_from_slice(&size.to_ne_bytes());
            record
        };
        let two = [record(48), record(32)].concat();
        assert_eq!(counted(&two), 2);
        assert_eq!(counted(&[]), 0);
        // One that says it's longer than what's there ends the count.
        assert_eq!(counted(&two[..60]), 1);
    }
}
