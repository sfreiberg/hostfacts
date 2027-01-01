//! NetBSD.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv6Addr};

use sysinfo::System;

use crate::Processors;
use crate::networking::Listed;
use crate::os::Os;
use crate::route_socket::Layout;
use crate::unix::Topology;

pub(crate) use crate::bsd::dhcp_servers;
pub(crate) use crate::unix::{AI_CANONNAME, kernel_release, services};

pub(crate) const KERNEL: &str = "NetBSD";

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
