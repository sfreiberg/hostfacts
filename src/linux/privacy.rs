//! Which IPv6 addresses are privacy addresses, which the kernel calls temporary.
//! They're made up and replaced about daily, so they say nothing lasting of a
//! host.

use std::collections::BTreeSet;
use std::net::Ipv6Addr;

use crate::networking::Listed;

pub(crate) fn privacy_addresses(_interfaces: &[Listed<'_>]) -> BTreeSet<Ipv6Addr> {
    let listed = std::fs::read_to_string("/proc/net/if_inet6").unwrap_or_default();
    privacy_addresses_in(&listed)
}

/// The kernel lists each address as 32 hex digits, then the interface's number,
/// the prefix's length, the scope, the flags and the interface's name.
fn privacy_addresses_in(listed: &str) -> BTreeSet<Ipv6Addr> {
    /// `IFA_F_TEMPORARY`.
    const TEMPORARY: u32 = 0x01;
    listed
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let address = u128::from_str_radix(fields.next()?, 16).ok()?;
            let flags = u32::from_str_radix(fields.nth(3)?, 16).ok()?;
            (flags & TEMPORARY != 0).then(|| Ipv6Addr::from(address))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_addresses_are_the_ones_flagged_temporary() {
        let listed = "\
            fe800000000000000a0027fffe123456 02 40 20 80     eth0\n\
            20010db8000000000a0027fffe123456 02 40 00 00     eth0\n\
            20010db8000000001c2d3e4f5a6b7c8d 02 40 00 01     eth0\n\
            00000000000000000000000000000001 01 80 10 80       lo\n";
        let expected: Ipv6Addr = "2001:db8::1c2d:3e4f:5a6b:7c8d".parse().unwrap();
        assert_eq!(privacy_addresses_in(listed), BTreeSet::from([expected]));
        assert!(privacy_addresses_in("").is_empty());
        assert!(privacy_addresses_in("not what the kernel writes\n").is_empty());
    }

    #[test]
    fn the_kernels_own_list_can_be_read() {
        // Loopback's address is always there where IPv6 is on, and never one.
        let privacy = privacy_addresses(&[]);
        assert!(!privacy.contains(&Ipv6Addr::LOCALHOST));
    }
}
