//! A Mac and FreeBSD, whose `ifconfig` says which addresses are temporary.

use super::*;

#[test]
fn an_interface_is_not_known_by_a_privacy_address_when_it_has_one_that_lasts() {
    for (name, interface) in facts().networking.interfaces.unwrap() {
        let Some(known_by) = interface.known_by.ip6 else {
            continue;
        };
        // Such as `inet6 2001:db8::1c2d prefixlen 64 autoconf temporary`.
        let described = output_of("ifconfig", &[&name]);
        let addresses = described.lines().filter_map(|line| {
            let mut words = line.split_whitespace();
            let address = words.by_ref().skip_while(|word| *word != "inet6").nth(1)?;
            let address: std::net::Ipv6Addr = address.split('%').next()?.parse().ok()?;
            Some((address, words.any(|word| word == "temporary")))
        });
        let addresses: Vec<_> = addresses.collect();
        let is_privacy = addresses.contains(&(known_by, true));
        let mut lasting = addresses.iter().filter(|(_, temporary)| !temporary);
        let another_lasts = lasting.any(|(address, _)| reaches(IpAddr::V6(*address)));
        assert!(!(is_privacy && another_lasts), "{known_by} on {name}");
    }
}
