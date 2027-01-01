use super::*;

fn sysctl(name: &str) -> usize {
    output_of("sysctl", &["-n", name]).unwrap().parse().unwrap()
}

#[test]
fn the_version_and_build_are_what_sw_vers_says() {
    let macosx = facts().os.macosx.unwrap();
    assert_eq!(
        Some(macosx.version.unwrap().full),
        output_of("sw_vers", &["-productVersion"])
    );
    assert_eq!(macosx.build, output_of("sw_vers", &["-buildVersion"]));
}

#[test]
fn the_release_is_darwins() {
    let release = facts().os.release.unwrap();
    assert_eq!(Some(release.full), output_of("uname", &["-r"]));
}

#[test]
fn processors_are_counted_as_the_kernel_says() {
    let processors = facts().processors;
    assert_eq!(processors.count, sysctl("hw.logicalcpu_max"));
    assert_eq!(processors.physicalcount, Some(sysctl("hw.physicalcpu_max")));
    assert_eq!(processors.cores, Some(sysctl("machdep.cpu.core_count")));
    assert_eq!(processors.models.len(), processors.count);
    let brand = output_of("sysctl", &["-n", "machdep.cpu.brand_string"]);
    assert_eq!(processors.models.first().cloned(), brand);
}

#[test]
fn each_interfaces_dhcp_server_is_what_ipconfig_says() {
    for (name, interface) in facts().networking.interfaces.unwrap() {
        let asked = Command::new("ipconfig")
            .args(["getoption", &name, "server_identifier"])
            .output()
            .unwrap();
        let server = String::from_utf8_lossy(&asked.stdout).trim().to_string();
        let expected = (!server.is_empty() && interface.known_by.ip.is_some()).then_some(server);
        // Loopback is never asked about, and never has one.
        let found = interface.known_by.dhcp.map(|server| server.to_string());
        assert_eq!(found, expected, "{name}");
    }
}

#[test]
fn the_primary_interface_is_as_ifconfig_describes_it() {
    let networking = facts().networking;
    let primary = networking.primary.unwrap();
    let described = output_of("ifconfig", &[&primary]).unwrap();
    let known_by = networking.known_by;
    if let Some(ip) = known_by.ip {
        assert!(
            described.contains(&format!("inet {ip} ")),
            "{ip} in {described}"
        );
    }
    if let Some(mac) = known_by.mac {
        assert!(
            described.contains(&format!("ether {mac}")),
            "{mac} in {described}"
        );
    }
    if let Some(mtu) = known_by.mtu {
        assert!(
            described.contains(&format!("mtu {mtu}")),
            "{mtu} in {described}"
        );
    }
}
