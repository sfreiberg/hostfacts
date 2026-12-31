//! Which IPv6 addresses are privacy addresses, on a Mac and on FreeBSD, where the
//! kernel calls them temporary. They're made up and replaced about daily, so they
//! say nothing lasting of a host.

use std::collections::BTreeSet;
use std::net::Ipv6Addr;

/// The privacy addresses among each interface's addresses.
pub(crate) fn among(interfaces: &[(&str, Vec<Ipv6Addr>)]) -> BTreeSet<Ipv6Addr> {
    // SAFETY: a socket is asked for and nothing else. It's closed below.
    let socket = unsafe { libc::socket(libc::AF_INET6, libc::SOCK_DGRAM, 0) };
    if socket < 0 {
        return BTreeSet::new();
    }
    let privacy = interfaces
        .iter()
        .flat_map(|(name, addresses)| addresses.iter().map(move |address| (*name, *address)))
        .filter(|(name, address)| {
            flags(socket, name, *address).is_some_and(|flags| flags & libc::IN6_IFF_TEMPORARY != 0)
        })
        .map(|(_, address)| address)
        .collect();
    // SAFETY: it's the socket opened above, and it isn't used again.
    unsafe { libc::close(socket) };
    privacy
}

/// Asks the kernel for an address's flags, as `ifconfig` does. It has none for an
/// address the interface doesn't have.
fn flags(socket: libc::c_int, interface: &str, address: Ipv6Addr) -> Option<libc::c_int> {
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
    let answered = unsafe { libc::ioctl(socket, libc::SIOCGIFAFLAG_IN6, &mut request) };
    if answered != 0 {
        return None;
    }
    // SAFETY: when it answers, the kernel has put the flags where the address was.
    Some(unsafe { request.ifr_ifru.ifru_flags6 })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Asks about one address, on a socket of its own.
    fn asked(interface: &str, address: Ipv6Addr) -> Option<libc::c_int> {
        // SAFETY: a socket is asked for, used here alone, and closed.
        let socket = unsafe { libc::socket(libc::AF_INET6, libc::SOCK_DGRAM, 0) };
        assert!(socket >= 0);
        let flags = flags(socket, interface, address);
        // SAFETY: it's the socket opened above.
        unsafe { libc::close(socket) };
        flags
    }

    #[test]
    fn the_kernel_answers_for_an_address_the_interface_has() {
        // Loopback's own address is always there, and it isn't temporary.
        let loopback = asked("lo0", Ipv6Addr::LOCALHOST).unwrap();
        assert_eq!(loopback & libc::IN6_IFF_TEMPORARY, 0);
        assert!(among(&[("lo0", vec![Ipv6Addr::LOCALHOST])]).is_empty());
    }

    #[test]
    fn it_has_nothing_for_an_address_the_interface_does_not_have() {
        assert_eq!(asked("lo0", "2001:db8::1".parse().unwrap()), None);
        assert_eq!(asked("no-such-interface-name", Ipv6Addr::LOCALHOST), None);
        assert_eq!(asked("nosuch0", Ipv6Addr::LOCALHOST), None);
    }
}
