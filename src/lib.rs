//! What a host is, as opposed to what it's doing: its system, processors, memory,
//! names, addresses and hardware. The facts are named as facter names them, except
//! where [`Facts`] says otherwise.

mod networking;
mod os;

// Each system answers in its own module, and all of them the same questions.
#[cfg(any(target_os = "freebsd", target_os = "netbsd"))]
mod bsd;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(any(target_os = "freebsd", target_os = "netbsd"))]
use bsd as platform;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(windows)]
use windows as platform;

use std::fmt;

use serde::Serialize;
use sysinfo::{CpuRefreshKind, Motherboard, Networks, System};

pub use networking::{Interface, Networking, short_name};
pub use os::{Distro, MacVersion, Macosx, Os, Release, Windows};

/// Why the facts couldn't be gathered.
#[derive(Debug)]
pub struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "gathering facts: {}", self.0)
    }
}

impl std::error::Error for Error {}

/// Every fact about this host. Whatever a system doesn't say is left out.
///
/// Where this differs from facter:
/// - `os.architecture` is spelled one way on every system, `x86_64` or `arm64`.
/// - `processors.models` names each model once, not once for each processor, and
///   `processors.physicalcount` is the number of sockets on a Mac too.
/// - `networking.interfaces` is a list, as an interface's name can have dots in
///   it, and `networking.addresses` lists every address.
/// - Sizes are in bytes only.
/// - `services` lists what's installed, which facter has no fact for.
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
    /// The services Windows has installed, by the names it knows them by, such as
    /// `W3SVC`. Other systems don't list theirs yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub services: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Processors {
    /// How many the system schedules on, which counts each thread of a core.
    pub count: usize,
    /// How many processors are fitted, each in its own socket.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub physicalcount: Option<usize>,
    /// The cores of one processor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cores: Option<usize>,
    /// The threads of one core.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub threads: Option<usize>,
    pub models: Vec<String>,
}

/// How a host's processors are made up, where the system says.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Topology {
    pub(crate) physicalcount: Option<usize>,
    pub(crate) cores: Option<usize>,
    pub(crate) threads: Option<usize>,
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

/// Gathers every fact. Asking the resolver for the host's name is the one part
/// that can be slow, and it's given two seconds.
pub fn gather() -> Result<Facts, Error> {
    let hostname = System::host_name().ok();
    let canonical = hostname.as_deref().and_then(networking::canonical_name);
    gather_named(hostname.as_deref(), canonical.as_deref())
}

/// Everything but asking the resolver what the host is called.
fn gather_named(hostname: Option<&str>, canonical: Option<&str>) -> Result<Facts, Error> {
    let error = |error: sysinfo::Error| Error(error.to_string());
    let mut system = System::new().map_err(error)?;
    system.refresh_memory();
    system.refresh_cpu_list(CpuRefreshKind::nothing());
    let networks = Networks::new_with_refreshed_list().map_err(error)?;
    let interfaces = networks.iter().map(|(name, data)| {
        let name = name.to_string_lossy().into_owned();
        (name, data.mac_address(), data.ip_networks())
    });
    let kernelrelease = platform::kernel_release();
    let kernelversion = kernelrelease.as_deref().and_then(os::kernel_version);
    let board = Motherboard::new().ok();
    let topology = platform::topology();

    Ok(Facts {
        kernel: platform::KERNEL,
        kernelmajversion: kernelversion.as_deref().map(os::major_version),
        os: platform::os(kernelrelease.as_deref()),
        kernelrelease,
        kernelversion,
        processors: Processors {
            count: system.cpus().len(),
            physicalcount: topology.physicalcount,
            cores: topology.cores,
            threads: topology.threads,
            models: distinct(platform::processor_models(&system)),
        },
        memory: Memory {
            system: SystemMemory {
                total_bytes: system.total_memory(),
            },
        },
        networking: networking::gather(interfaces, hostname, canonical),
        dmi: Dmi {
            manufacturer: sysinfo::Product::vendor_name().ok(),
            product: Product {
                name: sysinfo::Product::name().ok(),
                serial_number: sysinfo::Product::serial_number().ok(),
                uuid: sysinfo::Product::uuid().ok(),
            },
            board: Board {
                manufacturer: board.as_ref().and_then(Motherboard::vendor_name),
                product: board.as_ref().and_then(Motherboard::name),
            },
        },
        services: platform::services(),
    })
}

/// Each model of processor the host has, once.
fn distinct(models: Vec<String>) -> Vec<String> {
    let mut distinct: Vec<String> = Vec::new();
    for model in models {
        let model = model.trim();
        if !model.is_empty() && !distinct.iter().any(|known| known == model) {
            distinct.push(model.to_string());
        }
    }
    distinct
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gathers_this_hosts_facts() {
        let facts = gather().unwrap();

        assert!(!facts.os.name.is_empty());
        assert!(!facts.os.family.is_empty());
        assert!(facts.os.architecture.is_some());
        assert!(facts.kernelrelease.is_some());
        assert!(facts.processors.count > 0);
        assert!(!facts.processors.models.is_empty());
        assert!(facts.memory.system.total_bytes > 0);
        let short = facts.networking.hostname.unwrap();
        assert!(!short.contains('.'), "{short}");
        assert!(facts.networking.fqdn.is_some());
    }

    #[test]
    fn gathering_twice_gives_the_same_facts() {
        // Whoever keeps a history of these would fill it with false changes. The
        // resolver is left out, as it can answer one time and be too slow the next.
        let named = || gather_named(Some("web-1"), Some("web-1.example.com")).unwrap();
        assert_eq!(named(), named());
    }

    #[test]
    fn facts_are_named_as_facter_names_them() {
        let facts = gather_named(Some("web-1"), Some("web-1.example.com")).unwrap();
        let facts = serde_json::to_value(facts).unwrap();

        assert_eq!(facts["kernel"], platform::KERNEL);
        assert!(facts["os"]["release"]["full"].is_string(), "{facts}");
        assert!(facts["processors"]["count"].is_u64());
        assert!(facts["memory"]["system"]["total_bytes"].is_u64());
        assert_eq!(facts["networking"]["fqdn"], "web-1.example.com");
        assert!(facts["dmi"]["product"].is_object());
    }

    #[test]
    fn what_a_host_does_not_say_is_left_out() {
        let dmi = serde_json::to_value(Dmi::default()).unwrap();
        assert_eq!(dmi, serde_json::json!({ "product": {}, "board": {} }));
    }

    #[test]
    fn each_processor_model_is_named_once() {
        let models = ["Xeon ", "Xeon", "", " EPYC"].map(String::from);
        assert_eq!(distinct(models.to_vec()), ["Xeon", "EPYC"]);
    }
}
