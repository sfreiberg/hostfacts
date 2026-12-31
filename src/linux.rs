//! Linux, which says what distribution it is in its `os-release` file.

use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv6Addr;

use sysinfo::System;

use crate::Processors;
use crate::networking::Listed;
use crate::os::{Distro, Os, Release};
use crate::unix::Topology;

pub(crate) use crate::unix::{AI_CANONNAME, kernel_release, services};

pub(crate) const KERNEL: &str = "Linux";

pub(crate) fn os(_kernelrelease: Option<&str>) -> Os {
    let described = ["/etc/os-release", "/usr/lib/os-release"]
        .iter()
        .find_map(|path| std::fs::read_to_string(path).ok())
        .unwrap_or_default();
    linux(&described, Some(crate::unix::architecture()))
}

pub(crate) fn processors(system: &System) -> Processors {
    crate::unix::processors(system, topology())
}

/// Each processor the system schedules on says which socket it's in and which
/// others share its core, which is where `lscpu` reads them from too.
fn topology() -> Topology {
    let Ok(entries) = std::fs::read_dir("/sys/devices/system/cpu") else {
        return Topology::default();
    };
    let placed: Vec<(String, String)> = entries
        .filter_map(|entry| {
            let topology = entry.ok()?.path().join("topology");
            let read = |name: &str| std::fs::read_to_string(topology.join(name)).ok();
            let socket = read("physical_package_id")?;
            // Older kernels have the second name for the same list.
            let core = read("core_cpus_list").or_else(|| read("thread_siblings_list"))?;
            Some((socket.trim().to_string(), core.trim().to_string()))
        })
        .collect();
    counted(&placed)
}

/// Sockets, the cores of each and the threads of each core, from the socket every
/// processor is in and the list of processors sharing its core. The list tells
/// cores apart where their numbers don't, as on boards whose numbering starts
/// again for each kind of core. Where cores or sockets differ, as on a processor
/// that mixes kinds of core, it's the most any has, as `lscpu` says.
fn counted(placed: &[(String, String)]) -> Topology {
    let mut threads: BTreeMap<&(String, String), usize> = BTreeMap::new();
    for core in placed {
        *threads.entry(core).or_default() += 1;
    }
    let mut cores: BTreeMap<&String, usize> = BTreeMap::new();
    for (socket, _) in threads.keys() {
        *cores.entry(socket).or_default() += 1;
    }
    Topology {
        physicalcount: (!cores.is_empty()).then_some(cores.len()),
        cores: cores.values().max().copied(),
        threads: threads.values().max().copied(),
    }
}

/// The IPv6 privacy addresses, which the kernel calls temporary. They're made up
/// and replaced about daily, so they say nothing lasting of a host.
pub(crate) fn privacy_addresses(_interfaces: &[Listed<'_>]) -> BTreeSet<Ipv6Addr> {
    let listed = std::fs::read_to_string("/proc/net/if_inet6").unwrap_or_default();
    privacy_addresses_in(&listed)
}

/// The kernel lists each address as 32 hex digits, then the interface's number,
/// the prefix's length, the scope, the flags and the interface's name.
fn privacy_addresses_in(listed: &str) -> BTreeSet<Ipv6Addr> {
    /// `IFA_F_TEMPORARY`.
    const TEMPORARY: u32 = 0x01;
    listed
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let address = u128::from_str_radix(fields.next()?, 16).ok()?;
            let flags = u32::from_str_radix(fields.nth(3)?, 16).ok()?;
            (flags & TEMPORARY != 0).then(|| Ipv6Addr::from(address))
        })
        .collect()
}

/// Ubuntu's `24.04` is one number, as facter has it.
fn whole(full: &str) -> Release {
    Release {
        full: full.to_string(),
        major: full.to_string(),
        minor: None,
    }
}

/// A Linux system from what its `os-release` file says.
fn linux(os_release: &str, architecture: Option<String>) -> Os {
    let field = |wanted: &str| {
        os_release.lines().find_map(|line| {
            let (name, value) = line.trim().split_once('=')?;
            let value = value.trim().trim_matches(['"', '\'']);
            (name == wanted && !value.is_empty()).then(|| value.to_string())
        })
    };
    let id = field("ID");
    let name = field("NAME").map(|name| distribution_name(&name));
    let like = field("ID_LIKE").or_else(|| id.clone());
    let family = like.and_then(|like| family_of(&like)).or_else(|| {
        // One that's in no family is its own.
        id.as_deref().map(capitalized)
    });
    let ubuntu = id.as_deref() == Some("ubuntu");
    let version = field("VERSION_ID");
    let release = version.clone().and_then(|version| {
        if ubuntu {
            Some(whole(&version))
        } else {
            crate::unix::release(&version)
        }
    });
    let distro = Distro {
        id: name.clone(),
        release: version.as_deref().and_then(crate::unix::release),
        description: field("PRETTY_NAME"),
        codename: field("VERSION_CODENAME"),
    };
    Os {
        name: name.unwrap_or_else(|| "Linux".to_string()),
        family: family.unwrap_or_else(|| "Linux".to_string()),
        release,
        architecture,
        distro: Some(distro),
        macosx: None,
        windows: None,
    }
}

/// A distribution's name as facter shortens it: `Debian` of `Debian GNU/Linux`,
/// and `RedHat` of `Red Hat Enterprise Linux`.
fn distribution_name(name: &str) -> String {
    let lower = name.to_lowercase();
    let words: Vec<&str> = name.split_whitespace().collect();
    let first = |count: usize| words.iter().take(count).copied().collect::<String>();
    if lower.starts_with("sles") {
        "SLES".to_string()
    } else if lower.starts_with("arch")
        || lower.starts_with("manjaro")
        || lower.starts_with("linux ")
    {
        // `Linuxmint` of `Linux Mint`, as the first word alone says nothing.
        capitalized(&first(2))
    } else if lower.starts_with("red") || lower.starts_with("oracle") {
        first(2)
    } else if lower.ends_with("azure linux") {
        words.iter().skip(1).take(2).copied().collect()
    } else if lower.ends_with("mariner") {
        words.last().copied().unwrap_or(name).to_string()
    } else if lower.starts_with("virtuozzo") {
        format!("{}Linux", first(1))
    } else {
        first(1)
    }
}

/// The families facter knows, and the distributions in each. The first that's
/// named anywhere in what a system says it's like is its family.
const FAMILIES: [(&str, &[&str]); 6] = [
    (
        "RedHat",
        &[
            "redhat",
            "rhel",
            "fedora",
            "centos",
            "scientific",
            "ascendos",
            "cloudlinux",
            "psbm",
            "oraclelinux",
            "ovs",
            "oel",
            "amazon",
            "xenserver",
            "xcp-ng",
            "virtuozzo",
            "photon",
            "mariner",
            "azurelinux",
        ],
    ),
    (
        "Debian",
        &["debian", "ubuntu", "huaweios", "linuxmint", "devuan", "kde"],
    ),
    ("Suse", &["sles", "sled", "suse"]),
    ("Gentoo", &["gentoo"]),
    ("Archlinux", &["arch", "manjaro"]),
    ("Mandrake", &["mandrake", "mandriva", "mageia"]),
];

fn family_of(like: &str) -> Option<String> {
    let like = like.to_lowercase();
    FAMILIES
        .iter()
        .find(|(_, members)| members.iter().any(|member| like.contains(member)))
        .map(|(family, _)| (*family).to_string())
}

fn capitalized(word: &str) -> String {
    let mut letters = word.chars();
    match letters.next() {
        Some(first) => first
            .to_uppercase()
            .chain(letters.flat_map(char::to_lowercase))
            .collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(full: &str, major: &str, minor: Option<&str>) -> Option<Release> {
        Some(Release {
            full: full.to_string(),
            major: major.to_string(),
            minor: minor.map(String::from),
        })
    }

    #[test]
    fn ubuntu_is_in_debians_family() {
        let os = linux(
            "PRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\nNAME=\"Ubuntu\"\nVERSION_ID=\"24.04\"\n\
             VERSION_CODENAME=noble\nID=ubuntu\nID_LIKE=debian\n",
            Some("x86_64".to_string()),
        );

        assert_eq!(os.name, "Ubuntu");
        assert_eq!(os.family, "Debian");
        assert_eq!(os.release, release("24.04", "24.04", None));
        let distro = os.distro.unwrap();
        assert_eq!(distro.description.as_deref(), Some("Ubuntu 24.04.1 LTS"));
        assert_eq!(distro.codename.as_deref(), Some("noble"));
        assert_eq!(distro.id.as_deref(), Some("Ubuntu"));
        assert_eq!(distro.release, release("24.04", "24", Some("04")));
    }

    fn placed(processors: &[(&str, &str)]) -> Vec<(String, String)> {
        let owned = |(socket, core): &(&str, &str)| ((*socket).to_string(), (*core).to_string());
        processors.iter().map(owned).collect()
    }

    #[test]
    fn sockets_cores_and_threads_are_counted_from_where_each_processor_is() {
        // Two sockets of two cores, each with two threads.
        let two_sockets = placed(&[
            ("0", "0,4"),
            ("0", "0,4"),
            ("0", "1,5"),
            ("0", "1,5"),
            ("1", "2,6"),
            ("1", "2,6"),
            ("1", "3,7"),
            ("1", "3,7"),
        ]);
        let topology = counted(&two_sockets);
        assert_eq!(topology.physicalcount, Some(2));
        assert_eq!(topology.cores, Some(2));
        assert_eq!(topology.threads, Some(2));

        // A small virtual host: one socket, four cores, no second threads.
        let small = placed(&[("0", "0"), ("0", "1"), ("0", "2"), ("0", "3")]);
        let topology = counted(&small);
        assert_eq!(
            (topology.physicalcount, topology.cores, topology.threads),
            (Some(1), Some(4), Some(1))
        );

        // Two cores with two threads and two with one, as mixed processors have.
        let mixed = placed(&[
            ("0", "0-1"),
            ("0", "0-1"),
            ("0", "2-3"),
            ("0", "2-3"),
            ("0", "4"),
            ("0", "5"),
        ]);
        let topology = counted(&mixed);
        assert_eq!(
            (topology.physicalcount, topology.cores, topology.threads),
            (Some(1), Some(4), Some(2))
        );

        // Eight cores of two kinds, each kind numbered from nought, so only the
        // lists tell them apart.
        let two_kinds = placed(&[
            ("0", "0"),
            ("0", "1"),
            ("0", "2"),
            ("0", "3"),
            ("0", "4"),
            ("0", "5"),
            ("0", "6"),
            ("0", "7"),
        ]);
        let topology = counted(&two_kinds);
        assert_eq!(
            (topology.physicalcount, topology.cores, topology.threads),
            (Some(1), Some(8), Some(1))
        );

        assert_eq!(counted(&[]), Topology::default());
    }

    #[test]
    fn privacy_addresses_are_the_ones_flagged_temporary() {
        let listed = "\
            fe800000000000000a0027fffe123456 02 40 20 80     eth0\n\
            20010db8000000000a0027fffe123456 02 40 00 00     eth0\n\
            20010db8000000001c2d3e4f5a6b7c8d 02 40 00 01     eth0\n\
            00000000000000000000000000000001 01 80 10 80       lo\n";
        let expected: Ipv6Addr = "2001:db8::1c2d:3e4f:5a6b:7c8d".parse().unwrap();
        assert_eq!(privacy_addresses_in(listed), BTreeSet::from([expected]));
        assert!(privacy_addresses_in("").is_empty());
        assert!(privacy_addresses_in("not what the kernel writes\n").is_empty());
    }

    #[test]
    fn a_name_that_starts_with_linux_keeps_its_second_word() {
        let mint = linux(
            "NAME=\"Linux Mint\"\nID=linuxmint\nID_LIKE=\"ubuntu debian\"\nVERSION_ID=\"22\"\n",
            None,
        );
        assert_eq!(
            (mint.name.as_str(), mint.family.as_str()),
            ("Linuxmint", "Debian")
        );
    }

    #[test]
    fn each_distribution_is_named_and_put_in_its_family() {
        let of = |text: &str| {
            let os = linux(text, None);
            (os.name, os.family, os.release.map(|release| release.major))
        };
        let all = |name: &str, family: &str, major: &str| {
            (
                name.to_string(),
                family.to_string(),
                Some(major.to_string()),
            )
        };

        assert_eq!(
            of("NAME=\"Debian GNU/Linux\"\nVERSION_ID=\"12\"\nID=debian\n"),
            all("Debian", "Debian", "12")
        );
        assert_eq!(
            of(
                "NAME=\"Red Hat Enterprise Linux\"\nVERSION_ID=\"9.4\"\nID=\"rhel\"\nID_LIKE=\"fedora\"\n"
            ),
            all("RedHat", "RedHat", "9")
        );
        assert_eq!(
            of(
                "NAME=\"Rocky Linux\"\nVERSION_ID=\"9.4\"\nID=\"rocky\"\nID_LIKE=\"rhel centos fedora\"\n"
            ),
            all("Rocky", "RedHat", "9")
        );
        assert_eq!(
            of(
                "NAME=\"openSUSE Leap\"\nVERSION_ID=\"15.6\"\nID=\"opensuse-leap\"\nID_LIKE=\"suse opensuse\"\n"
            ),
            all("openSUSE", "Suse", "15")
        );
        // In no family facter knows, so its own.
        assert_eq!(
            of("NAME=\"Alpine Linux\"\nID=alpine\nVERSION_ID=3.20.3\n"),
            all("Alpine", "Alpine", "3")
        );
        // Arch has no version at all.
        let arch = linux("NAME=\"Arch Linux\"\nID=arch\n", None);
        assert_eq!(
            (arch.name.as_str(), arch.family.as_str()),
            ("Archlinux", "Archlinux")
        );
        assert_eq!(arch.release, None);
    }

    #[test]
    fn a_system_that_does_not_say_is_only_linux() {
        let os = linux("", None);
        assert_eq!((os.name.as_str(), os.family.as_str()), ("Linux", "Linux"));
        assert_eq!(os.release, None);
    }
}
