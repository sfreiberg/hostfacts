//! Checks the facts against what the system's own tools say of this host. A test
//! whose tool isn't installed, as in a small container, has nothing to compare
//! with and passes, unless `HOSTFACTS_REQUIRE_TOOLS` is set.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "macos", target_os = "freebsd", target_os = "netbsd"))]
mod route;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

use std::io::ErrorKind;
use std::process::Command;

use hostfacts::{Facts, Fqdn};

fn facts() -> Facts {
    hostfacts::gather_with(Fqdn::Skip).unwrap()
}

/// Set where every tool is expected, such as in CI, so that a test with nothing
/// to compare with fails and isn't mistaken for one that checked.
const REQUIRE_TOOLS: &str = "HOSTFACTS_REQUIRE_TOOLS";

/// What a tool prints, in English and without the space around it, or nothing
/// if this host doesn't have the tool.
fn output_of(program: &str, arguments: &[&str]) -> Option<String> {
    let run = Command::new(program)
        .args(arguments)
        .env("LC_ALL", "C")
        .output();
    let output = match run {
        Ok(output) => output,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            assert!(
                std::env::var_os(REQUIRE_TOOLS).is_none(),
                "no {program} here to compare with"
            );
            eprintln!("no {program} here to compare with");
            return None;
        }
        Err(error) => panic!("{program} {arguments:?}: {error}"),
    };
    assert!(output.status.success(), "{program} {arguments:?} failed");
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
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
    let primary = networking.primary.unwrap();
    let interfaces = networking.interfaces.unwrap();
    assert_eq!(networking.known_by, interfaces[&primary].known_by);
    // It reaches somewhere, so it has an address.
    let known_by = networking.known_by;
    assert!(known_by.ip.is_some() || known_by.ip6.is_some());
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
