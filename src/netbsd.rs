//! NetBSD.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv6Addr};

use sysinfo::System;

use crate::bsd_mounts::{self, Listed as ListedMount, bit, text};
use crate::mountpoints::Mounts;
use crate::networking::Listed;
use crate::os::Os;
use crate::route_socket::Layout;
use crate::sysctl;
use crate::unix::GENERIC;
use crate::unix::{Topology, unsigned};
use crate::virtualization::{PHYSICAL, Virtualization};
use crate::{Dmi, Processors};

pub(crate) use crate::bsd::dhcp_servers;
pub(crate) use crate::unix::{AI_CANONNAME, kernel_release, services};

pub(crate) const KERNEL: &str = "NetBSD";

/// The bit set on the root's mount, which `libc` has no name for.
const ROOTFS: u64 = 0x4000;

/// What's set on NetBSD's mounts, worded as facter words them for the BSDs.
fn mount_options() -> Vec<(u64, &'static str)> {
    vec![
        (bit(libc::MNT_RDONLY), "read-only"),
        (bit(libc::MNT_SYNCHRONOUS), "synchronous"),
        (bit(libc::MNT_NOEXEC), "noexec"),
        (bit(libc::MNT_NOSUID), "nosuid"),
        (bit(libc::MNT_UNION), "union"),
        (bit(libc::MNT_ASYNC), "asynchronous"),
        (bit(libc::MNT_EXPORTED), "exported"),
        (bit(libc::MNT_LOCAL), "local"),
        (bit(libc::MNT_QUOTA), "quotas"),
        (ROOTFS, "rootfs"),
        (bit(libc::MNT_NOATIME), "noatime"),
    ]
}

/// What's mounted.
pub(crate) fn mounts() -> Mounts {
    crate::bsd::mounts(listed_mounts(), &mount_options())
}

/// Every mount the kernel lists, or why it wouldn't list them. It's asked for
/// what it already knows of each, so a share whose server is gone isn't waited
/// for.
fn listed_mounts() -> Result<Vec<ListedMount>, String> {
    // SAFETY: it writes whole mounts where it's told to, and no more of them
    // than there's room for.
    let mounts = unsafe {
        bsd_mounts::asked(|mounts: *mut libc::statvfs, room| {
            libc::getvfsstat(mounts, room, libc::MNT_NOWAIT)
        })
    }?;

    let described = mounts.into_iter().map(|mount| {
        let bytes = |blocks: u64| blocks.saturating_mul(unsigned(mount.f_frsize));
        ListedMount {
            path: text(&mount.f_mntonname),
            device: text(&mount.f_mntfromname),
            filesystem: text(&mount.f_fstypename),
            flags: unsigned(mount.f_flag),
            space: crate::mount_rules::how_full(
                bytes(unsigned(mount.f_blocks)),
                bytes(unsigned(mount.f_bfree)),
                bytes(unsigned(mount.f_bavail)),
            ),
        }
    });
    Ok(described.collect())
}

pub(crate) fn os() -> Os {
    crate::bsd::os(KERNEL, kernel_release().as_deref())
}

/// The kernel knows which socket and core each processor is in, and doesn't say.
pub(crate) fn processors(system: &System) -> Processors {
    crate::unix::processors(system, Topology::default())
}

/// The kind of machine this is. The kernel says what it's a guest of on the
/// processors it can tell with, and elsewhere it's taken for a physical one.
pub(crate) fn virtualization(_dmi: &Dmi) -> Virtualization {
    Virtualization {
        kind: kind(sysctl::text(c"machdep.hypervisor").as_deref()).to_string(),
        hypervisors: None,
    }
}

/// What the kernel calls a hypervisor, named as facter names it. facter
/// doesn't run on NetBSD, so these are its names from other systems.
///
/// Xen's first domain isn't told from its others, as the kernel calls them
/// the same.
fn kind(hypervisor: Option<&str>) -> &'static str {
    match hypervisor {
        None | Some("none") => PHYSICAL,
        Some("KVM") => "kvm",
        Some("VMware") => "vmware",
        Some("VirtualBox") => "virtualbox",
        Some("Hyper-V") => "hyperv",
        Some("XenPV" | "XenPVH") => "xenu",
        Some("XenHVM" | "XenPVHVM") => "xenhvm",
        Some("NVMM") => "nvmm",
        // One the kernel can't put a name to, or that's new since this was.
        Some(_) => GENERIC,
    }
}

/// The interface the system would leave by to reach an address.
pub(crate) fn route_interface(target: IpAddr) -> Option<String> {
    // Nine numbers, padded to eight bytes, then ten of eight bytes about the
    // route.
    let layout = Layout {
        header: 40 + 10 * 8,
        version: libc::RTM_VERSION as u8,
        alignment: 8,
    };
    crate::route_socket::interface_to(target, &layout)
}

/// Which addresses are privacy addresses isn't read yet, so an interface can be
/// known by one.
pub(crate) fn privacy_addresses(_interfaces: &[Listed<'_>]) -> BTreeSet<Ipv6Addr> {
    BTreeSet::new()
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;

    #[test]
    fn the_kind_of_machine_is_named_as_facter_names_it() {
        assert_eq!(kind(Some("none")), PHYSICAL);
        // A processor the kernel can't tell with.
        assert_eq!(kind(None), PHYSICAL);
        assert_eq!(kind(Some("KVM")), "kvm");
        assert_eq!(kind(Some("VMware")), "vmware");
        assert_eq!(kind(Some("VirtualBox")), "virtualbox");
        assert_eq!(kind(Some("Hyper-V")), "hyperv");
        assert_eq!(kind(Some("XenPV")), "xenu");
        assert_eq!(kind(Some("XenPVHVM")), "xenhvm");
        assert_eq!(kind(Some("NVMM")), "nvmm");
        assert_eq!(kind(Some("generic")), GENERIC);
        assert_eq!(kind(Some("GenPVH")), GENERIC);
    }

    #[test]
    fn the_kernel_says_which_interface_leads_to_the_host_itself() {
        let loopback = route_interface(IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_eq!(loopback.as_deref(), Some("lo0"));
        let loopback = route_interface(IpAddr::V6(Ipv6Addr::LOCALHOST));
        assert_eq!(loopback.as_deref(), Some("lo0"));
    }

    #[test]
    fn the_release_is_the_kernels() {
        let release = crate::bsd::os(KERNEL, Some("10.0")).release.unwrap();
        assert_eq!(
            (release.major.as_str(), release.minor.as_deref()),
            ("10", Some("0"))
        );
    }
}
