//! Windows, which records most of this about itself in the registry.

mod interfaces;
mod virtualization;

use std::ptr;

use sysinfo::System;
use windows_registry::LOCAL_MACHINE;
use windows_sys::Win32::System::SystemInformation::{
    GetLogicalProcessorInformationEx, RelationProcessorPackage,
};
use windows_sys::Win32::System::Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount};
use windows_sys::Win32::System::Time::{
    GetTimeZoneInformation, TIME_ZONE_ID_INVALID, TIME_ZONE_INFORMATION,
};

use crate::mountpoints::Mounts;
use crate::os::{self, Os, Release, Windows};
use crate::{Processors, said};

pub(crate) use interfaces::{dhcp_servers, privacy_addresses, route_interface};
pub(crate) use virtualization::virtualization;

pub(crate) const KERNEL: &str = "windows";

/// Asks the resolver for a host's canonical name.
pub(crate) const AI_CANONNAME: i32 = windows_sys::Win32::Networking::WinSock::AI_CANONNAME as i32;

const CURRENT_VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
const PROCESSORS: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor";

/// The first build of Windows 11, which still calls itself Windows 10.
const FIRST_OF_ELEVEN: u32 = 22000;

/// The first build of each server release, newest first.
const SERVERS: [(u32, &str); 7] = [
    (26100, "2025"),
    (20348, "2022"),
    (17763, "2019"),
    (14393, "2016"),
    (9600, "2012 R2"),
    (9200, "2012"),
    (7600, "2008 R2"),
];

/// The first build of each release for people, newest first.
const CLIENTS: [(u32, &str); 5] = [
    (FIRST_OF_ELEVEN, "11"),
    (10240, "10"),
    (9600, "8.1"),
    (9200, "8"),
    (7600, "7"),
];

pub(crate) fn os() -> Os {
    let version = LOCAL_MACHINE.open(CURRENT_VERSION).ok();
    let recorded = |name: &str| said(version.as_ref()?.get_string(name).ok());
    let build = recorded("CurrentBuildNumber").and_then(|build| build.parse().ok());
    let product = recorded("ProductName");
    let server = recorded("InstallationType").is_some_and(|kind| kind.starts_with("Server"));
    let release = release_name(product.as_deref(), server, build);
    Os {
        name: KERNEL.to_string(),
        family: KERNEL.to_string(),
        release: release.as_deref().map(whole),
        architecture: architecture().map(|reported| os::architecture(&reported)),
        distro: None,
        macosx: None,
        windows: Some(Windows {
            product_name: product.map(|product| product_name(&product, server, build)),
            display_version: recorded("DisplayVersion"),
        }),
    }
}

/// A release that's one name, such as `2012 R2` or `8.1`, with no smaller part.
fn whole(release: &str) -> Release {
    Release {
        full: release.to_string(),
        major: release.to_string(),
        minor: None,
    }
}

/// The release as facter has it: the year of a server, such as `2022` or
/// `2012 R2`, and the version of one for people, such as 11. A server says its
/// year in its name, or its build does where the name has none. The others are
/// only told apart by their build, as Windows 11 records itself as Windows 10.
fn release_name(product: Option<&str>, server: bool, build: Option<u32>) -> Option<String> {
    let words: Vec<&str> = product.unwrap_or_default().split_whitespace().collect();
    let named = words.iter().position(|word| *word == "Server");
    if named.is_none() && !server {
        return since(&CLIENTS, build?);
    }
    // The year, where the name has one, is the word after `Server`.
    let after_server = named.map_or(&[][..], |named| &words[named + 1..]);
    let numbered = |word: &&&str| word.starts_with(|first: char| first.is_ascii_digit());
    match after_server.first().filter(numbered) {
        Some(year) if after_server.get(1) == Some(&"R2") => Some(format!("{year} R2")),
        Some(year) => Some((*year).to_string()),
        None => since(&SERVERS, build?),
    }
}

/// The newest release that a build is no older than.
fn since(releases: &[(u32, &str)], build: u32) -> Option<String> {
    let release = releases.iter().find(|(first, _)| build >= *first)?;
    Some(release.1.to_string())
}

/// What Windows calls itself, such as `Windows 11 Pro`. Windows 11 still
/// records itself as Windows 10, so its name is put right.
fn product_name(recorded: &str, server: bool, build: Option<u32>) -> String {
    let eleven = !server && build.is_some_and(|build| build >= FIRST_OF_ELEVEN);
    if eleven {
        recorded.replacen("Windows 10", "Windows 11", 1)
    } else {
        recorded.to_string()
    }
}

/// The kernel's version with its build, such as `10.0.26100`.
pub(crate) fn kernel_release() -> Option<String> {
    let version = LOCAL_MACHINE.open(CURRENT_VERSION).ok()?;
    let major = version.get_u32("CurrentMajorVersionNumber").ok()?;
    let minor = version.get_u32("CurrentMinorVersionNumber").ok()?;
    let build = version.get_string("CurrentBuildNumber").ok()?;
    Some(format!("{major}.{minor}.{build}"))
}

/// The architecture of the processor itself, by Windows' name for it. An x64
/// program on Arm is told it's on x64, so the processor isn't asked.
fn architecture() -> Option<String> {
    LOCAL_MACHINE
        .open(r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment")
        .and_then(|key| key.get_string("PROCESSOR_ARCHITECTURE"))
        .ok()
}

/// As facter lists them: the processors Windows schedules on, the ones fitted,
/// the cores of each, the threads of each core, and each fitted one's name.
pub(crate) fn processors(system: &System) -> Processors {
    let count = scheduled().unwrap_or_else(|| system.cpus().len());
    let sockets = sockets();
    let cores = System::physical_core_count().ok();
    let (cores, threads) = match sockets {
        Some(sockets) => made_up(sockets, cores, count),
        None => (None, None),
    };
    Processors {
        count,
        physicalcount: sockets,
        cores,
        threads,
        models: models(count, sockets.unwrap_or(1)),
    }
}

/// How many processors Windows schedules on, in every group of them. A program
/// is only told of its own group's, which is at most 64.
fn scheduled() -> Option<usize> {
    // SAFETY: it takes a number and gives one back.
    let count = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
    (count > 0).then_some(count as usize)
}

/// The name of each processor fitted. Windows records a name for each one it
/// schedules on, so the first of each socket's is read. Windows on Arm runs an x64
/// program by translating it, and tells it the processor is the x64 one it
/// pretends to be, so asking the processor would describe that instead.
fn models(scheduled: usize, sockets: usize) -> Vec<String> {
    let Ok(processors) = LOCAL_MACHINE.open(PROCESSORS) else {
        return Vec::new();
    };
    let each = (scheduled / sockets).max(1);
    (0..sockets)
        .filter_map(|socket| {
            let recorded = processors.open((socket * each).to_string()).ok()?;
            said(recorded.get_string("ProcessorNameString").ok())
        })
        .collect()
}

/// The cores of each processor and the threads of each core, from how many of
/// each the whole host has. Where cores differ, it's the most any has.
fn made_up(
    sockets: usize,
    cores: Option<usize>,
    scheduled: usize,
) -> (Option<usize>, Option<usize>) {
    let Some(cores) = cores.filter(|cores| *cores > 0) else {
        return (None, None);
    };
    let each = cores.div_ceil(sockets);
    (Some(each), Some(scheduled.div_ceil(cores).max(1)))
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
    Some(record_count(records)).filter(|sockets| *sockets > 0)
}

/// How many records there are, each saying its own length in its second number.
fn record_count(mut records: &[u8]) -> usize {
    /// Where a record's length is, after the number saying what it's about.
    const SIZE: std::ops::Range<usize> = 4..8;

    let mut count = 0;
    while let Some(size) = records.get(SIZE) {
        let size = u32::from_ne_bytes([size[0], size[1], size[2], size[3]]) as usize;
        if size == 0 || size > records.len() {
            break;
        }
        count += 1;
        records = &records[size..];
    }
    count
}

/// Windows' volumes aren't read yet, nor which filesystems it can mount.
pub(crate) fn mounts() -> Mounts {
    Mounts {
        mountpoints: None,
        filesystems: None,
    }
}

/// What Windows answers when the clocks have been put forward for the
/// summer, which its Rust bindings have no name for.
const DAYLIGHT_TIME: u32 = 2;

/// What Windows calls the timezone the host keeps its clock in, as it is
/// now, such as `Pacific Standard Time` or `Pacific Daylight Time`. Windows
/// has no shorter names for them.
pub(crate) fn timezone() -> Option<String> {
    let mut zone = std::mem::MaybeUninit::<TIME_ZONE_INFORMATION>::uninit();
    // SAFETY: it's given somewhere of the size it fills in, and says if it
    // couldn't.
    let now = unsafe { GetTimeZoneInformation(zone.as_mut_ptr()) };
    if now == TIME_ZONE_ID_INVALID {
        return None;
    }
    // SAFETY: it said it filled it in.
    let zone = unsafe { zone.assume_init() };
    let name = if now == DAYLIGHT_TIME {
        zone.DaylightName
    } else {
        zone.StandardName
    };
    said(Some(wide_text(&name)))
}

/// Text as Windows keeps it, up to the NUL that ends it.
fn wide_text(units: &[u16]) -> String {
    let end = units.iter().position(|unit| *unit == 0);
    String::from_utf16_lossy(&units[..end.unwrap_or(units.len())])
}

/// The services Windows has installed. Drivers are left out.
pub(crate) fn services() -> Option<Vec<String>> {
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
                .is_ok_and(is_service)
        })
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    Some(names)
}

/// Whether a kind of entry is a service that stays. Drivers aren't services, and
/// the copy of a per-user service made for whoever signs in gets a new name each
/// time, such as `CDPUserSvc_3b7a1`.
fn is_service(kind: u32) -> bool {
    /// A service of its own, or one sharing a process.
    const SERVICE: u32 = 0x10 | 0x20;
    /// `SERVICE_USERSERVICE_INSTANCE`.
    const FOR_ONE_SIGN_IN: u32 = 0x80;
    kind & SERVICE != 0 && kind & FOR_ONE_SIGN_IN == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_servers_release_is_its_year() {
        let of = |product: &str, build: u32| release_name(Some(product), true, Some(build));
        assert_eq!(
            of("Windows Server 2022 Datacenter", 20348).as_deref(),
            Some("2022")
        );
        assert_eq!(
            of("Windows Server 2025 Standard", 26100).as_deref(),
            Some("2025")
        );
        assert_eq!(
            of("Windows Server 2012 R2 Standard", 9600).as_deref(),
            Some("2012 R2")
        );
        // One whose name has no year is told by its build.
        assert_eq!(
            of("Windows Server Datacenter", 20348).as_deref(),
            Some("2022")
        );
        assert_eq!(
            of("Windows Server Standard", 17763).as_deref(),
            Some("2019")
        );
        assert_eq!(
            of("Windows Server Standard", 18363).as_deref(),
            Some("2019")
        );
        // One that doesn't call itself a server, but is installed as one.
        assert_eq!(of("Azure Stack HCI", 20348).as_deref(), Some("2022"));
        assert_eq!(
            release_name(Some("Windows Server Datacenter"), true, None),
            None
        );
    }

    #[test]
    fn other_releases_are_told_apart_by_their_build() {
        let of = |product: &str, build: u32| release_name(Some(product), false, Some(build));
        // Windows 11 still records itself as Windows 10.
        assert_eq!(of("Windows 10 Pro", 26100).as_deref(), Some("11"));
        assert_eq!(of("Windows 10 Pro", 19045).as_deref(), Some("10"));
        assert_eq!(of("Windows 8.1 Pro", 9600).as_deref(), Some("8.1"));
        assert_eq!(of("Windows 8 Pro", 9200).as_deref(), Some("8"));
        assert_eq!(of("Windows 7 Professional", 7601).as_deref(), Some("7"));
        // Older than any of them.
        assert_eq!(of("Windows Vista", 6002), None);
        assert_eq!(
            release_name(None, false, Some(22000)).as_deref(),
            Some("11")
        );
        assert_eq!(release_name(Some("Windows 10 Pro"), false, None), None);
    }

    #[test]
    fn a_release_is_one_name() {
        let release = whole("2012 R2");
        assert_eq!(
            (release.full.as_str(), release.major.as_str()),
            ("2012 R2", "2012 R2")
        );
        assert_eq!(whole("8.1").minor, None);
    }

    #[test]
    fn windows_11_is_called_so() {
        assert_eq!(
            product_name("Windows 10 Pro", false, Some(26100)),
            "Windows 11 Pro"
        );
        assert_eq!(
            product_name("Windows 10 Pro", false, Some(19045)),
            "Windows 10 Pro"
        );
        let server = "Windows Server 2025 Standard";
        assert_eq!(product_name(server, true, Some(26100)), server);
    }

    #[test]
    fn text_as_windows_keeps_it_ends_at_the_nul() {
        let kept: Vec<u16> = "Pacific Standard Time\0left over".encode_utf16().collect();
        assert_eq!(wide_text(&kept), "Pacific Standard Time");
        let full: Vec<u16> = "UTC".encode_utf16().collect();
        assert_eq!(wide_text(&full), "UTC");
        assert_eq!(wide_text(&[]), "");
        assert!(!timezone().unwrap().is_empty());
    }

    #[test]
    fn windows_says_what_it_is() {
        assert!(kernel_release().unwrap().starts_with("10."));
        assert!(!services().unwrap().is_empty());
        let os = os();
        assert!(os.release.is_some());
        assert!(os.architecture.is_some());
    }

    #[test]
    fn windows_says_how_its_processors_are_made_up() {
        let mut system = System::new().unwrap();
        system.refresh_cpu_list(sysinfo::CpuRefreshKind::nothing());
        let processors = processors(&system);
        let sockets = processors.physicalcount.unwrap();
        let cores = processors.cores.unwrap();
        let threads = processors.threads.unwrap();
        assert!(sockets >= 1 && cores >= 1 && threads >= 1);
        assert!(processors.count >= system.cpus().len());
        assert!(sockets * cores * threads >= processors.count);
        assert_eq!(processors.models.len(), sockets);
    }

    #[test]
    fn cores_and_threads_are_worked_out_from_the_whole_hosts() {
        // Two processors of eight cores, each core with two threads.
        assert_eq!(made_up(2, Some(16), 32), (Some(8), Some(2)));
        // One of four cores with no second threads.
        assert_eq!(made_up(1, Some(4), 4), (Some(4), Some(1)));
        // Eight cores with two threads and eight with one.
        assert_eq!(made_up(1, Some(16), 24), (Some(16), Some(2)));
        // Four of twenty cores, which is more than one group of 64.
        assert_eq!(made_up(4, Some(80), 160), (Some(20), Some(2)));
        assert_eq!(made_up(1, None, 4), (None, None));
    }

    #[test]
    fn records_are_counted_by_their_own_lengths() {
        let record = |size: u32| {
            let mut record = vec![0_u8; size as usize];
            record[4..8].copy_from_slice(&size.to_ne_bytes());
            record
        };
        let two = [record(48), record(32)].concat();
        assert_eq!(record_count(&two), 2);
        assert_eq!(record_count(&[]), 0);
        // One that says it's longer than what's there ends the count.
        assert_eq!(record_count(&two[..60]), 1);
    }

    #[test]
    fn drivers_and_copies_for_one_sign_in_are_not_services() {
        assert!(is_service(0x10));
        assert!(is_service(0x20));
        // What each sign-in's copy is made from keeps its name.
        assert!(is_service(0x60));
        assert!(!is_service(0xE0));
        assert!(!is_service(0xD0));
        assert!(!is_service(0x01));
        assert!(!is_service(0x02));
    }
}
