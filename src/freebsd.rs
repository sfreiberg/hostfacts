//! FreeBSD.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv6Addr};

use sysinfo::System;

use crate::Virtualization::{self, *};
use crate::bsd_mounts::bit;
use crate::mountpoints::Mounts;
use crate::networking::Listed;
use crate::os::Os;
use crate::route_socket::Layout;
use crate::sysctl::text;
use crate::sysctl_number::number;
use crate::unix::Topology;
use crate::virtualization::Machine;
use crate::{Dmi, Processors};

pub(crate) use crate::bsd::dhcp_servers;
pub(crate) use crate::unix::{AI_CANONNAME, kernel_release, load_averages, services, uptime};

pub(crate) const KERNEL: &str = "FreeBSD";

/// What's set on FreeBSD's mounts, as facter words each.
fn mount_options() -> Vec<(u64, &'static str)> {
    vec![
        (bit(libc::MNT_RDONLY), "read-only"),
        (bit(libc::MNT_SYNCHRONOUS), "synchronous"),
        (bit(libc::MNT_NOEXEC), "noexec"),
        (bit(libc::MNT_NOSUID), "nosuid"),
        (bit(libc::MNT_NFS4ACLS), "nfsv4acls"),
        (bit(libc::MNT_UNION), "union"),
        (bit(libc::MNT_ASYNC), "asynchronous"),
        (bit(libc::MNT_EXPORTED), "exported"),
        (bit(libc::MNT_LOCAL), "local"),
        (bit(libc::MNT_USER), "user"),
        (bit(libc::MNT_QUOTA), "quotas"),
        (bit(libc::MNT_ROOTFS), "rootfs"),
        (bit(libc::MNT_NOATIME), "noatime"),
        (bit(libc::MNT_SOFTDEP), "soft-updates"),
        (bit(libc::MNT_IGNORE), "ignore"),
        (bit(libc::MNT_GJOURNAL), "gjournal"),
        (bit(libc::MNT_MULTILABEL), "multilabel"),
        (bit(libc::MNT_ACLS), "acls"),
        (bit(libc::MNT_AUTOMOUNTED), "automounted"),
        (bit(libc::MNT_VERIFIED), "verified"),
        (bit(libc::MNT_UNTRUSTED), "untrusted"),
    ]
}

/// What's mounted.
pub(crate) fn mounts() -> Mounts {
    let listed = crate::fsstat::listed(crate::mount_rules::how_full);
    crate::bsd::mounts(listed, &mount_options())
}

pub(crate) fn os() -> Os {
    crate::bsd::os(KERNEL, kernel_release().as_deref())
}

/// The kernel says how many threads each core has. It only says how many
/// processors are fitted as it starts, so that and the cores of each are left out.
pub(crate) fn processors(system: &System) -> Processors {
    let threads = number(c"kern.smp.threads_per_core");
    let topology = Topology {
        threads: threads.filter(|threads| *threads > 0),
        ..Topology::default()
    };
    crate::unix::processors(system, topology)
}

/// The kind of machine this is, which the kernel says: whether it's in a
/// jail, and what it's a guest of.
pub(crate) fn virtualization(_dmi: &Dmi) -> Machine {
    let jailed = number(c"security.jail.jailed").is_some_and(|jailed| jailed != 0);
    Machine {
        kind: kind(jailed, text(c"kern.vm_guest").as_deref()),
        inside: None,
    }
}

/// The kind of machine the kernel describes. One it has a name for that
/// isn't known here is still a virtual machine of some kind.
///
/// Xen's first domain isn't told from its others, as the kernel calls them
/// the same.
fn kind(jailed: bool, guest: Option<&str>) -> Virtualization {
    if jailed {
        return Jail;
    }
    match guest {
        None | Some("none") => Physical,
        Some("hv") => HyperV,
        Some("vbox") => VirtualBox,
        Some("xen") => XenGuest,
        Some("kvm") => Kvm,
        Some("vmware") => Vmware,
        Some("bhyve") => Bhyve,
        Some("parallels") => Parallels,
        Some("nvmm") => Nvmm,
        Some(_) => Generic,
    }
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
    fn the_kind_of_machine_is_named_as_facter_names_it() {
        assert_eq!(kind(false, Some("none")), Physical);
        assert_eq!(kind(false, None), Physical);
        assert_eq!(kind(false, Some("hv")), HyperV);
        assert_eq!(kind(false, Some("vbox")), VirtualBox);
        assert_eq!(kind(false, Some("xen")), XenGuest);
        assert_eq!(kind(false, Some("kvm")), Kvm);
        assert_eq!(kind(false, Some("bhyve")), Bhyve);
        assert_eq!(kind(false, Some("generic")), Generic);
        // One the kernel has a name for that isn't known here.
        assert_eq!(kind(false, Some("something-new")), Generic);
        // A jail is a jail, whatever the machine it's on.
        assert_eq!(kind(true, Some("kvm")), Jail);
        assert_eq!(kind(true, Some("none")), Jail);
    }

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
