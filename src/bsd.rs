//! What FreeBSD and NetBSD answer the same way.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;

use crate::leases::{Folders, Kept};
use crate::mount_table::{self, Listed, Options};
use crate::os::Os;
use crate::unlisted_mounts::unlisted;
use crate::{Mountpoint, Space, mounts};

/// The system's release is its kernel's, such as `14.1-RELEASE` or `10.0`.
pub(crate) fn os(kernel: &str, kernelrelease: Option<&str>) -> Os {
    Os {
        name: kernel.to_string(),
        family: kernel.to_string(),
        release: kernelrelease.and_then(crate::unix::release),
        architecture: Some(crate::unix::architecture()),
        distro: None,
        macosx: None,
        windows: None,
    }
}

/// The mounts to list, by path, from those the kernel lists. facter reads
/// these as it reads Linux's, so the kernel's own are left out.
pub(crate) fn mountpoints(listed: Vec<Listed>, options: &Options) -> BTreeMap<String, Mountpoint> {
    let kept = listed
        .into_iter()
        .filter(|mount| !unlisted(&mount.path, &mount.filesystem));
    mount_table::mountpoints(kept, options)
}

/// How full a mount is, as facter works it out here and on Linux: what's used
/// is all that isn't free, out of that and what whoever isn't root could use.
pub(crate) fn how_full(size: u64, free: u64, available: u64) -> Space {
    let used = size.saturating_sub(free);
    mounts::space(size, available, used, used.saturating_add(available))
}

/// Neither says which filesystems it can mount, as in facter.
pub(crate) fn filesystems() -> Option<String> {
    None
}

/// Finds the DHCP server an interface's address came from, from the leases
/// `dhclient` or `dhcpcd` keeps, which are read once, here.
pub(crate) fn dhcp_servers() -> impl Fn(&str, &[Ipv4Addr]) -> Option<Ipv4Addr> {
    let kept = Kept::read(&Folders {
        dhclient: &["/var/db/"],
        dhcpcd: &["/var/db/dhcpcd/"],
    });
    move |interface, addresses| kept.server(interface, addresses)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mounts_are_read_as_facter_reads_them() {
        let listed = |path: &str, filesystem: &str| Listed {
            path: path.to_string(),
            device: "device".to_string(),
            filesystem: filesystem.to_string(),
            flags: 0x1,
            space: how_full(1000, 400, 300),
        };
        let kernels = vec![listed("/", "ufs"), listed("/proc", "procfs")];
        let mountpoints = mountpoints(kernels, &[(0x1, "read-only")]);
        assert_eq!(mountpoints.len(), 1);
        let root = &mountpoints["/"];
        assert_eq!(root.options, ["read-only"]);
        let space = root.space.as_ref().unwrap();
        assert_eq!((space.size_bytes, space.available_bytes), (1000, 300));
        assert_eq!(space.used_bytes, 600);
        assert_eq!(space.capacity, "66.67%");
    }

    #[test]
    fn an_interface_that_is_not_there_has_no_dhcp_server() {
        let given = [Ipv4Addr::new(10, 0, 0, 5)];
        assert_eq!(dhcp_servers()("no-such-interface", &given), None);
    }
}
