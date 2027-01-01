//! FreeBSD.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv6Addr};

use sysinfo::System;

use crate::mount_table::Options;
use crate::networking::Listed;
use crate::os::Os;
use crate::route_socket::Layout;
use crate::unix::Topology;
use crate::{Mountpoint, Processors};

pub(crate) use crate::bsd::{dhcp_servers, filesystems};
pub(crate) use crate::unix::{AI_CANONNAME, kernel_release, services};

pub(crate) const KERNEL: &str = "FreeBSD";

/// What's set on FreeBSD's mounts, as facter words each.
const MOUNT_OPTIONS: &Options = &[
    (libc::MNT_RDONLY as u64, "read-only"),
    (libc::MNT_SYNCHRONOUS as u64, "synchronous"),
    (libc::MNT_NOEXEC as u64, "noexec"),
    (libc::MNT_NOSUID as u64, "nosuid"),
    (libc::MNT_NFS4ACLS as u64, "nfsv4acls"),
    (libc::MNT_UNION as u64, "union"),
    (libc::MNT_ASYNC as u64, "asynchronous"),
    (libc::MNT_EXPORTED as u64, "exported"),
    (libc::MNT_LOCAL, "local"),
    (libc::MNT_USER, "user"),
    (libc::MNT_QUOTA, "quotas"),
    (libc::MNT_ROOTFS, "rootfs"),
    (libc::MNT_NOATIME as u64, "noatime"),
    (libc::MNT_SOFTDEP as u64, "soft-updates"),
    (libc::MNT_IGNORE, "ignore"),
    (libc::MNT_GJOURNAL as u64, "gjournal"),
    (libc::MNT_MULTILABEL as u64, "multilabel"),
    (libc::MNT_ACLS as u64, "acls"),
    (libc::MNT_AUTOMOUNTED, "automounted"),
    (libc::MNT_VERIFIED, "verified"),
    (libc::MNT_UNTRUSTED, "untrusted"),
];

/// What's mounted, by path, or why it couldn't be listed.
pub(crate) fn mountpoints() -> Option<Result<BTreeMap<String, Mountpoint>, String>> {
    let listed = crate::fsstat::listed(crate::bsd::how_full);
    Some(listed.map(|listed| crate::bsd::mountpoints(listed, MOUNT_OPTIONS)))
}

pub(crate) fn os() -> Os {
    crate::bsd::os(KERNEL, kernel_release().as_deref())
}

/// The kernel says how many threads each core has. It only says how many
/// processors are fitted as it starts, so that and the cores of each are left out.
pub(crate) fn processors(system: &System) -> Processors {
    let threads = crate::sysctl::number(c"kern.smp.threads_per_core");
    let topology = Topology {
        threads: threads.filter(|threads| *threads > 0),
        ..Topology::default()
    };
    crate::unix::processors(system, topology)
}

/// The interface the system would leave by to reach an address.
pub(crate) fn route_interface(target: IpAddr) -> Option<String> {
    // Seven numbers, then one the size of a pointer, then fourteen more of
    // those about the route.
    let numbers = size_of::<libc::c_ulong>();
    let layout = Layout {
        header: 32 + 15 * numbers,
        version: libc::RTM_VERSION as u8,
        alignment: numbers,
    };
    crate::route_socket::interface_to(target, &layout)
}

/// The IPv6 privacy addresses, which the kernel calls temporary.
pub(crate) fn privacy_addresses(interfaces: &[Listed<'_>]) -> BTreeSet<Ipv6Addr> {
    crate::privacy_addresses::among(interfaces)
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;

    #[test]
    fn the_kernel_says_which_interface_leads_to_the_host_itself() {
        let loopback = route_interface(IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_eq!(loopback.as_deref(), Some("lo0"));
        let loopback = route_interface(IpAddr::V6(Ipv6Addr::LOCALHOST));
        assert_eq!(loopback.as_deref(), Some("lo0"));
    }

    #[test]
    fn the_release_is_the_kernels_with_its_branch() {
        let os = crate::bsd::os(KERNEL, Some("14.1-RELEASE"));
        let release = os.release.unwrap();
        assert_eq!(release.full, "14.1-RELEASE");
        assert_eq!(
            (release.major.as_str(), release.minor.as_deref()),
            ("14", Some("1"))
        );
    }

    #[test]
    fn each_core_has_at_least_one_thread() {
        let mut system = System::new().unwrap();
        system.refresh_cpu_list(sysinfo::CpuRefreshKind::nothing());
        assert!(processors(&system).threads.unwrap() >= 1);
    }
}
