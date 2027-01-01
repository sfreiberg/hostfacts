//! Which interface a route leaves by, asked of the kernel as `route get` asks it,
//! on a Mac and the BSDs.

use std::net::IpAddr;
use std::os::fd::AsRawFd;

/// How a system lays out what's said through the socket.
pub(crate) struct Layout {
    /// How long the start of a message is, before its addresses.
    pub(crate) header: usize,
    /// The version of these messages the system speaks.
    pub(crate) version: u8,
    /// Each address is padded to a multiple of this.
    pub(crate) alignment: usize,
}

// Where each part of a message's start is, which these systems agree on.
const LENGTH: usize = 0;
const VERSION: usize = 2;
const KIND: usize = 3;
const INTERFACE: usize = 4;
const FLAGS: usize = 8;
const ADDRESSES: usize = 12;
const PROCESS: usize = 16;
const SEQUENCE: usize = 20;
const ERROR: usize = 24;
/// The shortest start that has all of those.
const SHARED: usize = 28;

/// Told apart from anything else the kernel says through the socket.
const ASKED: i32 = 1;
/// How many messages about other things are read past before giving up.
const PATIENCE: usize = 32;

/// The interface the system would leave by to reach an address.
pub(crate) fn interface_to(target: IpAddr, layout: &Layout) -> Option<String> {
    let socket = crate::unix::socket(libc::PF_ROUTE, libc::SOCK_RAW, 0)?;
    crate::unix::limit_the_wait(&socket)?;
    let request = request(target, layout);
    // SAFETY: the request is as long as the kernel is told.
    let written =
        unsafe { libc::write(socket.as_raw_fd(), request.as_ptr().cast(), request.len()) };
    // With no route there, the kernel refuses the question.
    if usize::try_from(written).ok()? != request.len() {
        return None;
    }
    let mut answer = [0_u8; 2048];
    for _ in 0..PATIENCE {
        // SAFETY: the buffer is as long as the kernel is told.
        let read =
            unsafe { libc::read(socket.as_raw_fd(), answer.as_mut_ptr().cast(), answer.len()) };
        let read = usize::try_from(read).ok()?;
        match answered(answer.get(..read)?, std::process::id()) {
            Answer::Interface(index) => return crate::unix::interface_name(index),
            Answer::NoRoute => return None,
            Answer::AboutSomethingElse => {}
        }
    }
    None
}

/// The question: the start of a message, the address to reach, and an empty
/// place for the kernel to put the interface in.
fn request(target: IpAddr, layout: &Layout) -> Vec<u8> {
    let padded = |mut address: Vec<u8>| {
        address.resize(address.len().next_multiple_of(layout.alignment), 0);
        address
    };
    let interface = size_of::<libc::sockaddr_dl>();
    let mut link = vec![0_u8; interface];
    link[0] = interface as u8;
    link[1] = libc::AF_LINK as u8;

    let mut message = vec![0_u8; layout.header];
    message.extend(padded(socket_address(target)));
    message.extend(padded(link));
    let length = message.len() as u16;
    let flags = libc::RTF_UP | libc::RTF_HOST;
    let addresses = libc::RTA_DST | libc::RTA_IFP;
    message[LENGTH..LENGTH + 2].copy_from_slice(&length.to_ne_bytes());
    message[VERSION] = layout.version;
    message[KIND] = libc::RTM_GET as u8;
    message[FLAGS..FLAGS + 4].copy_from_slice(&flags.to_ne_bytes());
    message[ADDRESSES..ADDRESSES + 4].copy_from_slice(&addresses.to_ne_bytes());
    message[SEQUENCE..SEQUENCE + 4].copy_from_slice(&ASKED.to_ne_bytes());
    message
}

/// An address as these systems pass one: its length, its kind, a port that's
/// nothing here, and the address. An IPv6 one has four bytes before the address
/// and four after.
fn socket_address(target: IpAddr) -> Vec<u8> {
    match target {
        IpAddr::V4(target) => {
            let mut address = vec![0_u8; size_of::<libc::sockaddr_in>()];
            address[0] = address.len() as u8;
            address[1] = libc::AF_INET as u8;
            address[4..8].copy_from_slice(&target.octets());
            address
        }
        IpAddr::V6(target) => {
            let mut address = vec![0_u8; size_of::<libc::sockaddr_in6>()];
            address[0] = address.len() as u8;
            address[1] = libc::AF_INET6 as u8;
            address[8..24].copy_from_slice(&target.octets());
            address
        }
    }
}

#[derive(Debug, PartialEq)]
enum Answer {
    /// The number of the interface the route leaves by.
    Interface(u32),
    NoRoute,
    /// Every program listening hears of every change to the routes.
    AboutSomethingElse,
}

/// What a message from the kernel says to the question this process asked.
fn answered(message: &[u8], process: u32) -> Answer {
    let number = |at: usize| {
        let bytes = message.get(at..at + 4)?;
        Some(i32::from_ne_bytes(bytes.try_into().ok()?))
    };
    let ours = message.len() >= SHARED
        && i32::from(message[KIND]) == libc::RTM_GET
        && number(SEQUENCE) == Some(ASKED)
        && number(PROCESS) == i32::try_from(process).ok();
    if !ours {
        return Answer::AboutSomethingElse;
    }
    let index = u16::from_ne_bytes([message[INTERFACE], message[INTERFACE + 1]]);
    if number(ERROR) != Some(0) || index == 0 {
        return Answer::NoRoute;
    }
    Answer::Interface(u32::from(index))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An answer's start, as the kernel would write it.
    fn answer(kind: i32, sequence: i32, process: u32, interface: u16, error: i32) -> Vec<u8> {
        let mut message = vec![0_u8; 92];
        message[KIND] = kind as u8;
        message[INTERFACE..INTERFACE + 2].copy_from_slice(&interface.to_ne_bytes());
        message[PROCESS..PROCESS + 4].copy_from_slice(&(process as i32).to_ne_bytes());
        message[SEQUENCE..SEQUENCE + 4].copy_from_slice(&sequence.to_ne_bytes());
        message[ERROR..ERROR + 4].copy_from_slice(&error.to_ne_bytes());
        message
    }

    #[test]
    fn an_answer_to_this_process_names_the_interface() {
        let get = libc::RTM_GET;
        assert_eq!(
            answered(&answer(get, ASKED, 42, 7, 0), 42),
            Answer::Interface(7)
        );
        // The kernel found no route, or named no interface.
        assert_eq!(
            answered(&answer(get, ASKED, 42, 7, libc::ESRCH), 42),
            Answer::NoRoute
        );
        assert_eq!(answered(&answer(get, ASKED, 42, 0, 0), 42), Answer::NoRoute);
        // Another process's answer, another question's, news of a change, and
        // something too short to be any of them.
        let other = Answer::AboutSomethingElse;
        assert_eq!(answered(&answer(get, ASKED, 43, 7, 0), 42), other);
        assert_eq!(answered(&answer(get, ASKED + 1, 42, 7, 0), 42), other);
        assert_eq!(answered(&answer(libc::RTM_ADD, ASKED, 42, 7, 0), 42), other);
        assert_eq!(answered(&[0; 8], 42), other);
    }

    #[test]
    fn a_question_is_laid_out_as_the_system_expects() {
        let layout = Layout {
            header: 92,
            version: 5,
            alignment: 8,
        };
        let asked = request("192.0.2.1".parse().unwrap(), &layout);
        let link = size_of::<libc::sockaddr_dl>().next_multiple_of(8);
        assert_eq!(asked.len(), 92 + 16 + link);
        assert_eq!(
            usize::from(u16::from_ne_bytes([asked[0], asked[1]])),
            asked.len()
        );
        assert_eq!((asked[VERSION], i32::from(asked[KIND])), (5, libc::RTM_GET));
        // The address follows the start, and the place for the interface follows it.
        assert_eq!(
            asked[92..100],
            [16, libc::AF_INET as u8, 0, 0, 192, 0, 2, 1]
        );
        assert_eq!(asked[108 + 1], libc::AF_LINK as u8);

        let six = request("2001:db8::1".parse().unwrap(), &layout);
        assert_eq!(six.len(), 92 + 32 + link);
        assert_eq!(six[92 + 8..92 + 12], [0x20, 0x01, 0x0d, 0xb8]);
    }
}
