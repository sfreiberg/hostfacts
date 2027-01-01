//! The DHCP server an interface's address came from.

use std::net::Ipv4Addr;
use std::path::Path;

use crate::leases::{Folders, Kept};

/// Where `dhclient` and `dhcpcd` keep their leases, as facter looks for them.
const FOLDERS: Folders<'static> = Folders {
    dhclient: &[
        "/var/lib/dhclient/",
        "/var/lib/dhcp/",
        "/var/lib/dhcp3/",
        "/var/lib/NetworkManager/",
        "/var/db/",
    ],
    dhcpcd: &["/var/lib/dhcpcd/", "/var/lib/dhcpcd5/", "/var/db/dhcpcd/"],
};

const NETWORK_MANAGER: &str = "/var/lib/NetworkManager";

/// Finds the DHCP server an interface's address came from, from whichever client
/// got it: systemd's, which keeps a file for each interface by its number,
/// `dhclient` or `dhcpcd`, or NetworkManager's own. The leases that aren't kept
/// by interface are read once, here.
pub(crate) fn dhcp_servers() -> impl Fn(&str, &[Ipv4Addr]) -> Option<Ipv4Addr> {
    let kept = Kept::read(&FOLDERS);
    let network_manager = network_manager_leases(Path::new(NETWORK_MANAGER));
    move |interface, addresses| {
        from_systemd(interface, addresses)
            .or_else(|| kept.server(interface, addresses))
            .or_else(|| from_network_manager(&network_manager, interface, addresses))
    }
}

fn from_systemd(interface: &str, addresses: &[Ipv4Addr]) -> Option<Ipv4Addr> {
    let number = std::fs::read_to_string(format!("/sys/class/net/{interface}/ifindex")).ok()?;
    let lease = format!("/run/systemd/netif/leases/{}", number.trim());
    server_address(&std::fs::read_to_string(lease).ok()?, addresses)
}

/// The leases NetworkManager's own client keeps, each by its file's name, such
/// as `internal-<connection>-eth0.lease`. Nothing else in the folder is read.
fn network_manager_leases(folder: &Path) -> Vec<(String, String)> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut leases: Vec<(String, String)> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let lease = name.starts_with("internal") && name.ends_with(".lease");
            Some((
                name,
                std::fs::read_to_string(entry.path())
                    .ok()
                    .filter(|_| lease)?,
            ))
        })
        .collect();
    leases.sort();
    leases
}

fn from_network_manager(
    leases: &[(String, String)],
    interface: &str,
    addresses: &[Ipv4Addr],
) -> Option<Ipv4Addr> {
    let ends = format!("-{interface}.lease");
    let mut own = leases.iter().filter(|(name, _)| name.ends_with(&ends));
    own.find_map(|(_, lease)| server_address(lease, addresses))
}

/// The server in a lease that's kept as lines of `NAME=value`, if the lease is
/// for one of these addresses. One for another address was left behind.
fn server_address(lease: &str, addresses: &[Ipv4Addr]) -> Option<Ipv4Addr> {
    let value = |name: &str| -> Option<Ipv4Addr> {
        let line = lease.lines().find_map(|line| line.strip_prefix(name))?;
        line.trim().parse().ok()
    };
    let given = value("ADDRESS=")?;
    addresses
        .contains(&given)
        .then(|| value("SERVER_ADDRESS="))?
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIVEN: [Ipv4Addr; 1] = [Ipv4Addr::new(10, 0, 0, 5)];
    const LEASE: &str = "# This is private data. Do not parse.\nADDRESS=10.0.0.5\n\
                         NETMASK=255.255.255.0\nSERVER_ADDRESS=10.0.0.1\nLIFETIME=86400\n";

    #[test]
    fn a_lease_kept_as_lines_names_its_server() {
        assert_eq!(
            server_address(LEASE, &GIVEN),
            Some(Ipv4Addr::new(10, 0, 0, 1))
        );
        // NetworkManager's newer client keeps the address and nothing else.
        assert_eq!(server_address("ADDRESS=10.0.0.5\n", &GIVEN), None);
        let unreadable = "ADDRESS=10.0.0.5\nSERVER_ADDRESS=not an address\n";
        assert_eq!(server_address(unreadable, &GIVEN), None);
        assert_eq!(server_address("", &GIVEN), None);
    }

    #[test]
    fn a_lease_for_an_address_the_interface_no_longer_has_names_no_server() {
        assert_eq!(
            server_address(LEASE, &[Ipv4Addr::new(192, 168, 7, 7)]),
            None
        );
        assert_eq!(server_address(LEASE, &[]), None);
        assert_eq!(server_address("SERVER_ADDRESS=10.0.0.1\n", &GIVEN), None);
    }

    #[test]
    fn only_network_managers_own_leases_are_read() {
        let name = format!("hostfacts-{}-network-manager", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("internal-1a2b-eth0.lease"), LEASE).unwrap();
        std::fs::write(folder.join("secret_key"), "not to be read").unwrap();
        std::fs::write(folder.join("timestamps"), "ADDRESS=10.0.0.5\n").unwrap();

        let leases = network_manager_leases(&folder);
        std::fs::remove_dir_all(&folder).unwrap();

        let names: Vec<&str> = leases.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["internal-1a2b-eth0.lease"]);
        assert_eq!(
            from_network_manager(&leases, "eth0", &GIVEN),
            Some(Ipv4Addr::new(10, 0, 0, 1))
        );
        // Another interface's, and not one whose name ends the same.
        assert_eq!(from_network_manager(&leases, "eth1", &GIVEN), None);
        assert_eq!(from_network_manager(&leases, "th0", &GIVEN), None);
        assert!(network_manager_leases(Path::new("/no/such/folder")).is_empty());
    }

    #[test]
    fn an_interface_that_is_not_there_has_no_dhcp_server() {
        assert_eq!(dhcp_servers()("no-such-interface", &GIVEN), None);
    }
}
