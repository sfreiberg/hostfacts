//! Which IPv6 addresses are privacy addresses, on a Mac and on FreeBSD, where the
//! kernel calls them temporary. They're made up and replaced about daily, so they
//! say nothing lasting of a host.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv6Addr};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

use crate::networking::Listed;

/// The privacy addresses among each interface's addresses. Those of its own link
/// aren't asked about, as they're never listed anyway.
pub(crate) fn among(interfaces: &[Listed<'_>]) -> BTreeSet<Ipv6Addr> {
    let Some(socket) = socket() else {
        return BTreeSet::new();
    };
    let mut privacy = BTreeSet::new();
    for (name, _, networks) in interfaces {
        for network in *networks {
            let IpAddr::V6(address) = network.addr else {
                continue;
            };
            let asked = !address.is_loopback() && !address.is_unicast_link_local();
            if asked && is_temporary(&socket, name, address) {
                privacy.insert(address);
            }
        }
    }
    privacy
}

/// A socket to ask the kernel through, which closes when it's done with.
fn socket() -> Option<OwnedFd> {
    // SAFETY: a socket is asked for and nothing else.
    let socket = unsafe { libc::socket(libc::AF_INET6, libc::SOCK_DGRAM, 0) };
    // SAFETY: it's open and nothing else has it, so it's this one's to close.
    (socket >= 0).then(|| unsafe { OwnedFd::from_raw_fd(socket) })
}

fn is_temporary(socket: &OwnedFd, interface: &str, address: Ipv6Addr) -> bool {
    flags(socket, interface, address).is_some_and(|flags| flags & libc::IN6_IFF_TEMPORARY != 0)
}

/// Asks the kernel for an address's flags, as `ifconfig` does. It has none for an
/// address the interface doesn't have.
fn flags(socket: &OwnedFd, interface: &str, address: Ipv6Addr) -> Option<libc::c_int> {
    // SAFETY: every field is a number or an array of them, for which zero is valid.
    let mut request: libc::in6_ifreq = unsafe { std::mem::zeroed() };
    // The last byte stays zero, which ends the name.
    let room = request.ifr_name.len() - 1;
    if interface.len() > room {
        return None;
    }
    for (kept, byte) in request.ifr_name.iter_mut().zip(interface.bytes()) {
        *kept = byte as libc::c_char;
    }
    // SAFETY: as above, zero is a valid address to start from.
    let mut asked: libc::sockaddr_in6 = unsafe { std::mem::zeroed() };
    asked.sin6_len = size_of::<libc::sockaddr_in6>() as u8;
    asked.sin6_family = libc::AF_INET6 as libc::sa_family_t;
    asked.sin6_addr.s6_addr = address.octets();
    request.ifr_ifru.ifru_addr = asked;
    // SAFETY: the request is the kind this asks with, and it outlives the call.
    let answered = unsafe { libc::ioctl(socket.as_raw_fd(), libc::SIOCGIFAFLAG_IN6, &mut request) };
    if answered != 0 {
        return None;
    }
    // SAFETY: when it answers, the kernel has put the flags where the address was.
    Some(unsafe { request.ifr_ifru.ifru_flags6 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernel_answers_for_an_address_the_interface_has() {
        // Loopback's own address is always there, and it isn't temporary.
        let socket = socket().unwrap();
        let loopback = flags(&socket, "lo0", Ipv6Addr::LOCALHOST).unwrap();
        assert_eq!(loopback & libc::IN6_IFF_TEMPORARY, 0);
        assert!(!is_temporary(&socket, "lo0", Ipv6Addr::LOCALHOST));
    }

    #[test]
    fn it_has_nothing_for_an_address_the_interface_does_not_have() {
        let socket = socket().unwrap();
        assert_eq!(flags(&socket, "lo0", "2001:db8::1".parse().unwrap()), None);
        assert_eq!(
            flags(&socket, "no-such-interface-name", Ipv6Addr::LOCALHOST),
            None
        );
        assert_eq!(flags(&socket, "nosuch0", Ipv6Addr::LOCALHOST), None);
    }

    #[test]
    fn a_host_with_no_interfaces_has_no_privacy_addresses() {
        assert!(among(&[]).is_empty());
    }
}
