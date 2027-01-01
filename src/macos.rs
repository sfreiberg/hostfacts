//! macOS, which facter knows by its kernel, Darwin.

use std::collections::BTreeSet;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use sysinfo::System;

use crate::bsd_mounts::{self, Listed as ListedMount, bit};
use crate::mount_space::Usage;
use crate::mountpoints::Mounts;
use crate::networking::Listed;
use crate::os::{MacVersion, Macosx, Os};
use crate::route_socket::Layout;
use crate::sysctl::text;
use crate::sysctl_number::number;
use crate::unix::GENERIC;
use crate::unix::Topology;
use crate::virtualization::{PHYSICAL, Virtualization};
use crate::{Dmi, Processors, Space};

pub(crate) use crate::unix::{AI_CANONNAME, kernel_release, services};

pub(crate) const KERNEL: &str = "Darwin";

/// What's set on a Mac's mounts, as facter words each.
fn mount_options() -> Vec<(u64, &'static str)> {
    vec![
        (bit(libc::MNT_RDONLY), "readonly"),
        (bit(libc::MNT_SYNCHRONOUS), "noasync"),
        (bit(libc::MNT_NOEXEC), "noexec"),
        (bit(libc::MNT_NOSUID), "nosuid"),
        (bit(libc::MNT_NODEV), "nodev"),
        (bit(libc::MNT_UNION), "union"),
        (bit(libc::MNT_ASYNC), "async"),
        (bit(libc::MNT_CPROTECT), "content-protection"),
        (bit(libc::MNT_EXPORTED), "exported"),
        (bit(libc::MNT_QUARANTINE), "quarantined"),
        (bit(libc::MNT_LOCAL), "local"),
        (bit(libc::MNT_QUOTA), "quota"),
        (bit(libc::MNT_ROOTFS), "root"),
        (bit(libc::MNT_DONTBROWSE), "nobrowse"),
        (bit(libc::MNT_IGNORE_OWNERSHIP), "noowners"),
        (bit(libc::MNT_AUTOMOUNTED), "automounted"),
        (bit(libc::MNT_JOURNALED), "journaled"),
        (bit(libc::MNT_NOUSERXATTR), "nouserxattr"),
        (bit(libc::MNT_DEFWRITE), "deferwrites"),
        (bit(libc::MNT_NOATIME), "noatime"),
    ]
}

/// What's mounted, and the kinds of filesystem that are, which is what facter
/// gives as a Mac's filesystems. The kernel is asked once for both.
pub(crate) fn mounts() -> Mounts {
    let listed = crate::fsstat::listed(how_full);
    let filesystems = listed.as_deref().ok().and_then(kinds);
    let mountpoints = listed.map(|listed| bsd_mounts::mountpoints(listed, &mount_options()));
    Mounts {
        mountpoints: Some(mountpoints),
        filesystems,
    }
}

/// How full a mount is, as facter works it out for a Mac: what's used is all
/// that isn't free to whoever isn't root, out of everything.
fn how_full(size: u64, _free: u64, available: u64) -> Space {
    let usage = Usage {
        size_bytes: size,
        available_bytes: available,
        used_bytes: size.saturating_sub(available),
        out_of: size,
    };
    usage.space()
}

/// The kinds of filesystem among some mounts, each once, in order and with
/// commas between, such as `apfs,autofs,devfs`.
fn kinds(mounts: &[ListedMount]) -> Option<String> {
    let kinds: BTreeSet<&str> = mounts
        .iter()
        .map(|mount| mount.filesystem.as_str())
        .collect();
    crate::said(Some(kinds.into_iter().collect::<Vec<_>>().join(",")))
}

/// The release is Darwin's, and the version people know is under `macosx`.
pub(crate) fn os() -> Os {
    Os {
        name: KERNEL.to_string(),
        family: KERNEL.to_string(),
        release: kernel_release().as_deref().and_then(crate::unix::release),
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

/// How long `ipconfig` gets to answer before an interface goes without.
const IPCONFIG_LIMIT: Duration = Duration::from_secs(2);

/// Finds the DHCP server an interface's address came from. Only root can read
/// the leases, so `ipconfig` is asked, as facter asks it.
pub(crate) fn dhcp_servers() -> impl Fn(&str, &[Ipv4Addr]) -> Option<Ipv4Addr> {
    |interface, _addresses| dhcp_server(interface)
}

fn dhcp_server(interface: &str) -> Option<Ipv4Addr> {
    let mut ipconfig = Command::new("/usr/sbin/ipconfig");
    ipconfig.args(["getoption", interface, "server_identifier"]);
    printed_within(ipconfig, IPCONFIG_LIMIT)?
        .trim()
        .parse()
        .ok()
}

/// What a program prints, if it's done in time. One that isn't is stopped, so
/// a program that never answers can't hold the facts up.
fn printed_within(mut program: Command, limit: Duration) -> Option<String> {
    let quiet = program.stdin(Stdio::null()).stderr(Stdio::null());
    let mut running = quiet.stdout(Stdio::piped()).spawn().ok()?;
    let gives_up = Instant::now() + limit;
    while running.try_wait().ok()?.is_none() {
        if Instant::now() >= gives_up {
            running.kill().ok();
            running.wait().ok();
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut printed = String::new();
    running.stdout.take()?.read_to_string(&mut printed).ok()?;
    Some(printed)
}

/// The kind of machine this is. The kernel says whether it's a virtual one,
/// and the model says if it's VMware's or Parallels'.
pub(crate) fn virtualization(_dmi: &Dmi) -> Virtualization {
    let model = text(c"hw.model");
    let guest = number(c"kern.hv_vmm_present").is_some_and(|present| present != 0);
    Virtualization {
        kind: kind(model.as_deref(), guest).to_string(),
        hypervisors: None,
    }
}

/// The kind of machine with this model. `guest` is whether the kernel says
/// it's a virtual one, which an old kernel doesn't say.
fn kind(model: Option<&str>, guest: bool) -> &'static str {
    let model = model.unwrap_or_default();
    if model.starts_with("VMware") {
        "vmware"
    } else if model.starts_with("Parallels") {
        "parallels"
    } else if guest {
        // Such as one of Apple's own, which facter takes for a physical Mac.
        GENERIC
    } else {
        PHYSICAL
    }
}

/// The interface the system would leave by to reach an address.
pub(crate) fn route_interface(target: IpAddr) -> Option<String> {
    let layout = Layout {
        header: size_of::<libc::rt_msghdr>(),
        version: libc::RTM_VERSION as u8,
        alignment: size_of::<u32>(),
    };
    crate::route_socket::interface_to(target, &layout)
}

/// The IPv6 privacy addresses, which the kernel calls temporary.
pub(crate) fn privacy_addresses(interfaces: &[Listed<'_>]) -> BTreeSet<Ipv6Addr> {
    crate::privacy_addresses::among(interfaces)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mac_is_physical_unless_something_says_otherwise() {
        assert_eq!(kind(Some("Mac16,8"), false), PHYSICAL);
        assert_eq!(kind(None, false), PHYSICAL);
    }

    #[test]
    fn a_virtual_mac_is_known_by_its_model_where_that_says() {
        assert_eq!(kind(Some("VMware7,1"), true), "vmware");
        assert_eq!(kind(Some("Parallels19,1"), true), "parallels");
        // An old kernel doesn't say it's a guest, and the model still does.
        assert_eq!(kind(Some("VMware7,1"), false), "vmware");
    }

    #[test]
    fn a_virtual_mac_of_no_known_kind_is_still_virtual() {
        assert_eq!(kind(Some("VirtualMac2,1"), true), GENERIC);
        // VirtualBox gives its guests the model of a real Mac.
        assert_eq!(kind(Some("MacBookPro11,3"), true), GENERIC);
        assert_eq!(kind(None, true), GENERIC);
    }

    #[test]
    fn this_macs_kind_agrees_with_its_kernel() {
        // An old kernel doesn't say, and then there's nothing to agree with.
        let Some(present) = number(c"kern.hv_vmm_present") else {
            return;
        };
        let kind = virtualization(&Dmi::default()).kind;
        assert_eq!(kind != PHYSICAL, present != 0, "{kind}");
    }

    #[test]
    fn how_full_a_mount_is_is_out_of_everything_it_holds() {
        let space = how_full(1000, 400, 300);
        assert_eq!(space.used_bytes, 700);
        assert_eq!(space.capacity, "70.00%");
    }

    #[test]
    fn the_filesystems_are_the_kinds_that_are_mounted() {
        let mounted = |filesystem: &str| ListedMount {
            path: "/".to_string(),
            device: "device".to_string(),
            filesystem: filesystem.to_string(),
            flags: 0,
            space: how_full(1000, 400, 300),
        };
        let mounts = ["devfs", "apfs", "apfs", "autofs"].map(mounted);
        assert_eq!(kinds(&mounts).as_deref(), Some("apfs,autofs,devfs"));
        assert_eq!(kinds(&[]), None);

        // This one's own, which has its system on one.
        let filesystems = self::mounts().filesystems.unwrap();
        assert!(
            filesystems.split(',').any(|kind| kind == "apfs"),
            "{filesystems}"
        );
    }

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
        assert_eq!(dhcp_server("lo0"), None);
        assert_eq!(dhcp_server("no-such-interface"), None);
    }

    #[test]
    fn a_program_that_does_not_answer_in_time_is_stopped() {
        let mut sleeps = Command::new("/bin/sleep");
        sleeps.arg("600");
        let began = Instant::now();
        assert_eq!(printed_within(sleeps, Duration::from_millis(50)), None);
        // Nowhere near as long as it meant to sleep.
        assert!(began.elapsed() < Duration::from_secs(60));

        let mut echoes = Command::new("/bin/echo");
        echoes.arg("10.0.0.1");
        let printed = printed_within(echoes, Duration::from_secs(60));
        assert_eq!(printed.as_deref(), Some("10.0.0.1\n"));
    }

    #[test]
    fn the_kernel_says_which_interface_leads_to_the_host_itself() {
        assert_eq!(
            route_interface(IpAddr::V4(Ipv4Addr::LOCALHOST)).as_deref(),
            Some("lo0")
        );
        assert_eq!(
            route_interface(IpAddr::V6(Ipv6Addr::LOCALHOST)).as_deref(),
            Some("lo0")
        );
    }
}
