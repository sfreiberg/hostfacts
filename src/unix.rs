//! What Linux, macOS and the BSDs all answer the same way.

use std::ffi::{CStr, c_char};
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

use sysinfo::System;

use crate::Processors;
use crate::os::{self, Release};

/// How a host's processors are made up, where the system says.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Topology {
    pub(crate) physicalcount: Option<usize>,
    pub(crate) cores: Option<usize>,
    pub(crate) threads: Option<usize>,
}

/// Asks the resolver for a host's canonical name.
pub(crate) const AI_CANONNAME: i32 = libc::AI_CANONNAME;

/// The short name of the timezone the host keeps its clock in, as it is
/// now, such as `PST` or `PDT`, which is what `date +%Z` prints.
pub(crate) fn timezone() -> Option<String> {
    // SAFETY: given nowhere to write it, the time is only returned.
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    let mut local = MaybeUninit::<libc::tm>::uninit();
    // SAFETY: both point at something of the size it reads and writes, and
    // it says if it couldn't fill the second in.
    if unsafe { libc::localtime_r(&now, local.as_mut_ptr()) }.is_null() {
        return None;
    }
    // SAFETY: it said it filled it in.
    let zone = unsafe { local.assume_init() }.tm_zone;
    if zone.is_null() {
        return None;
    }
    // SAFETY: it isn't null, and the system keeps the name it points at,
    // which ends with a NUL, for as long as the program runs.
    let name = unsafe { CStr::from_ptr(zone) };
    crate::said(Some(name.to_string_lossy().into_owned()))
}

/// How many seconds the host has been up, or why the kernel won't say.
pub(crate) fn uptime() -> Result<u64, String> {
    System::uptime().map_err(|error| error.to_string())
}

/// The kernel's release, as `uname -r` prints it.
pub(crate) fn kernel_release() -> Option<String> {
    named(|name| &name.release)
}

/// One of the things the kernel says of itself, as `uname` prints them.
pub(crate) fn named(part: impl Fn(&libc::utsname) -> &[c_char]) -> Option<String> {
    let mut name = MaybeUninit::<libc::utsname>::uninit();
    // SAFETY: `uname` fills in the whole of what it's given, and says if it couldn't.
    if unsafe { libc::uname(name.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: it said it filled it in.
    let name = unsafe { name.assume_init() };
    // SAFETY: each part it fills in ends with a NUL.
    let said = unsafe { CStr::from_ptr(part(&name).as_ptr()) };
    crate::said(Some(said.to_string_lossy().into_owned()))
}

/// A socket to ask the kernel through, which closes when it's done with.
pub(crate) fn socket(
    domain: libc::c_int,
    kind: libc::c_int,
    protocol: libc::c_int,
) -> Option<OwnedFd> {
    // SAFETY: a socket is asked for and nothing else.
    let socket = unsafe { libc::socket(domain, kind, protocol) };
    // SAFETY: it's open and nothing else has it, so it's this one's to close.
    (socket >= 0).then(|| unsafe { OwnedFd::from_raw_fd(socket) })
}

/// Gives up on an answer that hasn't come through a socket after a second, so
/// a kernel that never answers can't hold the facts up.
pub(crate) fn limit_the_wait(socket: &OwnedFd) -> Option<()> {
    let limit = libc::timeval {
        tv_sec: 1,
        tv_usec: 0,
    };
    // SAFETY: the limit is the kind this option takes, and it's given its size.
    let set = unsafe {
        libc::setsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_RCVTIMEO,
            (&raw const limit).cast(),
            size_of::<libc::timeval>() as libc::socklen_t,
        )
    };
    (set == 0).then_some(())
}

/// The name of the interface the kernel knows by a number.
pub(crate) fn interface_name(index: u32) -> Option<String> {
    let mut name = [0 as libc::c_char; libc::IF_NAMESIZE];
    // SAFETY: the buffer is as long as the longest name and the NUL after it.
    let named = unsafe { libc::if_indextoname(index, name.as_mut_ptr()) };
    if named.is_null() {
        return None;
    }
    // SAFETY: it said it wrote a name, which ends with a NUL.
    let name = unsafe { CStr::from_ptr(name.as_ptr()) };
    crate::said(Some(name.to_string_lossy().into_owned()))
}

/// A size or a count as a number that can't be less than nothing, whichever
/// way this system keeps it. They differ in how wide one is, and some keep it
/// as a number that can be less than nothing, which is then taken as nothing.
pub(crate) fn unsigned(number: impl TryInto<u64>) -> u64 {
    number.try_into().unwrap_or(0)
}

/// A release with its numbers apart: `14.1-RELEASE` is 14 and 1.
pub(crate) fn release(full: &str) -> Option<Release> {
    let full = full.trim();
    let mut parts = full.split('.');
    let major = parts.next().filter(|major| !major.is_empty())?;
    let minor: Option<String> = parts.next().map(|minor| {
        let digits = minor.chars().take_while(char::is_ascii_digit);
        digits.collect()
    });
    Some(Release {
        full: full.to_string(),
        major: major.to_string(),
        minor: minor.filter(|minor| !minor.is_empty()),
    })
}

pub(crate) fn architecture() -> String {
    os::architecture(&System::cpu_arch())
}

/// The processors the system schedules on, each with its name, and how they're
/// made up where the system says.
pub(crate) fn processors(system: &System, topology: Topology) -> Processors {
    let models = system
        .cpus()
        .iter()
        .map(|cpu| cpu.brand().trim().to_string());
    Processors {
        count: system.cpus().len(),
        physicalcount: topology.physicalcount,
        cores: topology.cores,
        threads: topology.threads,
        models: models.filter(|model| !model.is_empty()).collect(),
    }
}

/// None of these list their services yet.
pub(crate) fn services() -> Option<Vec<String>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernel_says_its_release() {
        let release = kernel_release().unwrap();
        assert!(
            release.starts_with(|first: char| first.is_ascii_digit()),
            "{release}"
        );
    }

    #[test]
    fn the_kernel_names_an_interface_by_its_number() {
        // They're numbered from one, and every host has loopback at least.
        assert!(!interface_name(1).unwrap().is_empty());
        assert_eq!(interface_name(u32::MAX), None);
    }

    #[test]
    fn releases_are_split_into_their_numbers() {
        let split = |full: &str| {
            let release = release(full).unwrap();
            assert_eq!(release.full, full);
            (release.major, release.minor)
        };
        let numbers =
            |major: &str, minor: Option<&str>| (major.to_string(), minor.map(String::from));
        assert_eq!(split("9.4"), numbers("9", Some("4")));
        assert_eq!(split("25.6.0"), numbers("25", Some("6")));
        assert_eq!(split("14.1-RELEASE"), numbers("14", Some("1")));
        assert_eq!(split("12"), numbers("12", None));
        assert_eq!(release(""), None);
    }
}
