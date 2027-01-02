use std::collections::BTreeSet;
use std::net::Ipv4Addr;

use super::*;

/// What a PowerShell command prints, a line for each thing.
fn powershell(command: &str) -> Vec<String> {
    let printed = output_of("powershell", &["-NoProfile", "-Command", command]);
    printed
        .lines()
        .map(|line| line.trim().to_lowercase())
        .collect()
}

#[test]
fn the_kernel_release_is_in_what_ver_says() {
    // Such as `Microsoft Windows [Version 10.0.20348.2700]`.
    let release = facts().kernelrelease.unwrap();
    let ver = output_of("cmd", &["/c", "ver"]);
    assert!(ver.contains(&release), "{release} in {ver}");
}

#[test]
fn the_release_is_a_servers_year_or_a_version() {
    let os = facts().os;
    let product = os.windows.unwrap().product_name.unwrap();
    let release = os.release.unwrap().full;
    if product.contains("Server") {
        assert!(release.starts_with("20"), "{release} for {product}");
        // One that says its year says the same one.
        let says_its_year = product
            .split_whitespace()
            .any(|word| word.starts_with("20"));
        assert!(
            !says_its_year || product.contains(&release),
            "{release} for {product}"
        );
    } else {
        assert!(
            ["7", "8", "8.1", "10", "11"].contains(&release.as_str()),
            "{release}"
        );
        assert!(product.contains(&release), "{release} for {product}");
    }
}

#[test]
fn processors_are_counted_as_windows_says() {
    let processors = facts().processors;
    let told: usize = std::env::var("NUMBER_OF_PROCESSORS")
        .unwrap()
        .parse()
        .unwrap();
    // A program is told of one group's, which is all of them up to 64.
    assert!(processors.count >= told);
    assert_eq!(processors.models.len(), processors.physicalcount.unwrap());
}

#[test]
fn services_are_the_ones_the_registry_has_that_stay() {
    // Services of their own or sharing a process, without the copies made for
    // whoever signs in.
    let mut expected = powershell(
        "Get-ChildItem HKLM:\\SYSTEM\\CurrentControlSet\\Services | \
         Where-Object { $kind = $_.GetValue('Type'); \
         ($kind -band 0x30) -ne 0 -and ($kind -band 0x80) -eq 0 } | \
         ForEach-Object { $_.PSChildName }",
    );
    expected.sort();
    let mut services: Vec<String> = facts().services.unwrap();
    services
        .iter_mut()
        .for_each(|service| *service = service.to_lowercase());
    services.sort();
    assert_eq!(services, expected);
    assert!(services.contains(&"eventlog".to_string()));
}

#[test]
fn the_primary_interface_is_the_one_windows_routes_by() {
    // The interface and the address Windows would send from to reach another
    // network, which is what the default route decides.
    let route = powershell(
        "$route = @(Find-NetRoute -RemoteIPAddress 192.0.2.1)[0]; \
         $route.InterfaceAlias; $route.IPAddress",
    );
    let [interface, address] = route.as_slice() else {
        // A host with no way out.
        return;
    };
    let networking = facts().networking;
    assert_eq!(networking.primary.unwrap().to_lowercase(), *interface);
    let sends_from = networking.known_by.ip.map(|ip| ip.to_string());
    assert_eq!(sends_from.as_deref(), Some(address.as_str()));
}

#[test]
fn the_default_route_leaves_by_the_primary_interface() {
    // The default route with the least to pay, counting the interface's own
    // cost, as Windows chooses between them.
    let routes = powershell(
        "Get-NetRoute -AddressFamily IPv4 | \
         Where-Object { $_.DestinationPrefix -eq '0.0.0.0/0' } | \
         Sort-Object { $_.RouteMetric + $_.InterfaceMetric } | \
         Select-Object -First 1 -ExpandProperty InterfaceAlias",
    );
    let Some(interface) = routes.first().filter(|interface| !interface.is_empty()) else {
        return;
    };
    assert_eq!(
        facts().networking.primary.unwrap().to_lowercase(),
        *interface
    );
}

#[test]
fn the_dhcp_servers_are_the_ones_windows_names() {
    // Each adapter that's on and was given its address says who gave it. One
    // that asked and got no answer names an address that's no host's.
    let named = powershell(
        "Get-CimInstance Win32_NetworkAdapterConfiguration \
         -Filter 'IPEnabled = True AND DHCPEnabled = True' | \
         ForEach-Object { $_.DHCPServer }",
    );
    let servers = named
        .iter()
        .filter_map(|server| server.parse::<Ipv4Addr>().ok());
    let servers: BTreeSet<Ipv4Addr> = servers.filter(|server| !server.is_broadcast()).collect();
    let interfaces = facts().networking.interfaces.unwrap();
    let found = interfaces
        .into_values()
        .filter_map(|interface| interface.known_by.dhcp);
    assert_eq!(found.collect::<BTreeSet<Ipv4Addr>>(), servers);
}

#[test]
fn an_interface_is_not_known_by_a_privacy_address_when_it_has_one_that_lasts() {
    // Each address a router gave the start of, by its interface, and whether
    // Windows made up the rest at random, as it does for the ones it replaces.
    let listed = powershell(
        "Get-NetIPAddress -AddressFamily IPv6 | \
         Where-Object { $_.PrefixOrigin -eq 'RouterAdvertisement' } | \
         ForEach-Object { $_.InterfaceAlias + '|' + $_.IPAddress + '|' + $_.SuffixOrigin }",
    );
    for (name, interface) in facts().networking.interfaces.unwrap() {
        let Some(known_by) = interface.known_by.ip6 else {
            continue;
        };
        let addresses = listed.iter().filter_map(|line| {
            let mut parts = line.split('|');
            let own = parts.next()? == name.to_lowercase();
            let address: std::net::Ipv6Addr = parts.next()?.parse().ok()?;
            own.then(|| (address, parts.next() == Some("random")))
        });
        let addresses: Vec<_> = addresses.collect();
        let is_privacy = addresses.contains(&(known_by, true));
        let mut lasting = addresses.iter().filter(|(_, random)| !random);
        let another_lasts = lasting.any(|(address, _)| reaches(IpAddr::V6(*address)));
        assert!(!(is_privacy && another_lasts), "{known_by} on {name}");
    }
}

#[test]
fn the_primary_interfaces_address_is_one_ipconfig_lists() {
    let known_by = facts().networking.known_by;
    let listed = output_of("ipconfig", &[]);
    if let Some(ip) = known_by.ip {
        assert!(listed.contains(&ip.to_string()), "{ip} in {listed}");
    }
}

#[test]
fn the_architecture_is_the_processors_own() {
    let recorded = std::env::var("PROCESSOR_ARCHITEW6432")
        .or_else(|_| std::env::var("PROCESSOR_ARCHITECTURE"))
        .unwrap();
    let expected = if recorded.eq_ignore_ascii_case("ARM64") {
        "arm64"
    } else {
        "x86_64"
    };
    assert_eq!(facts().os.architecture.unwrap(), expected);
}

#[test]
fn what_is_mounted_is_not_listed_yet() {
    let facts = facts();
    assert_eq!(facts.mountpoints, None);
    assert_eq!(facts.filesystems, None);
    assert_eq!(facts.errors, []);
}

#[test]
fn the_kind_of_machine_is_told_by_the_model_windows_gives() {
    let facts = facts();
    let system = "$s = Get-CimInstance Win32_ComputerSystem; $s.Manufacturer; $s.Model";
    let [manufacturer, model] = &powershell(system)[..] else {
        panic!("Windows didn't say who made the machine and what it is");
    };
    let hyperv = manufacturer.starts_with("microsoft") && model.starts_with("virtual machine");
    assert_eq!(facts.virtualization.as_str() == "hyperv", hyperv, "{model}");
    if hyperv {
        assert!(facts.is_virtual);
    }
}

#[test]
fn what_the_host_runs_inside_agrees_with_its_kind() {
    use hostfacts::Virtualization::{
        Ahv, Gce, HyperV, Kvm, OpenStack, Physical, VirtualBox, Vmware,
    };

    let facts = facts();
    let inside = facts.hypervisors.unwrap_or_default();
    let kind = facts.virtualization;
    assert_eq!(inside.hyperv.is_some(), kind == HyperV);
    assert_eq!(inside.vmware.is_some(), kind == Vmware);
    assert_eq!(inside.virtualbox.is_some(), kind == VirtualBox);
    assert_eq!(
        inside.kvm.is_some(),
        [Kvm, Gce, OpenStack, Ahv].contains(&kind)
    );
    if kind == Physical {
        assert!(inside.is_empty());
    }
}

#[test]
fn the_timezone_is_one_of_the_names_windows_has_for_it() {
    let zone = facts().timezone.unwrap().to_lowercase();
    let names = "[TimeZoneInfo]::Local.StandardName; [TimeZoneInfo]::Local.DaylightName";
    assert!(powershell(names).contains(&zone), "{zone}");
}
