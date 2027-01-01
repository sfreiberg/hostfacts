//! The DHCP server an interface's address came from, read from what the DHCP
//! clients keep of their leases, on Linux and the BSDs.

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The folders each DHCP client keeps its leases in on a system.
pub(crate) struct Folders<'a> {
    pub(crate) dhclient: &'a [&'a str],
    pub(crate) dhcpcd: &'a [&'a str],
}

/// Every lease the clients have kept, read once for all the interfaces.
pub(crate) struct Kept {
    /// What's in each of `dhclient`'s files, which hold every interface's leases
    /// together: `dhclient.leases`, `dhclient-eth0.lease` and the like.
    dhclient: Vec<String>,
    /// Each of `dhcpcd`'s files by name, the newest first, with the server's
    /// message that's in it.
    dhcpcd: Vec<(String, Vec<u8>)>,
}

impl Kept {
    pub(crate) fn read(folders: &Folders<'_>) -> Self {
        let within = |folders: &[&str]| -> Vec<File> {
            let files = folders.iter().flat_map(|folder| files(Path::new(folder)));
            files.collect()
        };
        let dhclient = within(folders.dhclient)
            .into_iter()
            .filter(|file| file.name.contains("dhclient") && file.name.contains(".lease"))
            .filter_map(|file| std::fs::read_to_string(file.path).ok());
        let mut dhcpcd = within(folders.dhcpcd);
        dhcpcd.retain(|file| file.name.ends_with(".lease"));
        // Those changed at the same moment stay in order of their names.
        dhcpcd.sort_by_key(|file| std::cmp::Reverse(file.changed));
        let dhcpcd = dhcpcd
            .into_iter()
            .filter_map(|file| Some((file.name, std::fs::read(file.path).ok()?)));
        Self {
            dhclient: dhclient.collect(),
            dhcpcd: dhcpcd.collect(),
        }
    }

    /// The server that gave an interface one of the addresses it has, from
    /// `dhclient`'s leases and then `dhcpcd`'s. A lease for an address the
    /// interface no longer has is one that was left behind.
    pub(crate) fn server(&self, interface: &str, addresses: &[Ipv4Addr]) -> Option<Ipv4Addr> {
        let from_dhclient = || {
            let mut files = self.dhclient.iter();
            files.find_map(|leases| dhclient_server(leases, interface, addresses))
        };
        let from_dhcpcd = || {
            let kept = self.dhcpcd.iter();
            let mut own = kept.filter(|(name, _)| is_dhcpcd_lease_of(name, interface));
            own.find_map(|(_, message)| dhcpcd_server(message, addresses))
        };
        from_dhclient().or_else(from_dhcpcd)
    }
}

struct File {
    name: String,
    path: PathBuf,
    changed: Option<SystemTime>,
}

/// Each file in a folder, in order of their names.
fn files(folder: &Path) -> Vec<File> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<File> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            Some(File {
                name: entry.file_name().to_string_lossy().into_owned(),
                path: entry.path(),
                changed: entry.metadata().and_then(|file| file.modified()).ok(),
            })
        })
        .collect();
    files.sort_by(|one, other| one.name.cmp(&other.name));
    files
}

/// The server of the newest lease for one of an interface's addresses.
/// `dhclient` writes the newest last:
///
/// ```text
/// lease {
///   interface "eth0";
///   fixed-address 10.0.0.5;
///   option dhcp-server-identifier 10.0.0.1;
/// }
/// ```
fn dhclient_server(leases: &str, interface: &str, addresses: &[Ipv4Addr]) -> Option<Ipv4Addr> {
    let of_interface = format!("interface \"{interface}\";");
    let address_after = |lease: &str, name: &str| -> Option<Ipv4Addr> {
        let (_, after) = lease.split_once(name)?;
        after.split(';').next()?.trim().parse().ok()
    };
    let leases = leases
        .split("lease {")
        .filter(|lease| lease.contains(&of_interface));
    let current = leases.filter(|lease| {
        let given = address_after(lease, "fixed-address");
        given.is_some_and(|given| addresses.contains(&given))
    });
    let servers = current.filter_map(|lease| address_after(lease, "dhcp-server-identifier"));
    servers.last()
}

/// Whether a file of `dhcpcd`'s is a lease of an interface's. It keeps one as
/// `eth0.lease`, and one for each wireless network as `wlan0-name.lease`. Before
/// its ninth version, each began with `dhcpcd-`.
fn is_dhcpcd_lease_of(file: &str, interface: &str) -> bool {
    let Some(name) = file.strip_suffix(".lease") else {
        return false;
    };
    let name = name.strip_prefix("dhcpcd-").unwrap_or(name);
    let network = name.strip_prefix(interface);
    network.is_some_and(|network| network.is_empty() || network.starts_with('-'))
}

/// The server in a lease `dhcpcd` keeps, if it gave one of these addresses. The
/// lease is the server's own message as it arrived: 236 bytes with the address
/// it gave among them, four that mark what follows, then options that each say
/// their kind and length.
fn dhcpcd_server(message: &[u8], addresses: &[Ipv4Addr]) -> Option<Ipv4Addr> {
    /// Where the address the server gave is.
    const GIVEN: std::ops::Range<usize> = 16..20;
    /// How long the message is before the mark.
    const HEADER: usize = 236;
    const OPTIONS_MARK: [u8; 4] = [99, 130, 83, 99];
    const OPTIONS: usize = HEADER + OPTIONS_MARK.len();
    const PADDING: u8 = 0;
    const END: u8 = 255;
    const SERVER: u8 = 54;

    let given: [u8; 4] = message.get(GIVEN)?.try_into().ok()?;
    if !addresses.contains(&Ipv4Addr::from(given)) || message.get(HEADER..OPTIONS)? != OPTIONS_MARK
    {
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

    const ETH0: [Ipv4Addr; 1] = [Ipv4Addr::new(10, 0, 0, 5)];

    #[test]
    fn the_newest_lease_for_an_address_the_interface_has_names_the_server() {
        let leases = "\
            lease {\n  interface \"eth0\";\n  fixed-address 10.0.0.5;\n  \
            option dhcp-server-identifier 10.0.0.1;\n}\n\
            lease {\n  interface \"eth1\";\n  fixed-address 10.9.9.5;\n  \
            option dhcp-server-identifier 10.9.9.9;\n}\n\
            lease {\n  interface \"eth0\";\n  fixed-address 10.0.0.5;\n  \
            option dhcp-server-identifier 10.0.0.2;\n}\n\
            lease {\n  interface \"eth0\";\n  fixed-address 10.0.0.77;\n  \
            option dhcp-server-identifier 10.0.0.3;\n}\n";
        assert_eq!(
            dhclient_server(leases, "eth0", &ETH0),
            Some(Ipv4Addr::new(10, 0, 0, 2))
        );
        assert_eq!(
            dhclient_server(leases, "eth1", &[Ipv4Addr::new(10, 9, 9, 5)]),
            Some(Ipv4Addr::new(10, 9, 9, 9))
        );
        // Not the one whose name this one starts.
        assert_eq!(dhclient_server(leases, "eth", &ETH0), None);
        assert_eq!(dhclient_server("", "eth0", &ETH0), None);
        let no_server = "lease {\n  interface \"eth0\";\n  fixed-address 10.0.0.5;\n}\n";
        assert_eq!(dhclient_server(no_server, "eth0", &ETH0), None);
    }

    #[test]
    fn a_lease_left_behind_names_no_server() {
        // The address is set by hand now, and the old lease is still there.
        let leases = "lease {\n  interface \"eth0\";\n  fixed-address 10.0.0.5;\n  \
                      option dhcp-server-identifier 10.0.0.1;\n}\n";
        let by_hand = [Ipv4Addr::new(192, 168, 7, 7)];
        assert_eq!(dhclient_server(leases, "eth0", &by_hand), None);
        assert_eq!(dhclient_server(leases, "eth0", &[]), None);

        let kept = message(ETH0[0], &[54, 4, 10, 0, 0, 1, 255]);
        assert_eq!(dhcpcd_server(&kept, &by_hand), None);
    }

    /// A server's message giving an address, with these options after the rest.
    fn message(given: Ipv4Addr, options: &[u8]) -> Vec<u8> {
        let mut message = vec![0; 236];
        message[16..20].copy_from_slice(&given.octets());
        message.extend([99, 130, 83, 99]);
        message.extend(options);
        message
    }

    #[test]
    fn the_servers_own_message_names_it() {
        let kept = |options: &[u8]| dhcpcd_server(&message(ETH0[0], options), &ETH0);
        // Its kind, a padding byte, the lease's length, then the server.
        assert_eq!(
            kept(&[
                53, 1, 5, 0, 51, 4, 0, 1, 81, 128, 54, 4, 192, 168, 0, 1, 255
            ]),
            Some(Ipv4Addr::new(192, 168, 0, 1))
        );
        assert_eq!(kept(&[53, 1, 5, 255]), None);
        // One that's cut short, or isn't such a message at all.
        assert_eq!(kept(&[54, 4, 192, 168]), None);
        assert_eq!(kept(&[53]), None);
        assert_eq!(kept(&[]), None);
        assert_eq!(dhcpcd_server(&[0; 300], &[Ipv4Addr::UNSPECIFIED]), None);
        assert_eq!(dhcpcd_server(&[], &ETH0), None);
    }

    #[test]
    fn dhcpcd_names_its_leases_after_the_interface() {
        assert!(is_dhcpcd_lease_of("eth0.lease", "eth0"));
        assert!(is_dhcpcd_lease_of("wlan0-Home.lease", "wlan0"));
        // As it named them before its ninth version.
        assert!(is_dhcpcd_lease_of("dhcpcd-eth0.lease", "eth0"));
        assert!(is_dhcpcd_lease_of("dhcpcd-wlan0-Home.lease", "wlan0"));
        // Another interface's, and files that aren't leases.
        assert!(!is_dhcpcd_lease_of("eth01.lease", "eth0"));
        assert!(!is_dhcpcd_lease_of("eth1.lease", "eth0"));
        assert!(!is_dhcpcd_lease_of("eth0.lease6", "eth0"));
        assert!(!is_dhcpcd_lease_of("duid", "eth0"));
    }

    /// A folder of this test's own, which is gone when the test is.
    struct Folder(PathBuf);

    impl Folder {
        fn new(test: &str) -> Self {
            let name = format!("hostfacts-{}-{test}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn kept(&self) -> Kept {
            let folder = self.0.to_str().unwrap();
            Kept::read(&Folders {
                dhclient: &[folder],
                dhcpcd: &[folder],
            })
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    #[test]
    fn leases_are_read_from_the_files_each_client_keeps() {
        let folder = Folder::new("each-client");
        let dhclient = "lease {\n  interface \"eth0\";\n  fixed-address 10.0.0.5;\n  \
                        option dhcp-server-identifier 10.0.0.1;\n}\n";
        std::fs::write(folder.0.join("dhclient.eth0.leases"), dhclient).unwrap();
        let wireless = Ipv4Addr::new(192, 168, 4, 20);
        let from_home = message(wireless, &[54, 4, 192, 168, 4, 1, 255]);
        std::fs::write(folder.0.join("wlan0-Home.lease"), from_home).unwrap();
        // Another network's lease, whose name comes first, gave another address.
        let from_cafe = message(Ipv4Addr::new(172, 16, 9, 9), &[54, 4, 172, 16, 0, 1, 255]);
        std::fs::write(folder.0.join("wlan0-Cafe.lease"), from_cafe).unwrap();
        // Not a lease of either client's.
        std::fs::write(folder.0.join("secret_key"), "not a lease").unwrap();

        let kept = folder.kept();
        assert_eq!(kept.server("eth0", &ETH0), Some(Ipv4Addr::new(10, 0, 0, 1)));
        assert_eq!(
            kept.server("wlan0", &[wireless]),
            Some(Ipv4Addr::new(192, 168, 4, 1))
        );
        // An interface with no lease, and one whose address was set by hand.
        assert_eq!(kept.server("eth1", &ETH0), None);
        assert_eq!(kept.server("eth0", &[Ipv4Addr::new(10, 0, 0, 99)]), None);
    }

    #[test]
    fn a_folder_that_is_not_there_has_no_leases() {
        let nowhere = Folders {
            dhclient: &["/no/such/folder/"],
            dhcpcd: &["/no/such/folder/"],
        };
        assert_eq!(Kept::read(&nowhere).server("eth0", &ETH0), None);
    }
}
