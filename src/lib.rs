//! Facts about a host: its system, processors, memory, names, addresses,
//! hardware, what it has mounted and whether it's a virtual machine. The facts
//! are named as facter names them, except where [`Facts`] says otherwise.
//!
//! Most say what the host is and stay the same from one day to the next. A few
//! say what it's doing and are different every time they're gathered, such as
//! how long it's been up, how much it's had to do and how full its filesystems
//! are. They're gathered
//! with the rest, as in facter, and whoever keeps facts to see what has
//! changed decides what to make of those.

pub mod hypervisors;
mod load;
mod mountpoints;
mod networking;
mod os;
mod uptime;
mod virtualization;

#[cfg(not(any(
    target_os = "linux",
    target_os = "macos",
    windows,
    target_os = "freebsd",
    target_os = "netbsd"
)))]
compile_error!("hostfacts is written for Linux, macOS, Windows, FreeBSD and NetBSD");

// Each system answers in its own module, and all of them the same questions.
#[cfg(any(target_os = "freebsd", target_os = "netbsd"))]
mod bsd;
#[cfg(any(target_os = "macos", target_os = "freebsd", target_os = "netbsd"))]
mod bsd_mounts;
// A processor that can say what hypervisor provides it is asked, where the
// system doesn't say for it.
#[cfg(all(any(target_os = "linux", windows), target_arch = "x86_64"))]
mod cpuid;
#[cfg(target_os = "freebsd")]
mod freebsd;
#[cfg(any(target_os = "macos", target_os = "freebsd"))]
mod fsstat;
#[cfg(any(target_os = "linux", windows))]
mod guest_rules;
#[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "netbsd"))]
mod leases;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "netbsd"))]
mod mount_rules;
#[cfg(unix)]
mod mount_space;
#[cfg(target_os = "netbsd")]
mod netbsd;
#[cfg(all(any(target_os = "linux", windows), not(target_arch = "x86_64")))]
mod no_cpuid;
#[cfg(any(target_os = "macos", target_os = "freebsd"))]
mod privacy_addresses;
#[cfg(any(target_os = "macos", target_os = "freebsd", target_os = "netbsd"))]
mod route_socket;
#[cfg(any(target_os = "macos", target_os = "freebsd", target_os = "netbsd"))]
mod sysctl;
#[cfg(any(target_os = "macos", target_os = "freebsd"))]
mod sysctl_number;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(all(any(target_os = "linux", windows), target_arch = "x86_64"))]
use cpuid as processor;
#[cfg(target_os = "freebsd")]
use freebsd as platform;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(target_os = "netbsd")]
use netbsd as platform;
#[cfg(all(any(target_os = "linux", windows), not(target_arch = "x86_64")))]
use no_cpuid as processor;
#[cfg(windows)]
use windows as platform;

use std::collections::BTreeMap;
use std::fmt;

use serde::Serialize;
use sysinfo::{CpuRefreshKind, Motherboard, Networks, System};

pub use hypervisors::Hypervisors;
pub use load::LoadAverages;
pub use mountpoints::{Mountpoint, Space};
pub use networking::{Binding, Binding6, Interface, KnownBy, Networking, short_name};
pub use os::{Distro, MacVersion, Macosx, Os, Release, Windows};
pub use uptime::SystemUptime;
pub use virtualization::Virtualization;

/// Why facts couldn't be gathered.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The system wouldn't describe itself, so there are no facts at all.
    System(String),
    /// The interfaces couldn't be listed, so `networking` has none of them.
    Interfaces(String),
    /// What's mounted couldn't be listed, so there are no `mountpoints`.
    Mountpoints(String),
    /// The kernel wouldn't say how much it's had to do, so there are no
    /// `load_averages`.
    LoadAverages(String),
    /// The kernel wouldn't say how long it's been up, so there's no
    /// `system_uptime`.
    Uptime(String),
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::System(why) => write!(formatter, "gathering facts: {why}"),
            Self::Interfaces(why) => write!(formatter, "listing the interfaces: {why}"),
            Self::Mountpoints(why) => write!(formatter, "listing what's mounted: {why}"),
            Self::LoadAverages(why) => write!(formatter, "asking for the load averages: {why}"),
            Self::Uptime(why) => write!(formatter, "asking how long it's been up: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// Every fact about this host. Whatever a system doesn't say is left out.
///
/// Where this differs from facter:
/// - `os.architecture` spells `x86_64` and `arm64` one way on every system.
/// - Memory is in bytes only.
/// - `services` lists what's installed, which facter has no fact for.
/// - `virtual` is told from what the kernel and the processor say, and
///   `virt-what`, `lspci` and `vmware` aren't run, so it has none of the
///   kinds only they tell. A virtual machine or container that nothing names
///   is `generic`, where facter has `physical`.
/// - `hypervisors` has no versions for VirtualBox and VMware yet, and a
///   machine Microsoft made is only in `hyperv` if it's a virtual one.
/// - In `mountpoints`, a filesystem on Linux that doesn't say how full it is
///   within a second is given as holding nothing, and isn't waited for.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Facts {
    /// `Linux`, `Darwin`, `windows`, `FreeBSD` or `NetBSD`.
    pub kernel: &'static str,
    /// The kernel's release in full, such as `6.8.0-45-generic`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kernelrelease: Option<String>,
    /// The release's numbers alone, such as `6.8.0`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kernelversion: Option<String>,
    /// Its first two numbers, such as `6.8`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kernelmajversion: Option<String>,
    pub os: Os,
    pub processors: Processors,
    pub memory: Memory,
    pub networking: Networking,
    /// Virtual hosts and missing rights leave some of these out.
    pub dmi: Dmi,
    /// Whether the host runs inside another, as a virtual machine or a
    /// container.
    pub is_virtual: bool,
    /// What kind of machine it is: `physical`, or what it runs in, such as
    /// `kvm`, `vmware`, `hyperv` or `docker`. It's written by facter's name
    /// for it.
    #[serde(rename = "virtual")]
    pub virtualization: Virtualization,
    /// Each hypervisor or container it runs inside, with what's known of it.
    /// Left out if it's in none, and on a Mac, FreeBSD and NetBSD, as in
    /// facter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hypervisors: Option<Hypervisors>,
    /// How much the host has had to do of late, which changes by the moment.
    /// Left out on Windows, which keeps no such averages, and if the kernel
    /// won't say, which `errors` then says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub load_averages: Option<LoadAverages>,
    /// Every filesystem that's mounted, by the path it's mounted at. Left out
    /// if they couldn't be listed, which `errors` then says, and on Windows,
    /// whose volumes aren't read yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mountpoints: Option<BTreeMap<String, Mountpoint>>,
    /// The filesystems Linux can mount from a disk, such as `ext4,xfs`, or
    /// the kinds a Mac has mounted. The others don't say, as in facter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filesystems: Option<String>,
    /// How long the host has been up, which is different every time it's
    /// asked. In a container on Linux it's how long the container has been
    /// up. Left out if the kernel won't say, which `errors` then says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_uptime: Option<SystemUptime>,
    /// The services Windows has installed, by the names it knows them by, such as
    /// `W3SVC`. Other systems don't list theirs yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub services: Option<Vec<String>>,
    /// What went wrong gathering the facts that are left out because of it, as
    /// opposed to those the host doesn't have. It isn't a fact, so it isn't
    /// written out with them.
    #[serde(skip)]
    pub errors: Vec<Error>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Processors {
    /// How many the system schedules on, which counts each thread of a core.
    pub count: usize,
    /// How many processors are fitted, each in its own socket. On a Mac it's the
    /// number of cores, as facter has it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub physicalcount: Option<usize>,
    /// The cores of one processor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cores: Option<usize>,
    /// The threads of one core.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub threads: Option<usize>,
    /// The name of each processor the system schedules on, or of each one fitted
    /// on Windows, as facter lists them.
    pub models: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Memory {
    pub system: SystemMemory,
}

/// Only what rarely changes. Swap is left out, as some systems resize it on demand.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SystemMemory {
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Dmi {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    pub product: Product,
    pub board: Board,
}

/// The host as its maker sold it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Product {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub serial_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Board {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
}

/// Where the host's fully qualified name comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fqdn<'a> {
    /// Ask the resolver, as `hostname -f` does. It gets two seconds, and one that's
    /// slow can answer one time and not the next.
    Lookup,
    /// Don't ask. A hostname that was set with its domain still gives one.
    Skip,
    /// What the resolver said before, to save asking again.
    Known(&'a str),
}

/// Gathers every fact, asking the resolver for the host's name.
pub fn gather() -> Result<Facts, Error> {
    gather_with(Fqdn::Lookup)
}

/// Gathers every fact, with the host's fully qualified name found as asked.
pub fn gather_with(fqdn: Fqdn<'_>) -> Result<Facts, Error> {
    let hostname = said(System::host_name().ok());
    let canonical = match fqdn {
        Fqdn::Lookup => hostname.as_deref().and_then(networking::canonical_name),
        Fqdn::Skip => None,
        Fqdn::Known(name) => Some(name.to_string()),
    };
    gather_named(hostname.as_deref(), canonical.as_deref())
}

/// What a system said, unless it said nothing.
pub(crate) fn said(value: Option<String>) -> Option<String> {
    let value = value?;
    let said = value.trim();
    (!said.is_empty()).then(|| said.to_string())
}

/// Everything but asking the resolver what the host is called.
fn gather_named(hostname: Option<&str>, canonical: Option<&str>) -> Result<Facts, Error> {
    let mut system = System::new().map_err(|error| Error::System(error.to_string()))?;
    system.refresh_memory();
    system.refresh_cpu_list(CpuRefreshKind::nothing());
    let mut errors = Vec::new();
    // A host that won't list its interfaces still has its other facts, and says
    // so, as one with no addresses would look the same.
    let networks = match Networks::new_with_refreshed_list() {
        Ok(networks) => Some(networks),
        Err(error) => {
            errors.push(Error::Interfaces(error.to_string()));
            None
        }
    };
    let interfaces = networks.as_ref().map(listed_interfaces);
    let routing = networking::Routing {
        routes: networking::routes(platform::route_interface),
        privacy: platform::privacy_addresses(interfaces.as_deref().unwrap_or_default()),
    };
    // The same goes for a host that won't list what it has mounted.
    let mounts = platform::mounts();
    let mountpoints = match mounts.mountpoints {
        Some(Ok(mountpoints)) => Some(mountpoints),
        Some(Err(why)) => {
            errors.push(Error::Mountpoints(why));
            None
        }
        None => None,
    };
    let load_averages = match platform::load_averages() {
        Some(Ok(load)) => Some(load),
        Some(Err(why)) => {
            errors.push(Error::LoadAverages(why));
            None
        }
        None => None,
    };
    let system_uptime = match platform::uptime() {
        Ok(seconds) => Some(SystemUptime::from_seconds(seconds)),
        Err(why) => {
            errors.push(Error::Uptime(why));
            None
        }
    };
    let dmi = dmi();
    let machine = platform::virtualization(&dmi);
    let kernelrelease = platform::kernel_release();
    let kernelversion = kernelrelease.as_deref().and_then(os::kernel_version);

    Ok(Facts {
        kernel: platform::KERNEL,
        kernelmajversion: kernelversion.as_deref().map(os::major_version),
        os: platform::os(),
        kernelrelease,
        kernelversion,
        processors: platform::processors(&system),
        memory: Memory {
            system: SystemMemory {
                total_bytes: system.total_memory(),
            },
        },
        networking: networking::gather(
            interfaces,
            hostname,
            canonical,
            &routing,
            platform::dhcp_servers(),
        ),
        dmi,
        is_virtual: machine.kind.is_virtual(),
        virtualization: machine.kind,
        hypervisors: machine.inside,
        load_averages,
        mountpoints,
        filesystems: mounts.filesystems,
        system_uptime,
        services: platform::services(),
        errors,
    })
}

/// Each interface as the system lists it.
fn listed_interfaces(networks: &Networks) -> Vec<networking::Listed<'_>> {
    let listed = networks.iter().map(|(name, data)| networking::Listed {
        name: name.to_string_lossy().into_owned(),
        mac: data.mac_address(),
        mtu: data.mtu(),
        networks: data.ip_networks(),
    });
    listed.collect()
}

/// What the host's maker recorded of it and of its board.
fn dmi() -> Dmi {
    let product = |value: Result<String, sysinfo::Error>| said(value.ok());
    let board = Motherboard::new().ok();
    Dmi {
        manufacturer: product(sysinfo::Product::vendor_name()),
        product: Product {
            name: product(sysinfo::Product::name()),
            serial_number: product(sysinfo::Product::serial_number()),
            uuid: product(sysinfo::Product::uuid()),
        },
        board: Board {
            manufacturer: said(board.as_ref().and_then(Motherboard::vendor_name)),
            product: said(board.as_ref().and_then(Motherboard::name)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gathers_this_hosts_facts() {
        let facts = gather().unwrap();

        assert!(!facts.os.name.is_empty());
        assert!(!facts.os.family.is_empty());
        assert!(facts.processors.count > 0);
        assert!(facts.memory.system.total_bytes > 0);
        let short = facts.networking.hostname.unwrap();
        assert!(!short.contains('.'), "{short}");
        assert!(facts.networking.fqdn.is_some());
    }

    #[test]
    fn a_known_name_is_taken_without_asking_the_resolver() {
        let skipped = gather_with(Fqdn::Skip).unwrap();
        let short = skipped.networking.hostname.clone().unwrap();

        // This host's own name with a domain, which no resolver would give.
        let own = format!("{short}.example.invalid");
        let known = gather_with(Fqdn::Known(&own)).unwrap();
        assert_eq!(known.networking.fqdn.as_deref(), Some(own.as_str()));
        assert_eq!(known.networking.domain.as_deref(), Some("example.invalid"));

        // A name that isn't this host's is no more use than none.
        let other = format!("not-{short}.example.invalid");
        let known = gather_with(Fqdn::Known(&other)).unwrap();
        assert_eq!(known.networking, skipped.networking);
    }

    #[test]
    fn a_host_that_lists_its_interfaces_has_no_errors() {
        let facts = gather_with(Fqdn::Skip).unwrap();
        assert_eq!(facts.errors, []);
        assert!(facts.networking.interfaces.is_some());
    }

    #[test]
    fn what_a_system_leaves_blank_is_not_said() {
        assert_eq!(said(Some("  ".to_string())), None);
        assert_eq!(said(Some(String::new())), None);
        assert_eq!(
            said(Some(" To be filled \n".to_string())).as_deref(),
            Some("To be filled")
        );
        assert_eq!(said(None), None);
    }

    #[test]
    fn gathering_twice_gives_the_same_facts() {
        // Whoever keeps a history of these would fill it with false changes. The
        // resolver is left out, as it can answer one time and be too slow the next.
        // Nor is what's mounted, as how full it is changes by the moment, nor
        // how much the host has had to do or how long it's been up.
        let named = || {
            let mut facts = gather_named(Some("web-1"), Some("web-1.example.com")).unwrap();
            facts.load_averages = None;
            facts.mountpoints = None;
            facts.system_uptime = None;
            facts
        };
        assert_eq!(named(), named());
    }

    #[test]
    fn facts_are_named_as_facter_names_them() {
        let facts = gather_named(Some("web-1"), Some("web-1.example.com")).unwrap();
        let facts = serde_json::to_value(facts).unwrap();

        assert_eq!(facts["kernel"], platform::KERNEL);
        assert!(facts["os"]["name"].is_string(), "{facts}");
        assert!(facts["processors"]["count"].is_u64());
        assert!(facts["memory"]["system"]["total_bytes"].is_u64());
        assert_eq!(facts["networking"]["fqdn"], "web-1.example.com");
        assert!(facts["dmi"]["product"].is_object());
        assert!(facts["is_virtual"].is_boolean());
        assert!(facts["virtual"].is_string(), "{facts}");
        // A physical machine is never virtual. One that keeps others on it
        // isn't either, so it doesn't go the other way.
        if facts["virtual"] == "physical" {
            assert_eq!(facts["is_virtual"], false);
        }
    }

    #[test]
    fn what_a_host_does_not_say_is_left_out() {
        let dmi = serde_json::to_value(Dmi::default()).unwrap();
        assert_eq!(dmi, serde_json::json!({ "product": {}, "board": {} }));
    }
}
