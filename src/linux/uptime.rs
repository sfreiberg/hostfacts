//! How long Linux has been up, which in a Docker container is how long the
//! container has been, as facter has it. The kernel gives a container the
//! host's uptime.

use std::fs;

use crate::Virtualization;

/// Where a process's start is among what the kernel says of it, counting
/// from after its name: the 22nd thing, of which the name is the 2nd.
const STARTED: usize = 19;

/// How many seconds this host has been up, or this container if it's
/// Docker's, if the kernel says.
pub(crate) fn uptime(kind: Virtualization) -> Option<u64> {
    let since_boot = crate::unix::uptime(kind)?;
    if kind != Virtualization::Docker {
        return Some(since_boot);
    }
    // SAFETY: this only asks for a number, and takes nothing it's given on
    // trust but which number to give.
    let ticks_a_second = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    let first_process = fs::read_to_string("/proc/1/stat").unwrap_or_default();
    let started = started_at(&first_process, u64::try_from(ticks_a_second).unwrap_or(0));
    // A container whose start can't be told is given the host's.
    Some(started.map_or(since_boot, |started| since_boot.saturating_sub(started)))
}

/// How many seconds after the host came up a process started, from what the
/// kernel says of the process, which counts in ticks of its clock.
fn started_at(stat: &str, ticks_a_second: u64) -> Option<u64> {
    // The name is in brackets and can have anything in it, spaces and
    // brackets too, so what follows is counted from the last one.
    let (_, after_name) = stat.rsplit_once(')')?;
    let ticks: u64 = after_name.split_whitespace().nth(STARTED)?.parse().ok()?;
    ticks.checked_div(ticks_a_second)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the kernel says of a process with this name that started so many
    /// ticks after the host came up.
    fn stat(name: &str, started: u64) -> String {
        format!(
            "1 ({name}) S 0 1 1 0 -1 4194560 100 0 0 0 5 6 0 0 20 0 1 0 {started} 4096 200 \
             18446744073709551615 1 1 0 0 0 0 0 4096 0 0 0 0 17 0 0 0 0 0 0"
        )
    }

    #[test]
    fn a_process_says_when_it_started() {
        assert_eq!(started_at(&stat("systemd", 250_000), 100), Some(2500));
        assert_eq!(started_at(&stat("sh", 99), 100), Some(0));
        // Whatever it's named.
        assert_eq!(started_at(&stat("a (b) c", 250_000), 100), Some(2500));
        assert_eq!(started_at(&stat(") 1 2 3", 250_000), 100), Some(2500));
    }

    #[test]
    fn one_that_does_not_say_has_no_start() {
        assert_eq!(started_at("", 100), None);
        assert_eq!(started_at("1 (sh) S 0 1", 100), None);
        assert_eq!(started_at(&stat("sh", 250_000), 0), None);
    }

    #[test]
    fn this_host_has_been_up_a_while() {
        let host = uptime(Virtualization::Physical).unwrap();
        assert!(host > 0);
        // A container has been up no longer than the host it's on.
        assert!(uptime(Virtualization::Docker).unwrap() <= host);
        let itself = fs::read_to_string("/proc/self/stat").unwrap();
        assert!(started_at(&itself, 100).is_some(), "{itself}");
    }
}
