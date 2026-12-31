use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv6Addr};
use std::sync::mpsc;
use std::time::Duration;

use dns_lookup::{AddrInfoHints, getaddrinfo};
use serde::Serialize;
use sysinfo::{IpNetwork, MacAddr};

/// The host's names and every address it has.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Networking {
    /// The short name, in lower case.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    /// The name with its domain.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fqdn: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    /// Every address, in order, without the ones that only mean something on the
    /// host or its own link. Left out if the interfaces couldn't be listed, which
    /// the facts' `errors` then say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub addresses: Option<Vec<String>>,
    /// Each interface that has such an address, by name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interfaces: Option<Vec<Interface>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Interface {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mac: Option<String>,
    /// Each address with the size of its network, such as `192.168.0.5/24`.
    pub addresses: Vec<String>,
}

/// How long the resolver gets before the host is left with its short name.
const FQDN_LOOKUP_LIMIT: Duration = Duration::from_secs(2);

/// The part of a hostname before the first dot, which is what hosts are called. It's
/// in lower case, as names are in DNS, so it's spelled the same as the `fqdn`.
pub fn short_name(hostname: &str) -> String {
    hostname
        .split('.')
        .next()
        .unwrap_or(hostname)
        .to_lowercase()
}

/// What the resolver calls this host, as `hostname -f` finds out. It can hang on a
/// broken resolver, so it gets its own thread and a time limit. A lookup that runs
/// out of time is left to finish by itself, as there's no way to stop one.
pub(crate) fn canonical_name(hostname: &str) -> Option<String> {
    let (sender, receiver) = mpsc::channel();
    let hostname = hostname.to_string();
    std::thread::spawn(move || {
        let hints = AddrInfoHints {
            flags: crate::platform::AI_CANONNAME,
            address: 0,
            socktype: 0,
            protocol: 0,
        };
        let found = getaddrinfo(Some(&hostname), None, Some(hints))
            .ok()
            .and_then(|mut found| found.find_map(|info| info.ok()?.canonname));
        sender.send(found).ok();
    });
    receiver.recv_timeout(FQDN_LOOKUP_LIMIT).ok().flatten()
}

/// An interface as the system lists it: its name, its hardware address and each
/// address it has.
pub(crate) type Listed<'a> = (String, MacAddr, &'a [IpNetwork]);

pub(crate) fn gather(
    interfaces: Option<Vec<Listed<'_>>>,
    privacy: &BTreeSet<Ipv6Addr>,
    hostname: Option<&str>,
    canonical: Option<&str>,
) -> Networking {
    let (addresses, interfaces) = interfaces
        .map(|interfaces| addresses(interfaces.into_iter(), privacy))
        .unzip();
    let (hostname, fqdn, domain) = names(hostname, canonical);
    Networking {
        hostname,
        fqdn,
        domain,
        addresses,
        interfaces,
    }
}

/// The host's names, as facter calls them: `hostname` is the short name, `fqdn` the
/// name with its domain, and `domain` the rest. The resolver's answer only counts
/// if it's this host's name with a domain, as it can know the host by another, such
/// as `localhost.localdomain`. Without one, a hostname that already has dots in it
/// is its own fully qualified name.
fn names(
    hostname: Option<&str>,
    canonical: Option<&str>,
) -> (Option<String>, Option<String>, Option<String>) {
    let short = hostname.map(short_name);
    let spelled = |name: &str| name.trim_end_matches('.').to_lowercase();
    let domain_of = |name: &str| {
        let rest = name.strip_prefix(short.as_deref()?)?;
        let domain = rest.strip_prefix('.')?;
        (!domain.is_empty()).then(|| domain.to_string())
    };
    let qualified = [canonical, hostname]
        .into_iter()
        .flatten()
        .map(spelled)
        .find(|name| domain_of(name).is_some());
    let domain = qualified.as_deref().and_then(domain_of);
    // With no hostname to hold it against, the resolver's answer is all there is.
    let unchecked = || canonical.filter(|_| short.is_none()).map(spelled);
    let fqdn = qualified.or_else(|| short.clone()).or_else(unchecked);
    (short, fqdn, domain)
}

/// Loopback is the same everywhere. Link-local addresses are plentiful and can change
/// with each reboot or VPN connection, and privacy addresses are replaced about daily, so
/// whoever keeps a history would record every change.
fn lasting(address: IpAddr, privacy: &BTreeSet<Ipv6Addr>) -> bool {
    let passing = match address {
        IpAddr::V4(address) => address.is_link_local(),
        IpAddr::V6(address) => address.is_unicast_link_local() || privacy.contains(&address),
    };
    !address.is_loopback() && !passing
}

/// Every address this host has, and where each one is. Addresses that only mean
/// something on the host or its own link, or that won't last, are left out, along with any interface
/// that has nothing else.
fn addresses<'a>(
    interfaces: impl Iterator<Item = (String, MacAddr, &'a [IpNetwork])>,
    privacy: &BTreeSet<Ipv6Addr>,
) -> (Vec<String>, Vec<Interface>) {
    let mut addresses = BTreeSet::new();
    let mut described = BTreeMap::new();
    for (name, mac, networks) in interfaces {
        let networks: BTreeSet<String> = networks
            .iter()
            .filter(|network| lasting(network.addr, privacy))
            .inspect(|network| {
                addresses.insert(network.addr.to_string());
            })
            .map(ToString::to_string)
            .collect();
        if !networks.is_empty() {
            let interface = Interface {
                name: name.clone(),
                mac: (!mac.is_unspecified()).then(|| mac.to_string()),
                addresses: networks.into_iter().collect(),
            };
            described.insert(name, interface);
        }
    }
    (
        addresses.into_iter().collect(),
        described.into_values().collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(hostname: Option<&str>, canonical: Option<&str>) -> [Option<String>; 3] {
        let (hostname, fqdn, domain) = names(hostname, canonical);
        [hostname, fqdn, domain]
    }

    fn all(hostname: &str, fqdn: &str, domain: Option<&str>) -> [Option<String>; 3] {
        [Some(hostname), Some(fqdn), domain].map(|name| name.map(String::from))
    }

    #[test]
    fn names_follow_facter() {
        assert_eq!(
            named(Some("web-1"), Some("web-1.example.com")),
            all("web-1", "web-1.example.com", Some("example.com"))
        );

        // A hostname that was set fully qualified is its own answer, and every
        // name is spelled one way.
        assert_eq!(
            named(Some("Web-1.Example.com"), None),
            all("web-1", "web-1.example.com", Some("example.com"))
        );

        // Nothing from the resolver, and nothing to add.
        assert_eq!(
            named(Some("web-1"), Some("web-1")),
            all("web-1", "web-1", None)
        );
        assert_eq!(named(Some("web-1"), None), all("web-1", "web-1", None));

        // The resolver knows the host by another name, which isn't this one's.
        assert_eq!(
            named(Some("web-1"), Some("alias.example.net.")),
            all("web-1", "web-1", None)
        );
        assert_eq!(
            named(Some("web-1"), Some("localhost.localdomain")),
            all("web-1", "web-1", None)
        );
        assert_eq!(
            named(Some("web-1"), Some("WEB-1.Example.com.")),
            all("web-1", "web-1.example.com", Some("example.com"))
        );

        assert_eq!(named(None, None), [None, None, None]);

        // A host that won't say its name is taken at the resolver's word.
        assert_eq!(
            named(None, Some("Web-1.example.com.")),
            [None, Some("web-1.example.com".to_string()), None]
        );
    }

    fn network(text: &str) -> IpNetwork {
        let (addr, prefix) = text.split_once('/').unwrap();
        IpNetwork {
            addr: addr.parse().unwrap(),
            prefix: prefix.parse().unwrap(),
        }
    }

    fn interface(name: &str, mac: Option<&str>, addresses: &[&str]) -> Interface {
        Interface {
            name: name.to_string(),
            mac: mac.map(String::from),
            addresses: addresses
                .iter()
                .map(|address| (*address).to_string())
                .collect(),
        }
    }

    #[test]
    fn lists_every_address_and_where_it_is() {
        let mac: MacAddr = "aa:bb:cc:dd:ee:ff".parse().unwrap();
        let wired = [network("192.168.0.5/24"), network("fd00::5/64")];
        let wifi = [network("10.0.0.9/16")];
        let interfaces: [(String, MacAddr, &[IpNetwork]); 2] = [
            ("wifi0".to_string(), MacAddr::UNSPECIFIED, &wifi),
            ("eth0".to_string(), mac, &wired),
        ];

        let (addresses, interfaces) = addresses(interfaces.into_iter(), &BTreeSet::new());

        assert_eq!(addresses, ["10.0.0.9", "192.168.0.5", "fd00::5"]);
        assert_eq!(
            interfaces,
            [
                interface(
                    "eth0",
                    Some("aa:bb:cc:dd:ee:ff"),
                    &["192.168.0.5/24", "fd00::5/64"]
                ),
                interface("wifi0", None, &["10.0.0.9/16"]),
            ]
        );
    }

    #[test]
    fn loopback_and_interfaces_with_no_address_are_left_out() {
        let loopback = [network("127.0.0.1/8"), network("::1/128")];
        let interfaces: [(String, MacAddr, &[IpNetwork]); 2] = [
            ("lo".to_string(), MacAddr::UNSPECIFIED, &loopback),
            ("eth1".to_string(), MacAddr::UNSPECIFIED, &[]),
        ];

        let (addresses, interfaces) = addresses(interfaces.into_iter(), &BTreeSet::new());

        assert!(addresses.is_empty());
        assert!(interfaces.is_empty());
    }

    #[test]
    fn link_local_addresses_are_left_out() {
        let tunnel = [network("fe80::1/64"), network("169.254.3.4/16")];
        let wired = [network("fe80::2/64"), network("192.168.0.5/24")];
        let interfaces: [(String, MacAddr, &[IpNetwork]); 2] = [
            ("utun0".to_string(), MacAddr::UNSPECIFIED, &tunnel),
            ("eth0".to_string(), MacAddr::UNSPECIFIED, &wired),
        ];

        let (addresses, interfaces) = addresses(interfaces.into_iter(), &BTreeSet::new());

        assert_eq!(addresses, ["192.168.0.5"]);
        assert_eq!(interfaces, [interface("eth0", None, &["192.168.0.5/24"])]);
    }

    #[test]
    fn an_address_on_two_interfaces_is_listed_once() {
        let shared = [network("10.0.0.1/24")];
        let interfaces: [(String, MacAddr, &[IpNetwork]); 2] = [
            ("eth0".to_string(), MacAddr::UNSPECIFIED, &shared),
            ("eth1".to_string(), MacAddr::UNSPECIFIED, &shared),
        ];

        let (addresses, _) = addresses(interfaces.into_iter(), &BTreeSet::new());

        assert_eq!(addresses, ["10.0.0.1"]);
    }

    #[test]
    fn privacy_addresses_are_left_out() {
        let wired = [network("2001:db8::1/64"), network("2001:db8::abcd/64")];
        let interfaces: [(String, MacAddr, &[IpNetwork]); 1] =
            [("eth0".to_string(), MacAddr::UNSPECIFIED, &wired)];
        let privacy = BTreeSet::from(["2001:db8::abcd".parse().unwrap()]);

        let (addresses, interfaces) = addresses(interfaces.into_iter(), &privacy);

        assert_eq!(addresses, ["2001:db8::1"]);
        assert_eq!(interfaces, [interface("eth0", None, &["2001:db8::1/64"])]);
    }

    #[test]
    fn a_host_whose_interfaces_could_not_be_listed_has_neither() {
        let networking = gather(None, &BTreeSet::new(), Some("web-1"), None);
        assert_eq!(networking.addresses, None);
        assert_eq!(networking.interfaces, None);
        assert_eq!(networking.hostname.as_deref(), Some("web-1"));

        // One that has none says so.
        let networking = gather(Some(Vec::new()), &BTreeSet::new(), Some("web-1"), None);
        assert_eq!(networking.addresses, Some(Vec::new()));
        assert_eq!(networking.interfaces, Some(Vec::new()));
    }
}
