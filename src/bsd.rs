//! What FreeBSD and NetBSD answer the same way.

use std::net::Ipv4Addr;

use crate::leases::{Folders, Kept};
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

/// Neither says which filesystems it can mount yet.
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
    fn an_interface_that_is_not_there_has_no_dhcp_server() {
        let given = [Ipv4Addr::new(10, 0, 0, 5)];
        assert_eq!(dhcp_servers()("no-such-interface", &given), None);
    }
}
