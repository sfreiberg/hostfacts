//! Which interface a route leaves by, asked of the kernel as `ip route get`
//! asks it.

use std::net::IpAddr;
use std::os::fd::AsRawFd;

/// How long the start of every message is: its length, kind, flags, a number to
/// tell answers apart, and the process it's from.
const HEADER: usize = 16;
/// How long what a message says of a route is, before the route's parts.
const ROUTE: usize = 12;
/// Each part says its own length and kind in this many bytes.
const PART: usize = 4;

/// The interface the system would leave by to reach an address. This follows
/// every rule the kernel routes by, which its list of routes alone wouldn't.
pub(crate) fn route_interface(target: IpAddr) -> Option<String> {
    let kind = libc::SOCK_RAW | libc::SOCK_CLOEXEC;
    let socket = crate::unix::socket(libc::AF_NETLINK, kind, libc::NETLINK_ROUTE)?;
    crate::unix::limit_the_wait(&socket)?;
    let request = request(target);
    // SAFETY: the request is as long as the kernel is told.
    let sent = unsafe {
        libc::send(
            socket.as_raw_fd(),
            request.as_ptr().cast(),
            request.len(),
            0,
        )
    };
    if usize::try_from(sent).ok()? != request.len() {
        return None;
    }
    let mut answer = [0_u8; 4096];
    // SAFETY: the buffer is as long as the kernel is told.
    let read = unsafe {
        libc::recv(
            socket.as_raw_fd(),
            answer.as_mut_ptr().cast(),
            answer.len(),
            0,
        )
    };
    let read = usize::try_from(read).ok()?;
    crate::unix::interface_name(leaves_by(answer.get(..read)?)?)
}

/// The question: the route to one address, which is its only part.
fn request(target: IpAddr) -> Vec<u8> {
    let (family, address) = match target {
        IpAddr::V4(target) => (libc::AF_INET, target.octets().to_vec()),
        IpAddr::V6(target) => (libc::AF_INET6, target.octets().to_vec()),
    };
    let length = (HEADER + ROUTE + PART + address.len()) as u32;
    let mut message = Vec::new();
    message.extend(length.to_ne_bytes());
    message.extend(libc::RTM_GETROUTE.to_ne_bytes());
    message.extend((libc::NLM_F_REQUEST as u16).to_ne_bytes());
    // Only one question is asked, and the kernel works out who's asking.
    message.extend(1_u32.to_ne_bytes());
    message.extend(0_u32.to_ne_bytes());
    // The kind of address and how many of its bits are meant, which is all.
    message.extend([family as u8, (address.len() * 8) as u8]);
    message.resize(HEADER + ROUTE, 0);
    message.extend(((PART + address.len()) as u16).to_ne_bytes());
    message.extend(libc::RTA_DST.to_ne_bytes());
    message.extend(address);
    message
}

/// The number of the interface in the kernel's answer, which is one of the
/// route's parts. An answer that isn't a route says there is none.
fn leaves_by(answer: &[u8]) -> Option<u32> {
    let number = |at: usize| Some(u16::from_ne_bytes(answer.get(at..at + 2)?.try_into().ok()?));
    let length = u32::from_ne_bytes(answer.get(..4)?.try_into().ok()?);
    if number(4)? != libc::RTM_NEWROUTE {
        return None;
    }
    let end = answer.len().min(length as usize);
    let mut at = HEADER + ROUTE;
    while at + PART <= end {
        let part = usize::from(number(at)?);
        if part < PART {
            return None;
        }
        if number(at + 2)? == libc::RTA_OIF {
            let index = answer.get(at + PART..at + PART + 4)?;
            return Some(u32::from_ne_bytes(index.try_into().ok()?));
        }
        at += part.next_multiple_of(4);
    }
    None
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, Ipv6Addr};

    use super::*;

    /// An answer of a kind, with these parts after what it says of the route.
    fn answer(kind: u16, parts: &[(u16, &[u8])]) -> Vec<u8> {
        let mut message = vec![0_u8; HEADER + ROUTE];
        message[4..6].copy_from_slice(&kind.to_ne_bytes());
        for (part, value) in parts {
            message.extend(((PART + value.len()) as u16).to_ne_bytes());
            message.extend(part.to_ne_bytes());
            message.extend(*value);
            message.resize(message.len().next_multiple_of(4), 0);
        }
        let length = message.len() as u32;
        message[..4].copy_from_slice(&length.to_ne_bytes());
        message
    }

    #[test]
    fn a_route_names_the_interface_it_leaves_by() {
        let interface = 3_u32.to_ne_bytes();
        // The address, a part of odd length, then the interface.
        let parts: [(u16, &[u8]); 3] = [
            (libc::RTA_DST, &[192, 0, 2, 1]),
            (libc::RTA_PRIORITY, &[1, 2, 3, 4, 5]),
            (libc::RTA_OIF, &interface),
        ];
        assert_eq!(leaves_by(&answer(libc::RTM_NEWROUTE, &parts)), Some(3));
        // A route with no interface among its parts.
        assert_eq!(leaves_by(&answer(libc::RTM_NEWROUTE, &parts[..2])), None);
        // The kernel saying there's no route, and an answer that's cut short.
        assert_eq!(leaves_by(&answer(libc::NLMSG_ERROR as u16, &parts)), None);
        let whole = answer(libc::RTM_NEWROUTE, &parts);
        assert_eq!(leaves_by(&whole[..whole.len() - 2]), None);
        assert_eq!(leaves_by(&[]), None);
    }

    #[test]
    fn a_question_asks_for_the_route_to_one_address() {
        let four = request(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)));
        assert_eq!(four.len(), 36);
        assert_eq!(u32::from_ne_bytes([four[0], four[1], four[2], four[3]]), 36);
        assert_eq!(four[HEADER..HEADER + 2], [libc::AF_INET as u8, 32]);
        assert_eq!(four[32..], [192, 0, 2, 1]);
        let six = request(IpAddr::V6(Ipv6Addr::LOCALHOST));
        assert_eq!(six.len(), 48);
        assert_eq!(six[HEADER..HEADER + 2], [libc::AF_INET6 as u8, 128]);
    }

    #[test]
    fn the_kernel_says_which_interface_leads_to_the_host_itself() {
        let loopback = route_interface(IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_eq!(loopback.as_deref(), Some("lo"));
    }
}
