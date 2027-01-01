//! The DHCP server an interface's address came from, read from what the DHCP
//! clients keep of their leases, on Linux and the BSDs.

use std::net::Ipv4Addr;
use std::path::Path;

/// The folders each DHCP client keeps its leases in on a system.
pub(crate) struct Folders {
    pub(crate) dhclient: &'static [&'static str],
    pub(crate) dhcpcd: &'static [&'static str],
}

/// From `dhclient`'s leases, then `dhcpcd`'s.
pub(crate) fn server(interface: &str, folders: &Folders) -> Option<Ipv4Addr> {
    from_dhclient(interface, folders.dhclient).or_else(|| from_dhcpcd(interface, folders.dhcpcd))
}

/// `dhclient` keeps every interface's leases together, in files such as
/// `dhclient.leases` and `dhclient-eth0.lease`.
fn from_dhclient(interface: &str, folders: &[&str]) -> Option<Ipv4Addr> {
    let kept = folders.iter().flat_map(|folder| files(folder));
    let leases = kept.filter(|(name, _)| name.contains("dhclient") && name.contains(".lease"));
    let mut servers = leases
        .filter_map(|(_, path)| dhclient_server(&std::fs::read_to_string(path).ok()?, interface));
    servers.next()
}

/// `dhcpcd` keeps a file for each interface, and for each wireless network one
/// such as `wlan0-name.lease`.
fn from_dhcpcd(interface: &str, folders: &[&str]) -> Option<Ipv4Addr> {
    let wired = format!("{interface}.lease");
    let wireless = format!("{interface}-");
    let kept = folders.iter().flat_map(|folder| files(folder));
    let mut leases = kept.filter(|(name, _)| {
        *name == wired || (name.starts_with(&wireless) && name.ends_with(".lease"))
    });
    leases.find_map(|(_, path)| dhcpcd_server(&std::fs::read(path).ok()?))
}

/// Each file in a folder, by name, in order.
fn files(folder: &str) -> Vec<(String, std::path::PathBuf)> {
    let Ok(entries) = std::fs::read_dir(Path::new(folder)) else {
        return Vec::new();
    };
    let mut files: Vec<_> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            Some((
                entry.file_name().to_string_lossy().into_owned(),
                entry.path(),
            ))
        })
        .collect();
    files.sort();
    files
}

/// The server of an interface's newest lease, which `dhclient` writes last:
///
/// ```text
/// lease {
///   interface "eth0";
///   option dhcp-server-identifier 10.0.0.1;
/// }
/// ```
fn dhclient_server(leases: &str, interface: &str) -> Option<Ipv4Addr> {
    let of_interface = format!("interface \"{interface}\";");
    let leases = leases
        .split("lease {")
        .filter(|lease| lease.contains(&of_interface));
    let servers = leases.filter_map(|lease| {
        let (_, after) = lease.split_once("dhcp-server-identifier")?;
        after.split(';').next()?.trim().parse().ok()
    });
    servers.last()
}

/// The server in the lease `dhcpcd` keeps, which is the server's own message as it
/// arrived: 236 bytes, four that mark what follows, then options that each say
/// their kind and length.
fn dhcpcd_server(message: &[u8]) -> Option<Ipv4Addr> {
    /// How long the message is before the mark.
    const HEADER: usize = 236;
    const OPTIONS_MARK: [u8; 4] = [99, 130, 83, 99];
    const OPTIONS: usize = HEADER + OPTIONS_MARK.len();
    const PADDING: u8 = 0;
    const END: u8 = 255;
    const SERVER: u8 = 54;

    if message.get(HEADER..OPTIONS)? != OPTIONS_MARK {
        return None;
    }
    let mut options = message.get(OPTIONS..)?;
    loop {
        match *options.first()? {
            PADDING => options = &options[1..],
            END => return None,
            kind => {
                let length = usize::from(*options.get(1)?);
                let value = options.get(2..2 + length)?;
                if kind == SERVER {
                    let server: [u8; 4] = value.try_into().ok()?;
                    return Some(Ipv4Addr::from(server));
                }
                options = &options[2 + length..];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_lease_of_the_interface_names_the_server() {
        let leases = "\
            lease {\n  interface \"eth0\";\n  option dhcp-server-identifier 10.0.0.1;\n}\n\
            lease {\n  interface \"eth1\";\n  option dhcp-server-identifier 10.9.9.9;\n}\n\
            lease {\n  interface \"eth0\";\n  fixed-address 10.0.0.5;\n  \
            option dhcp-server-identifier 10.0.0.2;\n}\n";
        assert_eq!(
            dhclient_server(leases, "eth0"),
            Some(Ipv4Addr::new(10, 0, 0, 2))
        );
        assert_eq!(
            dhclient_server(leases, "eth1"),
            Some(Ipv4Addr::new(10, 9, 9, 9))
        );
        // Not the one whose name this one starts.
        assert_eq!(dhclient_server(leases, "eth"), None);
        assert_eq!(dhclient_server("", "eth0"), None);
        let no_server = "lease {\n  interface \"eth0\";\n  fixed-address 10.0.0.5;\n}\n";
        assert_eq!(dhclient_server(no_server, "eth0"), None);
    }

    /// A server's message with these options after what comes before them.
    fn message(options: &[u8]) -> Vec<u8> {
        let mut message = vec![0; 236];
        message.extend([99, 130, 83, 99]);
        message.extend(options);
        message
    }

    #[test]
    fn the_servers_own_message_names_it() {
        // Its kind, a padding byte, the lease's length, then the server.
        let kept = message(&[
            53, 1, 5, 0, 51, 4, 0, 1, 81, 128, 54, 4, 192, 168, 0, 1, 255,
        ]);
        assert_eq!(dhcpcd_server(&kept), Some(Ipv4Addr::new(192, 168, 0, 1)));

        assert_eq!(dhcpcd_server(&message(&[53, 1, 5, 255])), None);
        // One that's cut short, or isn't such a message at all.
        assert_eq!(dhcpcd_server(&message(&[54, 4, 192, 168])), None);
        assert_eq!(dhcpcd_server(&message(&[53])), None);
        assert_eq!(dhcpcd_server(&message(&[])), None);
        assert_eq!(dhcpcd_server(&[0; 300]), None);
        assert_eq!(dhcpcd_server(&[]), None);
    }

    #[test]
    fn a_folder_that_is_not_there_has_no_leases() {
        let nowhere = Folders {
            dhclient: &["/no/such/folder/"],
            dhcpcd: &["/no/such/folder/"],
        };
        assert_eq!(server("eth0", &nowhere), None);
    }
}
