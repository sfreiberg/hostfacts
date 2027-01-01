//! What FreeBSD and NetBSD answer the same way.

use std::net::Ipv4Addr;

use crate::bsd_mounts::{self, Listed, Options};
use crate::leases::{Folders, Kept};
use crate::mount_rules::unlisted;
use crate::mountpoints::Mounts;
use crate::os::Os;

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

/// What's mounted, from the mounts the kernel lists. facter reads these as it
/// reads Linux's, so the kernel's own are left out. Neither system says which
/// filesystems it can mount, as in facter.
pub(crate) fn mounts(listed: Result<Vec<Listed>, String>, options: &Options) -> Mounts {
    let mountpoints = listed.map(|listed| {
        let kept = listed
            .into_iter()
            .filter(|mount| !unlisted(&mount.path, &mount.filesystem));
        bsd_mounts::mountpoints(kept, options)
    });
    Mounts {
        mountpoints: Some(mountpoints),
        filesystems: None,
    }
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
            space: crate::mount_rules::how_full(1000, 400, 300),
        };
        let kernels = vec![listed("/", "ufs"), listed("/proc", "procfs")];
        let mounts = mounts(Ok(kernels), &[(0x1, "read-only")]);
        let mountpoints = mounts.mountpoints.unwrap().unwrap();
        assert_eq!(mountpoints.len(), 1);
        assert_eq!(mountpoints["/"].options, ["read-only"]);
        assert_eq!(mountpoints["/"].space.used_bytes, 600);
        assert_eq!(mounts.filesystems, None);
    }

    #[test]
    fn mounts_that_could_not_be_listed_say_why() {
        let mounts = mounts(Err("not today".to_string()), &[]);
        assert_eq!(mounts.mountpoints, Some(Err("not today".to_string())));
    }

    #[test]
    fn an_interface_that_is_not_there_has_no_dhcp_server() {
        let given = [Ipv4Addr::new(10, 0, 0, 5)];
        assert_eq!(dhcp_servers()("no-such-interface", &given), None);
    }
}
