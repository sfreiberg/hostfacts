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
        assert!(!interface.bindings.is_empty(), "{name}");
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
