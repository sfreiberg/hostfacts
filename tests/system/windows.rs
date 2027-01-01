use super::*;

/// What a PowerShell command prints, a line for each thing.
fn powershell(command: &str) -> Vec<String> {
    let printed = output_of("powershell", &["-NoProfile", "-Command", command]).unwrap();
    printed
        .lines()
        .map(|line| line.trim().to_lowercase())
        .collect()
}

#[test]
fn the_kernel_release_is_in_what_ver_says() {
    // Such as `Microsoft Windows [Version 10.0.20348.2700]`.
    let release = facts().kernelrelease.unwrap();
    let ver = output_of("cmd", &["/c", "ver"]).unwrap();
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
        "Get-NetRoute -DestinationPrefix 0.0.0.0/0 -ErrorAction SilentlyContinue | \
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
fn a_dhcp_server_is_one_ipconfig_names() {
    // Such as `   DHCP Server . . . . . . . . . . . : 10.0.0.1`.
    let listed = output_of("ipconfig", &["/all"]).unwrap();
    let servers: Vec<&str> = listed
        .lines()
        .filter(|line| line.trim_start().starts_with("DHCP Server"))
        .filter_map(|line| line.rsplit(": ").next())
        .map(str::trim)
        .collect();
    let interfaces = facts().networking.interfaces.unwrap();
    let found: Vec<String> = interfaces
        .into_values()
        .filter_map(|interface| interface.known_by.dhcp)
        .map(|server| server.to_string())
        .collect();
    for server in &found {
        assert!(
            servers.contains(&server.as_str()),
            "{server} in {servers:?}"
        );
    }
    // Every server it names that speaks IPv4 is some interface's.
    for server in servers
        .iter()
        .filter(|server| server.parse::<std::net::Ipv4Addr>().is_ok())
    {
        assert!(
            found.iter().any(|known| known == server),
            "{server} in {found:?}"
        );
    }
}

#[test]
fn the_primary_interfaces_address_is_one_ipconfig_lists() {
    let known_by = facts().networking.known_by;
    let listed = output_of("ipconfig", &[]).unwrap();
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
