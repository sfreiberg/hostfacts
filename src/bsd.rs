//! What FreeBSD and NetBSD answer the same way.

use std::net::Ipv4Addr;

use crate::leases::Folders;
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

/// The DHCP server an interface's address came from, from the leases `dhclient`
/// or `dhcpcd` keeps.
pub(crate) fn dhcp_server(interface: &str, _addresses: &[Ipv4Addr]) -> Option<Ipv4Addr> {
    let folders = Folders {
        dhclient: &["/var/db/"],
        dhcpcd: &["/var/db/dhcpcd/"],
    };
    crate::leases::server(interface, &folders)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_interface_that_is_not_there_has_no_dhcp_server() {
        assert_eq!(dhcp_server("no-such-interface", &[]), None);
    }
}
