use super::*;

fn sysctl(name: &str) -> usize {
    output_of("sysctl", &["-n", name]).parse().unwrap()
}

#[test]
fn the_version_and_build_are_what_sw_vers_says() {
    let macosx = facts().os.macosx.unwrap();
    assert_eq!(
        macosx.version.unwrap().full,
        output_of("sw_vers", &["-productVersion"])
    );
    assert_eq!(
        macosx.build.unwrap(),
        output_of("sw_vers", &["-buildVersion"])
    );
}

#[test]
fn the_release_is_darwins() {
    let release = facts().os.release.unwrap();
    assert_eq!(release.full, output_of("uname", &["-r"]));
}

#[test]
fn processors_are_counted_as_the_kernel_says() {
    let processors = facts().processors;
    assert_eq!(processors.count, sysctl("hw.logicalcpu_max"));
    assert_eq!(processors.physicalcount, Some(sysctl("hw.physicalcpu_max")));
    assert_eq!(processors.cores, Some(sysctl("machdep.cpu.core_count")));
    assert_eq!(processors.models.len(), processors.count);
    let brand = output_of("sysctl", &["-n", "machdep.cpu.brand_string"]);
    assert_eq!(processors.models.first(), Some(&brand));
}

#[test]
fn each_interfaces_dhcp_server_is_what_ipconfig_says() {
    for (name, interface) in facts().networking.interfaces.unwrap() {
        // It fails for an interface with no lease, and prints nothing.
        let (_, server) = ran("ipconfig", &["getoption", &name, "server_identifier"]);
        let expected = (!server.is_empty() && interface.known_by.ip.is_some()).then_some(server);
        // Loopback is never asked about, and never has one.
        let found = interface.known_by.dhcp.map(|server| server.to_string());
        assert_eq!(found, expected, "{name}");
    }
}

#[test]
fn the_primary_interface_is_as_ifconfig_describes_it() {
    let networking = facts().networking;
    // A host with no way out has none.
    let Some(primary) = networking.primary else {
        return;
    };
    let described = output_of("ifconfig", &[&primary]);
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

#[test]
fn a_mac_is_virtual_when_its_kernel_says_so() {
    let facts = facts();
    // An old kernel doesn't say, and then there's nothing to compare with.
    let (said, present) = ran("sysctl", &["-n", "kern.hv_vmm_present"]);
    if !said {
        return;
    }
    let guest = present != "0";
    assert_eq!(facts.is_virtual, guest, "{}", facts.virtualization);
    assert_eq!(facts.virtualization.as_str() == "physical", !guest);
}

#[test]
fn a_mac_has_been_up_since_the_kernel_says_it_started() {
    // Such as `{ sec = 1798761600, usec = 0 } Fri Jan  1 00:00:00 2027`.
    let started = output_of("sysctl", &["-n", "kern.boottime"]);
    let started = started.split("sec = ").nth(1).unwrap();
    let started: i64 = started.split(',').next().unwrap().parse().unwrap();
    let now: i64 = output_of("date", &["+%s"]).parse().unwrap();
    let up = i64::try_from(facts().system_uptime.unwrap().seconds).unwrap();
    // The two are asked moments apart.
    assert!((now - started - up).abs() < 60, "{up} since {started}");
}
