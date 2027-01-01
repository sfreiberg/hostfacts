//! NetBSD.

use std::collections::{BTreeMap, BTreeSet};
use std::mem::MaybeUninit;
use std::net::{IpAddr, Ipv6Addr};

use sysinfo::System;

use crate::mount_table::{Listed as ListedMount, Options, text};
use crate::networking::Listed;
use crate::os::Os;
use crate::route_socket::Layout;
use crate::unix::{Topology, wide};
use crate::{Mountpoint, Processors};

pub(crate) use crate::bsd::{dhcp_servers, filesystems};
pub(crate) use crate::unix::{AI_CANONNAME, kernel_release, services};

pub(crate) const KERNEL: &str = "NetBSD";

/// The bit set on the root's mount, which `libc` has no name for.
const ROOTFS: u64 = 0x4000;

/// What's set on NetBSD's mounts, worded as facter words them for the BSDs.
const MOUNT_OPTIONS: &Options = &[
    (libc::MNT_RDONLY as u64, "read-only"),
    (libc::MNT_SYNCHRONOUS as u64, "synchronous"),
    (libc::MNT_NOEXEC as u64, "noexec"),
    (libc::MNT_NOSUID as u64, "nosuid"),
    (libc::MNT_UNION as u64, "union"),
    (libc::MNT_ASYNC as u64, "asynchronous"),
    (libc::MNT_EXPORTED as u64, "exported"),
    (libc::MNT_LOCAL as u64, "local"),
    (libc::MNT_QUOTA as u64, "quotas"),
    (ROOTFS, "rootfs"),
    (libc::MNT_NOATIME as u64, "noatime"),
];

/// What's mounted, by path, or why it couldn't be listed.
pub(crate) fn mountpoints() -> Option<Result<BTreeMap<String, Mountpoint>, String>> {
    let listed = listed_mounts();
    Some(listed.map(|listed| crate::bsd::mountpoints(listed, MOUNT_OPTIONS)))
}

/// Every mount the kernel lists, or why it wouldn't list them. It's asked for
/// what it already knows of each, so a share whose server is gone isn't waited
/// for.
fn listed_mounts() -> Result<Vec<ListedMount>, String> {
    let failed = || std::io::Error::last_os_error().to_string();
    // SAFETY: with nowhere to write them, it only says how many there are.
    let count = unsafe { libc::getvfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    let count = usize::try_from(count).map_err(|_| failed())?;
    // Room for a few more, in case something is mounted meanwhile.
    let mut mounts = Vec::<MaybeUninit<libc::statvfs>>::with_capacity(count + 8);
    let room = mounts.capacity() * size_of::<libc::statvfs>();
    // SAFETY: it's told how much room there is, and writes no more than fits.
    let filled = unsafe { libc::getvfsstat(mounts.as_mut_ptr().cast(), room, libc::MNT_NOWAIT) };
    let filled = usize::try_from(filled).map_err(|_| failed())?;
    // SAFETY: it said how many it filled in, which is no more than there's
    // room for.
    unsafe { mounts.set_len(filled.min(mounts.capacity())) };

    let described = mounts.into_iter().map(|mount| {
        // SAFETY: it's one of those the kernel filled in.
        let mount = unsafe { mount.assume_init() };
        let bytes = |blocks: u64| blocks.saturating_mul(wide(mount.f_frsize));
        ListedMount {
            path: text(&mount.f_mntonname),
            device: text(&mount.f_mntfromname),
            filesystem: text(&mount.f_fstypename),
            flags: wide(mount.f_flag),
            space: crate::bsd::how_full(
                bytes(wide(mount.f_blocks)),
                bytes(wide(mount.f_bfree)),
                bytes(wide(mount.f_bavail)),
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
