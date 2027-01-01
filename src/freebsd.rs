//! FreeBSD.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv6Addr};

use sysinfo::System;

use crate::bsd_mounts::bit;
use crate::mountpoints::Mounts;
use crate::networking::Listed;
use crate::os::Os;
use crate::route_socket::Layout;
use crate::sysctl::text;
use crate::sysctl_number::number;
use crate::unix::Topology;
use crate::virtualization::PHYSICAL;
use crate::{Dmi, Processors};

pub(crate) use crate::bsd::dhcp_servers;
pub(crate) use crate::unix::{AI_CANONNAME, kernel_release, services};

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
pub(crate) fn virtualization(_dmi: &Dmi) -> String {
    let jailed = number(c"security.jail.jailed").is_some_and(|jailed| jailed != 0);
    let guest = text(c"kern.vm_guest");
    // Xen's first domain has the device its others are run through.
    let runs_xen = std::path::Path::new("/dev/xen/evtchn").exists();
    kind(jailed, guest.as_deref(), runs_xen)
}

/// The kind of machine the kernel describes, named as facter names it. A kind
/// facter has no other name for keeps the kernel's, such as `bhyve`.
fn kind(jailed: bool, guest: Option<&str>, runs_xen: bool) -> String {
    if jailed {
        return "jail".to_string();
    }
    let named = match guest {
        Some("hv") => "hyperv",
        Some("vbox") => "virtualbox",
        Some("xen") => "xenu",
        None | Some("none") if runs_xen => "xen0",
        None | Some("none") => PHYSICAL,
        Some(other) => other,
    };
    named.to_string()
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
        assert_eq!(kind(false, Some("none"), false), PHYSICAL);
        assert_eq!(kind(false, None, false), PHYSICAL);
        assert_eq!(kind(false, Some("hv"), false), "hyperv");
        assert_eq!(kind(false, Some("vbox"), false), "virtualbox");
        assert_eq!(kind(false, Some("xen"), true), "xenu");
        assert_eq!(kind(false, Some("none"), true), "xen0");
        // The kernel's own name, where facter has no other.
        assert_eq!(kind(false, Some("kvm"), false), "kvm");
        assert_eq!(kind(false, Some("bhyve"), false), "bhyve");
        assert_eq!(kind(false, Some("generic"), false), "generic");
        // A jail is a jail, whatever the machine it's on.
        assert_eq!(kind(true, Some("kvm"), false), "jail");
        assert_eq!(kind(true, Some("none"), false), "jail");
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
