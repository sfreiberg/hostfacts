//! Checks the facts against what the system's own tools say of this host. A test
//! whose tool isn't installed, as in a small container, has nothing to compare
//! with and passes.

use std::io::ErrorKind;
use std::process::Command;

use hostfacts::{Facts, Fqdn};

fn facts() -> Facts {
    hostfacts::gather_with(Fqdn::Skip).unwrap()
}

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
        for binding in interface.bindings.into_iter().flatten() {
            let mask = u32::from(binding.netmask);
            let network = u32::from(binding.address) & mask;
            assert_eq!(u32::from(binding.network), network, "{name}");
        }
        for binding in interface.bindings6.into_iter().flatten() {
            let mask = u128::from(binding.netmask);
            let network = u128::from(binding.address) & mask;
            assert_eq!(u128::from(binding.network), network, "{name}");
            assert!(!binding.scope6.is_empty(), "{name}");
        }
    }
}

#[cfg(unix)]
mod unix {
    use super::*;

    #[test]
    fn the_kernel_is_what_uname_says() {
        let facts = facts();
        let (Some(kernel), Some(release)) =
            (output_of("uname", &["-s"]), output_of("uname", &["-r"]))
        else {
            return;
        };
        assert_eq!(facts.kernel, kernel);
        assert_eq!(facts.kernelrelease.unwrap(), release);
    }

    #[test]
    fn the_architecture_is_what_uname_says_spelled_one_way() {
        let Some(machine) = output_of("uname", &["-m"]) else {
            return;
        };
        let expected = match machine.as_str() {
            "aarch64" | "arm64" => "arm64",
            "amd64" | "x86_64" => "x86_64",
            other => other,
        };
        assert_eq!(facts().os.architecture.unwrap(), expected);
    }

    #[test]
    fn the_hostname_is_the_systems_short_name() {
        let Some(hostname) = output_of("hostname", &[]) else {
            return;
        };
        let short = hostname.to_lowercase();
        let short = short.split('.').next().unwrap().to_string();
        assert_eq!(facts().networking.hostname.unwrap(), short);
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;

    /// One of the values `lscpu` prints, by its label. It indents some of them.
    fn lscpu(printed: &str, label: &str) -> Option<usize> {
        let line = printed
            .lines()
            .find(|line| line.trim_start().starts_with(label))?;
        line.split(':').nth(1)?.trim().parse().ok()
    }

    #[test]
    fn processors_are_made_up_as_lscpu_says() {
        let Some(printed) = output_of("lscpu", &[]) else {
            return;
        };
        let processors = facts().processors;
        assert_eq!(Some(processors.count), lscpu(&printed, "CPU(s):"));
        assert_eq!(processors.physicalcount, lscpu(&printed, "Socket(s):"));
        assert_eq!(processors.cores, lscpu(&printed, "Core(s) per socket:"));
        assert_eq!(processors.threads, lscpu(&printed, "Thread(s) per core:"));
    }

    #[test]
    fn each_processor_the_kernel_names_has_a_model() {
        let described = std::fs::read_to_string("/proc/cpuinfo").unwrap();
        let named = described
            .lines()
            .filter(|line| line.starts_with("model name"))
            .count();
        // Some Arm kernels name none.
        if named > 0 {
            let processors = facts().processors;
            assert_eq!(processors.models.len(), named);
            assert_eq!(processors.count, named);
        }
    }

    #[test]
    fn the_distribution_is_what_os_release_says() {
        let files = ["/etc/os-release", "/usr/lib/os-release"];
        let Some(described) = files
            .iter()
            .find_map(|file| std::fs::read_to_string(file).ok())
        else {
            return;
        };
        let field = |name: &str| {
            let line = described.lines().find(|line| line.starts_with(name))?;
            Some(line.split_once('=')?.1.trim_matches('"').to_string())
        };
        let os = facts().os;
        let distro = os.distro.unwrap();
        assert_eq!(distro.description, field("PRETTY_NAME="));
        assert_eq!(distro.codename, field("VERSION_CODENAME="));
        assert_eq!(os.release.map(|release| release.full), field("VERSION_ID="));
        // One that says what it is has a name of its own, and is in a family.
        if field("NAME=").is_some() {
            assert!(!os.name.is_empty() && os.name != "Linux", "{}", os.name);
            assert!(
                !os.family.is_empty() && os.family != "Linux",
                "{}",
                os.family
            );
        }
    }

    #[test]
    fn the_primary_interface_has_the_default_route() {
        // Such as `default via 10.0.0.1 dev eth0 proto dhcp metric 100`.
        let Some(routes) = output_of("ip", &["route", "show", "default"]) else {
            return;
        };
        let Some(route) = routes.lines().next() else {
            return;
        };
        let mut words = route.split_whitespace();
        let interface = words
            .by_ref()
            .skip_while(|word| *word != "dev")
            .nth(1)
            .unwrap();
        assert_eq!(facts().networking.primary.as_deref(), Some(interface));
    }

    #[test]
    fn a_dhcp_server_is_an_address_on_the_interfaces_own_network() {
        for (name, interface) in facts().networking.interfaces.unwrap() {
            let Some(server) = interface.known_by.dhcp else {
                continue;
            };
            assert!(
                !server.is_loopback() && !server.is_unspecified(),
                "{server} for {name}"
            );
            // Only an interface with an address can have been given one.
            assert!(interface.bindings.is_some(), "{name}");
        }
    }

    #[test]
    fn an_interface_systemd_got_an_address_for_names_its_server() {
        // systemd keeps a lease for each interface it configured, by its number.
        let Ok(leases) = std::fs::read_dir("/run/systemd/netif/leases") else {
            return;
        };
        let interfaces = facts().networking.interfaces.unwrap();
        for lease in leases.filter_map(Result::ok) {
            let number = lease.file_name().to_string_lossy().into_owned();
            let Some(links) = output_of("ip", &["-o", "link", "show"]) else {
                return;
            };
            // Such as `2: eth0: <BROADCAST,...`.
            let start = format!("{number}: ");
            let Some(link) = links.lines().find(|link| link.starts_with(&start)) else {
                continue;
            };
            let name = link.split(": ").nth(1).unwrap().split('@').next().unwrap();
            let kept = std::fs::read_to_string(lease.path()).unwrap();
            let server = kept
                .lines()
                .find_map(|line| line.strip_prefix("SERVER_ADDRESS="));
            let found = interfaces[name]
                .known_by
                .dhcp
                .map(|server| server.to_string());
            assert_eq!(found.as_deref(), server, "{name}");
        }
    }

    #[test]
    fn each_interface_has_the_addresses_ip_lists() {
        let Some(listed) = output_of("ip", &["-o", "addr", "show"]) else {
            return;
        };
        // Such as `2: eth0    inet 10.0.0.5/24 brd 10.0.0.255 scope global eth0`.
        let interfaces = facts().networking.interfaces.unwrap();
        for line in listed.lines() {
            let words: Vec<&str> = line.split_whitespace().collect();
            let (name, address) = (words[1], words[3].split('/').next().unwrap());
            let address: std::net::IpAddr = address.parse().unwrap();
            assert!(
                interfaces[name].addresses().any(|has| has == address),
                "{address} on {name}"
            );
        }
    }
}

/// The systems whose `route` says which interface the default route leaves by.
#[cfg(any(target_os = "macos", target_os = "freebsd", target_os = "netbsd"))]
mod route {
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
}

#[cfg(target_os = "macos")]
mod macos {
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
            let expected =
                (!server.is_empty() && interface.known_by.ip.is_some()).then_some(server);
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
}

#[cfg(windows)]
mod windows {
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
}
