//! The systems whose `route` says which interface the default route leaves by.

use super::*;

#[test]
fn the_primary_interface_has_the_default_route() {
    // Such as `  interface: en0`. A host with no way out has no such route,
    // and `route` fails.
    let Ok(route) = Command::new("route")
        .args(["-n", "get", "default"])
        .output()
    else {
        return;
    };
    let route = String::from_utf8_lossy(&route.stdout).to_string();
    let Some(line) = route
        .lines()
        .find(|line| line.trim_start().starts_with("interface:"))
    else {
        return;
    };
    let interface = line.split(':').nth(1).unwrap().trim();
    assert_eq!(facts().networking.primary.as_deref(), Some(interface));
}
