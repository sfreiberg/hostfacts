//! How long Linux has been up, which is how long ago its first process
//! started.
//!
//! On a machine that's a moment after the kernel came up. In a container
//! it's when the container started, which is what facter gives for Docker's
//! and is given here for every kind, as the kernel tells a container how
//! long the machine it's on has been up and not how long it has.
//!
//! Both times are the kernel's own count since it came up, and the one is
//! taken from the other before anything is rounded. The uptime a container
//! is shown in `/proc` can be the machine's or its own, depending on how it
//! was started, so it isn't gone by, which is why the library that asks for
//! the other systems isn't asked for a process's age here: it goes by that.

use std::fs;
use std::mem::MaybeUninit;
use std::num::NonZeroU64;
use std::time::Duration;

/// Where a process's start is among what the kernel says of it, counting
/// from after its name: the 22nd thing, of which the name is the 2nd.
const STARTED: usize = 19;

/// How many seconds this host has been up, or this container.
pub(crate) fn uptime() -> Result<u64, String> {
    // Where the first process can't be seen, the kernel's own answer is all
    // there is.
    since_first_process().map_or_else(crate::unix::uptime, Ok)
}

/// How many whole seconds it is since the first process started, if the
/// kernel says when that was and what the time is now.
fn since_first_process() -> Option<u64> {
    let first_process = fs::read("/proc/1/stat").ok()?;
    let started = started_at(&first_process, ticks_a_second()?)?;
    Some(since_boot()?.checked_sub(started)?.as_secs())
}

/// How many times a second the clock ticks that process starts are counted
/// by.
fn ticks_a_second() -> Option<NonZeroU64> {
    // SAFETY: this only asks for a number, and takes nothing it's given on
    // trust but which number to give.
    let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    NonZeroU64::new(u64::try_from(ticks).ok()?)
}

/// How long the kernel has been up, time asleep included, as it counts it.
fn since_boot() -> Option<Duration> {
    let mut now = MaybeUninit::<libc::timespec>::uninit();
    // SAFETY: it's given somewhere of the size it fills in, and says if it
    // couldn't.
    if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, now.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: it said it filled it in.
    let now = unsafe { now.assume_init() };
    let seconds = u64::try_from(now.tv_sec).ok()?;
    Some(Duration::new(seconds, u32::try_from(now.tv_nsec).ok()?))
}

/// How long after the kernel came up a process started, from what the
/// kernel says of the process, which counts in ticks of its clock.
fn started_at(stat: &[u8], ticks_a_second: NonZeroU64) -> Option<Duration> {
    // The name is in brackets and can have anything in it: spaces, brackets
    // and half a letter, as it's cut to a length. What follows is counted
    // from the last bracket, and is only numbers.
    let after_name = &stat[stat.iter().rposition(|byte| *byte == b')')? + 1..];
    let after_name = std::str::from_utf8(after_name).ok()?;
    let ticks: u64 = after_name.split_whitespace().nth(STARTED)?.parse().ok()?;
    let whole = ticks / ticks_a_second;
    let rest = ticks % ticks_a_second * 1_000_000_000 / ticks_a_second;
    Some(Duration::new(whole, u32::try_from(rest).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HUNDRED: NonZeroU64 = NonZeroU64::new(100).unwrap();

    /// What the kernel says of a process with this name that started so many
    /// ticks after it came up.
    fn stat(name: &[u8], started: u64) -> Vec<u8> {
        let rest = format!(
            ") S 0 1 1 0 -1 4194560 100 0 0 0 5 6 0 0 20 0 1 0 {started} 4096 200 \
             18446744073709551615 1 1 0 0 0 0 0 4096 0 0 0 0 17 0 0 0 0 0 0"
        );
        [b"1 (", name, rest.as_bytes()].concat()
    }

    #[test]
    fn a_process_says_when_it_started() {
        let started = |name: &[u8], ticks| started_at(&stat(name, ticks), HUNDRED);
        assert_eq!(
            started(b"systemd", 250_000),
            Some(Duration::from_secs(2500))
        );
        // To the tick, and not only the second.
        assert_eq!(started(b"sh", 990), Some(Duration::from_millis(9900)));
        // Whatever it's named.
        assert_eq!(started(b"a (b) c", 100), Some(Duration::from_secs(1)));
        assert_eq!(started(b") 1 2 3", 100), Some(Duration::from_secs(1)));
        // A name cut off half-way through a letter.
        assert_eq!(started(b"d\xc3", 100), Some(Duration::from_secs(1)));
    }

    #[test]
    fn one_that_does_not_say_has_no_start() {
        assert_eq!(started_at(b"", HUNDRED), None);
        assert_eq!(started_at(b"1 (sh) S 0 1", HUNDRED), None);
        assert_eq!(started_at(b"no brackets at all", HUNDRED), None);
    }

    #[test]
    fn this_host_says_how_long_it_has_been_up() {
        let now = since_boot().unwrap();
        let itself = fs::read("/proc/self/stat").unwrap();
        let started = started_at(&itself, ticks_a_second().unwrap()).unwrap();
        // This started after the kernel and before now.
        assert!(started > Duration::ZERO && started <= now);
        // And the first process before it, so that's been up no less long.
        let host = uptime().unwrap();
        assert!(host >= (now - started).as_secs(), "{host}");
    }
}
