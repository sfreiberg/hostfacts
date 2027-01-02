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
    let printed = output_of("lscpu", &[]);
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
fn the_primary_interface_is_the_one_the_kernel_routes_by() {
    // Such as `192.0.2.1 via 10.0.0.1 dev eth0 src 10.0.0.5 uid 1000`, which
    // follows every rule the kernel routes by. A host with no way out has no
    // such route, and `ip` fails.
    let (found, route) = ran("ip", &["route", "get", "192.0.2.1"]);
    if !found {
        return;
    }
    let after = |word: &str| {
        let mut words = route.split_whitespace();
        words.by_ref().find(|found| *found == word)?;
        words.next()
    };
    let networking = facts().networking;
    let primary = networking.primary.unwrap();
    assert_eq!(Some(primary.as_str()), after("dev"));
    // The host is known by the address it sends from, where the interface it
    // leaves by is the one that has it.
    let source: IpAddr = after("src").unwrap().parse().unwrap();
    let interfaces = networking.interfaces.unwrap();
    if interfaces[&primary].addresses().any(|has| has == source) {
        assert_eq!(networking.known_by.ip.map(IpAddr::V4), Some(source));
    }
}

#[test]
fn an_interface_is_not_known_by_a_privacy_address_when_it_has_one_that_lasts() {
    // Such as `2: eth0    inet6 2001:db8::1c2d/64 scope global temporary dynamic`.
    let listed = output_of("ip", &["-6", "-o", "addr", "show"]);
    for (name, interface) in facts().networking.interfaces.unwrap() {
        let Some(known_by) = interface.known_by.ip6 else {
            continue;
        };
        let addresses = listed.lines().filter_map(|line| {
            let mut words = line.split_whitespace();
            let own = words.nth(1)? == name && words.next()? == "inet6";
            let address = words.next()?.split('/').next()?;
            let address: std::net::Ipv6Addr = address.parse().ok()?;
            own.then(|| (address, words.any(|word| word == "temporary")))
        });
        let addresses: Vec<_> = addresses.collect();
        let is_privacy = addresses.contains(&(known_by, true));
        let mut lasting = addresses.iter().filter(|(_, temporary)| !temporary);
        let another_lasts = lasting.any(|(address, _)| reaches(IpAddr::V6(*address)));
        assert!(!(is_privacy && another_lasts), "{known_by} on {name}");
    }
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
        let links = output_of("ip", &["-o", "link", "show"]);
        // Such as `2: eth0: <BROADCAST,...`.
        let start = format!("{number}: ");
        let Some(link) = links.lines().find(|link| link.starts_with(&start)) else {
            continue;
        };
        let name = link.split(": ").nth(1).unwrap().split('@').next().unwrap();
        let kept = std::fs::read_to_string(lease.path()).unwrap();
        let value = |name: &str| kept.lines().find_map(|line| line.strip_prefix(name));
        // A lease for an address the interface no longer has was left behind.
        let given: Option<IpAddr> = value("ADDRESS=").and_then(|given| given.parse().ok());
        let current =
            given.is_some_and(|given| interfaces[name].addresses().any(|has| has == given));
        let server = value("SERVER_ADDRESS=").filter(|_| current);
        let found = interfaces[name]
            .known_by
            .dhcp
            .map(|server| server.to_string());
        assert_eq!(found.as_deref(), server, "{name}");
    }
}

#[test]
fn each_interface_has_the_addresses_ip_lists() {
    let listed = output_of("ip", &["-o", "addr", "show"]);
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

#[test]
fn the_filesystems_are_ones_the_kernel_keeps_on_disks() {
    // Such as `nodev	sysfs` for one that isn't, and `	ext4` for one that is.
    let known = std::fs::read_to_string("/proc/filesystems").unwrap();
    let on_disks: Vec<&str> = known
        .lines()
        .filter(|line| !line.starts_with("nodev"))
        .map(str::trim)
        .collect();
    // A kernel with none built in and none loaded says nothing.
    let filesystems = facts().filesystems.unwrap_or_default();
    for filesystem in filesystems.split(',').filter(|name| !name.is_empty()) {
        assert!(on_disks.contains(&filesystem), "{filesystem}");
    }
    assert_eq!(
        filesystems.is_empty(),
        on_disks.iter().all(|name| *name == "fuseblk")
    );
}

#[test]
fn the_kind_of_machine_is_the_one_systemd_detects() {
    let facts = facts();
    // It names what it detects, or prints `none` and fails. Anything else
    // is no answer to compare with.
    let (named, detected) = ran("systemd-detect-virt", &[]);
    assert_eq!(named, detected != "none", "{detected}");
    assert!(!detected.is_empty());
    assert_eq!(facts.is_virtual, named, "{detected}");
    // Its names for the kinds that facter has one name for too.
    let named = [
        ("microsoft", "hyperv"),
        ("wsl", "wsl"),
        ("vmware", "vmware"),
        ("oracle", "virtualbox"),
        ("docker", "docker"),
        ("lxc", "lxc"),
        ("podman", "podman"),
        ("systemd-nspawn", "systemd_nspawn"),
    ];
    if let Some((_, kind)) = named.iter().find(|(name, _)| *name == detected) {
        assert_eq!(facts.virtualization.as_str(), *kind);
    }
}

#[test]
fn what_the_host_runs_inside_agrees_with_its_kind() {
    use hostfacts::Virtualization::{Docker, HyperV, Physical, VirtualBox, Vmware};

    let facts = facts();
    let inside = facts.hypervisors.unwrap_or_default();
    // A host in a container is given the container's kind, and is inside
    // its machine's hypervisor as well, so these only go one way.
    match facts.virtualization {
        HyperV => assert!(inside.hyperv.is_some()),
        Vmware => assert!(inside.vmware.is_some()),
        VirtualBox => assert!(inside.virtualbox.is_some()),
        Docker => assert!(inside.docker.is_some()),
        // A physical machine in no container is inside nothing.
        Physical => assert!(inside.is_empty()),
        _ => {}
    }
    assert_eq!(inside.docker.is_some(), facts.virtualization == Docker);
}

#[test]
fn the_load_is_what_the_kernel_says() {
    // The longest of the three changes too slowly to differ in the moment
    // between reading one and the other.
    let load = facts().load_averages.unwrap();
    let kernels = std::fs::read_to_string("/proc/loadavg").unwrap();
    let kernels: f64 = kernels.split_whitespace().nth(2).unwrap().parse().unwrap();
    assert!((load.fifteen - kernels).abs() < 0.5, "{kernels}");
}

#[test]
fn the_host_has_been_up_as_long_as_its_first_process() {
    // Which `ps` works out too, on a machine and in a container alike. The
    // two are asked moments apart.
    let first_process: i64 = output_of("ps", &["-o", "etimes=", "-p", "1"])
        .parse()
        .unwrap();
    let up = i64::try_from(facts().system_uptime.unwrap().seconds).unwrap();
    assert!((up - first_process).abs() < 60, "{up} and {first_process}");
}
