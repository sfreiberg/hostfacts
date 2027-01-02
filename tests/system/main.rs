//! Checks the facts against what the system's own tools say of this host. A test
//! whose tool isn't installed, as in a small container, has nothing to compare
//! with and fails.

#[cfg(any(target_os = "macos", target_os = "freebsd", target_os = "netbsd"))]
mod bsdlike;
#[cfg(target_os = "freebsd")]
mod freebsd;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "netbsd")]
mod netbsd;
#[cfg(any(target_os = "macos", target_os = "freebsd"))]
mod privacy;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

use std::io::ErrorKind;
use std::net::IpAddr;
use std::process::Command;

use hostfacts::{Facts, Fqdn};

fn facts() -> Facts {
    hostfacts::gather_with(Fqdn::Skip).unwrap()
}

/// Runs one of the system's own tools, and gives what it printed, in English
/// and without the space around it, and whether it succeeded. A host without
/// the tool has nothing to compare the facts with, so the test fails and isn't
/// taken for one that checked.
fn ran(program: &str, arguments: &[&str]) -> (bool, String) {
    let run = Command::new(program)
        .args(arguments)
        .env("LC_ALL", "C")
        .output();
    let output = match run {
        Ok(output) => output,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            panic!("this test compares with `{program}`, which isn't installed here")
        }
        Err(error) => panic!("{program} {arguments:?}: {error}"),
    };
    let printed = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (output.status.success(), printed)
}

/// What a tool prints. A tool that fails has nothing to compare with either.
fn output_of(program: &str, arguments: &[&str]) -> String {
    let (succeeded, printed) = ran(program, arguments);
    assert!(succeeded, "{program} {arguments:?} failed");
    printed
}

/// Whether an address means something beyond the host and its own link or site.
fn reaches(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => !address.is_loopback() && !address.is_link_local(),
        IpAddr::V6(address) => {
            !address.is_loopback() && !address.is_unicast_link_local() && !address.is_unique_local()
        }
    }
}

#[test]
fn every_fact_can_be_written_as_json() {
    let facts = serde_json::to_value(facts()).unwrap();
    assert!(facts["kernel"].is_string());
    assert!(facts["networking"]["interfaces"].is_object());
    // What went wrong isn't a fact.
    assert!(facts.get("errors").is_none());
}

#[test]
fn the_interfaces_were_listed() {
    let facts = facts();
    assert_eq!(facts.errors, []);
    assert!(facts.networking.interfaces.is_some());
}

#[test]
fn the_host_is_known_by_its_primary_interface() {
    let networking = facts().networking;
    let interfaces = networking.interfaces.unwrap();
    let Some(primary) = networking.primary else {
        // A host with no way out: no interface has an address that reaches
        // beyond it, and it's known by none.
        for (name, interface) in interfaces {
            assert!(!interface.addresses().any(reaches), "{name}");
        }
        assert_eq!(networking.known_by, hostfacts::KnownBy::default());
        return;
    };
    assert_eq!(networking.known_by, interfaces[&primary].known_by);
    // It reaches somewhere, so it has an address.
    let known_by = networking.known_by;
    assert!(known_by.ip.is_some() || known_by.ip6.is_some());
}

#[test]
fn an_interface_is_known_by_addresses_of_its_own() {
    for (name, interface) in facts().networking.interfaces.unwrap() {
        let known_by = &interface.known_by;
        let own = |address: Option<IpAddr>| {
            address.is_none_or(|address| interface.addresses().any(|has| has == address))
        };
        assert!(own(known_by.ip.map(IpAddr::V4)), "{name}");
        assert!(own(known_by.ip6.map(IpAddr::V6)), "{name}");
        // One with an address of a kind is known by one of that kind.
        assert_eq!(
            known_by.ip.is_some(),
            !interface.bindings.is_empty(),
            "{name}"
        );
        assert_eq!(
            known_by.ip6.is_some(),
            !interface.bindings6.is_empty(),
            "{name}"
        );
    }
}

#[test]
fn an_address_on_an_interfaces_own_link_has_nothing_in_its_second_part() {
    // Some systems keep the interface's number there, which isn't the address.
    for (name, interface) in facts().networking.interfaces.unwrap() {
        for binding in interface.bindings6 {
            let segments = binding.address.segments();
            assert!(
                segments[0] != 0xfe80 || segments[1] == 0,
                "{name}: {}",
                binding.address
            );
        }
    }
}

#[test]
fn every_address_is_in_the_network_it_says() {
    for (name, interface) in facts().networking.interfaces.unwrap() {
        for binding in interface.bindings {
            let mask = u32::from(binding.netmask);
            let network = u32::from(binding.address) & mask;
            assert_eq!(u32::from(binding.network), network, "{name}");
        }
        for binding in interface.bindings6 {
            let mask = u128::from(binding.netmask);
            let network = u128::from(binding.address) & mask;
            assert_eq!(u128::from(binding.network), network, "{name}");
            assert!(!binding.scope6.is_empty(), "{name}");
        }
    }
}

#[test]
fn how_long_the_host_has_been_up_is_given_in_whole_units() {
    let up = facts().system_uptime.unwrap();
    assert!(up.seconds > 0);
    assert_eq!(up.hours, up.seconds / 3600);
    assert_eq!(up.days, up.hours / 24);
    let expected = match up.days {
        0 => "hours",
        1 => "day",
        _ => "days",
    };
    assert!(up.uptime.ends_with(expected), "{}", up.uptime);
}
