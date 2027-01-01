//! The DHCP server an interface's address came from.

use std::net::Ipv4Addr;

use crate::leases::Folders;

/// Where `dhclient` and `dhcpcd` keep their leases, as facter looks for them.
const FOLDERS: Folders = Folders {
    dhclient: &[
        "/var/lib/dhclient/",
        "/var/lib/dhcp/",
        "/var/lib/dhcp3/",
        "/var/lib/NetworkManager/",
        "/var/db/",
    ],
    dhcpcd: &["/var/lib/dhcpcd/", "/var/lib/dhcpcd5/", "/var/db/dhcpcd/"],
};

/// The DHCP server an interface's address came from, from whichever client got
/// it: systemd's, which keeps a file for each interface by its number,
/// `dhclient` or `dhcpcd`, or NetworkManager's own.
pub(crate) fn dhcp_server(interface: &str, _addresses: &[Ipv4Addr]) -> Option<Ipv4Addr> {
    let from_systemd = || {
        let number = std::fs::read_to_string(format!("/sys/class/net/{interface}/ifindex")).ok()?;
        let lease = format!("/run/systemd/netif/leases/{}", number.trim());
        server_address(&std::fs::read_to_string(lease).ok()?)
    };
    let from_network_manager = || {
        let ends = format!("-{interface}.lease");
        let kept = std::fs::read_dir("/var/lib/NetworkManager").ok()?;
        kept.filter_map(Result::ok).find_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let own = name.starts_with("internal") && name.ends_with(&ends);
            server_address(&std::fs::read_to_string(entry.path()).ok().filter(|_| own)?)
        })
    };
    from_systemd()
        .or_else(|| crate::leases::server(interface, &FOLDERS))
        .or_else(from_network_manager)
}

/// The server in a lease that's kept as lines of `NAME=value`.
fn server_address(lease: &str) -> Option<Ipv4Addr> {
    let line = lease
        .lines()
        .find_map(|line| line.strip_prefix("SERVER_ADDRESS="))?;
    line.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lease_kept_as_lines_names_its_server() {
        let lease = "# This is private data. Do not parse.\nADDRESS=10.0.0.5\n\
                     NETMASK=255.255.255.0\nSERVER_ADDRESS=10.0.0.1\nLIFETIME=86400\n";
        assert_eq!(server_address(lease), Some(Ipv4Addr::new(10, 0, 0, 1)));
        assert_eq!(server_address("ADDRESS=10.0.0.5\n"), None);
        assert_eq!(server_address("SERVER_ADDRESS=not an address\n"), None);
        assert_eq!(server_address(""), None);
    }

    #[test]
    fn an_interface_that_is_not_there_has_no_dhcp_server() {
        assert_eq!(dhcp_server("no-such-interface", &[]), None);
    }
}
