//! A Mac and the BSDs, whose `route` and `ifconfig` are alike.

use super::*;

#[test]
fn the_primary_interface_is_the_one_the_route_leaves_by() {
    // Such as `  interface: en0`. A host with no way out has no such route,
    // and `route` fails.
    let (_, route) = ran("route", &["-n", "get", "192.0.2.1"]);
    let mut lines = route.lines().map(str::trim_start);
    let Some(line) = lines.find(|line| line.starts_with("interface:")) else {
        return;
    };
    let interface = line.split(':').nth(1).unwrap().trim();
    assert_eq!(facts().networking.primary.as_deref(), Some(interface));
}

#[test]
fn an_address_on_an_interfaces_own_link_is_as_ifconfig_writes_it() {
    // Such as `inet6 fe80::1%lo0 prefixlen 64 scopeid 0x1`, where the
    // interface's number is apart from the address.
    for (name, interface) in facts().networking.interfaces.unwrap() {
        let on_link = |address: &std::net::Ipv6Addr| address.segments()[0] == 0xfe80;
        let addresses = interface.bindings6.iter().map(|binding| binding.address);
        let on_link: Vec<_> = addresses.filter(on_link).collect();
        if on_link.is_empty() {
            continue;
        }
        let described = output_of("ifconfig", &[&name]);
        for address in on_link {
            let written = format!("inet6 {address}%{name}");
            assert!(described.contains(&written), "{written} in {described}");
        }
    }
}

#[test]
fn what_the_host_runs_inside_is_only_said_where_facter_says() {
    // Which is Linux and Windows.
    assert_eq!(facts().hypervisors, None);
}
