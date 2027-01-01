use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::sync::mpsc;
use std::time::Duration;

use dns_lookup::{AddrInfoHints, getaddrinfo};
use serde::Serialize;
use sysinfo::{IpNetwork, MacAddr};

/// The host's names, its interfaces, and the addresses it's known by, which are
/// those of its primary interface.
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
    /// The interface the host reaches other networks through.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary: Option<String>,
    /// The primary interface's own `ip`, `mac` and the rest, said again here.
    #[serde(flatten)]
    pub known_by: KnownBy,
    /// Every interface by name. Left out if they couldn't be listed, which the
    /// facts' `errors` then say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interfaces: Option<BTreeMap<String, Interface>>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Interface {
    /// Each IPv4 address it has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bindings: Option<Vec<Binding>>,
    /// Each IPv6 address it has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bindings6: Option<Vec<Binding>>,
    #[serde(flatten)]
    pub known_by: KnownBy,
}

/// The one address of each kind an interface is known by, which is the first
/// that reaches beyond the host and its own link, and what else it says of
/// itself.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct KnownBy {
    /// The DHCP server its address came from, if one did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dhcp: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ip6: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mac: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mtu: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub netmask: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub netmask6: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network6: Option<String>,
    /// How far `ip6` reaches: `global`, `site`, `link` or `host`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope6: Option<String>,
}

/// An address with the network it's in.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Binding {
    pub address: String,
    pub netmask: String,
    pub network: String,
    /// How far an IPv6 address reaches.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope6: Option<String>,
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

/// An interface as the system lists it.
pub(crate) struct Listed<'a> {
    pub(crate) name: String,
    pub(crate) mac: MacAddr,
    pub(crate) mtu: u64,
    pub(crate) networks: &'a [IpNetwork],
}

/// `dhcp_server` finds the DHCP server an interface's addresses came from, which
/// each system keeps somewhere of its own.
pub(crate) fn gather(
    interfaces: Option<Vec<Listed<'_>>>,
    hostname: Option<&str>,
    canonical: Option<&str>,
    dhcp_server: impl Fn(&str, &[Ipv4Addr]) -> Option<Ipv4Addr>,
) -> Networking {
    let (hostname, fqdn, domain) = names(hostname, canonical);
    let interfaces = interfaces.map(|interfaces| described(interfaces, &dhcp_server));
    let primary = interfaces.as_ref().and_then(|interfaces| {
        // Documentation addresses, which are routed like any other and never
        // answer. Nothing is sent to them.
        let routes = [
            route_source(SocketAddr::from((Ipv4Addr::new(192, 0, 2, 1), 9))),
            route_source(SocketAddr::from((
                Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1),
                9,
            ))),
        ];
        primary(interfaces, &routes)
    });
    let known_by = primary
        .as_ref()
        .and_then(|primary| Some(interfaces.as_ref()?.get(primary)?.known_by.clone()));
    Networking {
        hostname,
        fqdn,
        domain,
        primary,
        known_by: known_by.unwrap_or_default(),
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

/// The address the host would send from to reach another, which the system
/// works out from its routes when a socket is pointed there. Nothing is sent.
fn route_source(target: SocketAddr) -> Option<IpAddr> {
    let any: SocketAddr = match target {
        SocketAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
        SocketAddr::V6(_) => (Ipv6Addr::UNSPECIFIED, 0).into(),
    };
    let socket = UdpSocket::bind(any).ok()?;
    socket.connect(target).ok()?;
    let source = socket.local_addr().ok()?.ip();
    (!source.is_unspecified()).then_some(source)
}

/// The interface whose address the host sends from, by IPv4 if it has a route
/// and by IPv6 if not. A host with no way out is known by its first interface
/// with an address that reaches beyond itself, as facter has it.
fn primary(interfaces: &BTreeMap<String, Interface>, routes: &[Option<IpAddr>]) -> Option<String> {
    let has = |interface: &Interface, address: &str| {
        let bindings = [&interface.bindings, &interface.bindings6];
        let mut all = bindings.into_iter().flatten().flatten();
        all.any(|binding| binding.address == address)
    };
    let routed = routes.iter().flatten().find_map(|source| {
        let source = source.to_string();
        let found = interfaces
            .iter()
            .find(|(_, interface)| has(interface, &source));
        found.map(|(name, _)| name.clone())
    });
    let reaches = |interface: &Interface| {
        let bindings = [&interface.bindings, &interface.bindings6];
        let mut all = bindings.into_iter().flatten().flatten();
        all.any(|binding| !stays_near(&binding.address))
    };
    let first = || interfaces.iter().find(|(_, interface)| reaches(interface));
    routed.or_else(|| first().map(|(name, _)| name.clone()))
}

/// Every interface with its addresses, and the one of each kind it's known by.
fn described(
    interfaces: Vec<Listed<'_>>,
    dhcp_server: &impl Fn(&str, &[Ipv4Addr]) -> Option<Ipv4Addr>,
) -> BTreeMap<String, Interface> {
    let described = interfaces.into_iter().map(|listed| {
        let mut version_four = Vec::new();
        let mut version_six = Vec::new();
        // Loopback's addresses are never handed out, so nothing is asked of them.
        let given: Vec<Ipv4Addr> = listed
            .networks
            .iter()
            .filter_map(|network| match network.addr {
                IpAddr::V4(address) if !address.is_loopback() => Some(address),
                _ => None,
            })
            .collect();
        let dhcp = if given.is_empty() {
            None
        } else {
            dhcp_server(&listed.name, &given)
        };
        // The system lists them in no order, and one that changed between runs
        // would look like a change to the host.
        let mut networks: Vec<&IpNetwork> = listed.networks.iter().collect();
        networks.sort_by_key(|network| (network.addr, network.prefix));
        for network in networks {
            match network.addr {
                IpAddr::V4(address) => version_four.push(binding4(address, network.prefix)),
                IpAddr::V6(address) => version_six.push(binding6(address, network.prefix)),
            }
        }
        let four = known_by(&version_four);
        let six = known_by(&version_six);
        let interface = Interface {
            known_by: KnownBy {
                dhcp: dhcp.map(|server| server.to_string()),
                ip: four.map(|binding| binding.address.clone()),
                netmask: four.map(|binding| binding.netmask.clone()),
                network: four.map(|binding| binding.network.clone()),
                ip6: six.map(|binding| binding.address.clone()),
                netmask6: six.map(|binding| binding.netmask.clone()),
                network6: six.map(|binding| binding.network.clone()),
                scope6: six.and_then(|binding| binding.scope6.clone()),
                mac: (!listed.mac.is_unspecified()).then(|| listed.mac.to_string()),
                mtu: (listed.mtu > 0).then_some(listed.mtu),
            },
            bindings: (!version_four.is_empty()).then_some(version_four),
            bindings6: (!version_six.is_empty()).then_some(version_six),
        };
        (listed.name, interface)
    });
    described.collect()
}

/// The first address that reaches beyond the host and its link, or the first of
/// any if none does.
fn known_by(bindings: &[Binding]) -> Option<&Binding> {
    let reaching = bindings
        .iter()
        .find(|binding| !stays_near(&binding.address));
    reaching.or_else(|| bindings.first())
}

/// Whether an address only means something on the host, on its own link or
/// within its own site, which facter passes over when it has another.
fn stays_near(address: &str) -> bool {
    match address.parse() {
        Ok(IpAddr::V4(address)) => address.is_loopback() || address.is_link_local(),
        Ok(IpAddr::V6(address)) => {
            address.is_loopback() || address.is_unicast_link_local() || address.is_unique_local()
        }
        Err(_) => true,
    }
}

fn binding4(address: Ipv4Addr, prefix: u8) -> Binding {
    let mask = u32::MAX
        .checked_shl(32 - u32::from(prefix.min(32)))
        .unwrap_or(0);
    Binding {
        address: address.to_string(),
        netmask: Ipv4Addr::from(mask).to_string(),
        network: Ipv4Addr::from(u32::from(address) & mask).to_string(),
        scope6: None,
    }
}

fn binding6(address: Ipv6Addr, prefix: u8) -> Binding {
    let mask = u128::MAX
        .checked_shl(128 - u32::from(prefix.min(128)))
        .unwrap_or(0);
    Binding {
        address: address.to_string(),
        netmask: Ipv6Addr::from(mask).to_string(),
        network: Ipv6Addr::from(u128::from(address) & mask).to_string(),
        scope6: Some(scope(address)),
    }
}

/// How far an address reaches, as facter says it.
fn scope(address: Ipv6Addr) -> String {
    let segments = address.segments();
    let reach = if address.is_unicast_link_local() {
        "link"
    } else if segments[0] & 0xffc0 == 0xfec0 {
        "site"
    } else if address.is_loopback() {
        "host"
    } else {
        "global"
    };
    // An IPv4 address written as an IPv6 one, which nothing makes any more.
    let compatible = segments[..6].iter().all(|segment| *segment == 0)
        && !address.is_loopback()
        && !address.is_unspecified();
    if compatible {
        format!("compat,{reach}")
    } else {
        reach.to_string()
    }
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

    fn listed<'a>(name: &str, mac: Option<&str>, networks: &'a [IpNetwork]) -> Listed<'a> {
        Listed {
            name: name.to_string(),
            mac: mac.map_or(MacAddr::UNSPECIFIED, |mac| mac.parse().unwrap()),
            mtu: 1500,
            networks,
        }
    }

    /// A host whose addresses were all set by hand.
    fn no_dhcp(_interface: &str, _addresses: &[Ipv4Addr]) -> Option<Ipv4Addr> {
        None
    }

    fn binding(address: &str, netmask: &str, network: &str, scope6: Option<&str>) -> Binding {
        Binding {
            address: address.to_string(),
            netmask: netmask.to_string(),
            network: network.to_string(),
            scope6: scope6.map(String::from),
        }
    }

    #[test]
    fn an_interface_lists_each_address_with_its_network() {
        let wired = [
            network("192.168.0.5/24"),
            network("fe80::1/64"),
            network("2001:db8:1:2::5/64"),
        ];
        let interfaces = described(
            vec![listed("eth0", Some("aa:bb:cc:dd:ee:ff"), &wired)],
            &no_dhcp,
        );
        let eth0 = &interfaces["eth0"];

        assert_eq!(
            eth0.bindings,
            Some(vec![binding(
                "192.168.0.5",
                "255.255.255.0",
                "192.168.0.0",
                None
            )])
        );
        assert_eq!(
            eth0.bindings6,
            Some(vec![
                binding(
                    "2001:db8:1:2::5",
                    "ffff:ffff:ffff:ffff::",
                    "2001:db8:1:2::",
                    Some("global")
                ),
                binding("fe80::1", "ffff:ffff:ffff:ffff::", "fe80::", Some("link")),
            ])
        );
        // They're in order, and it's known by the ones that reach furthest.
        let known_by = &eth0.known_by;
        assert_eq!(known_by.ip.as_deref(), Some("192.168.0.5"));
        assert_eq!(known_by.netmask.as_deref(), Some("255.255.255.0"));
        assert_eq!(known_by.network.as_deref(), Some("192.168.0.0"));
        assert_eq!(known_by.ip6.as_deref(), Some("2001:db8:1:2::5"));
        assert_eq!(known_by.network6.as_deref(), Some("2001:db8:1:2::"));
        assert_eq!(known_by.scope6.as_deref(), Some("global"));
        assert_eq!(known_by.mac.as_deref(), Some("aa:bb:cc:dd:ee:ff"));
        assert_eq!(known_by.mtu, Some(1500));
    }

    #[test]
    fn an_interface_with_only_near_addresses_is_known_by_its_first() {
        let loopback = [network("127.0.0.1/8"), network("::1/128")];
        let interfaces = described(vec![listed("lo", None, &loopback)], &no_dhcp);
        let lo = &interfaces["lo"];

        assert_eq!(lo.known_by.ip.as_deref(), Some("127.0.0.1"));
        assert_eq!(lo.known_by.netmask.as_deref(), Some("255.0.0.0"));
        assert_eq!(lo.known_by.ip6.as_deref(), Some("::1"));
        assert_eq!(lo.known_by.scope6.as_deref(), Some("host"));
        assert_eq!(lo.known_by.mac, None);
    }

    #[test]
    fn an_interface_with_no_address_has_no_bindings() {
        let interfaces = described(
            vec![listed("eth1", Some("aa:bb:cc:dd:ee:01"), &[])],
            &no_dhcp,
        );
        let eth1 = &interfaces["eth1"];
        assert_eq!((&eth1.bindings, &eth1.bindings6), (&None, &None));
        assert_eq!(eth1.known_by.ip, None);
        assert_eq!(eth1.known_by.mac.as_deref(), Some("aa:bb:cc:dd:ee:01"));
    }

    #[test]
    fn networks_are_worked_out_from_any_prefix() {
        let whole = binding4("10.1.2.3".parse().unwrap(), 32);
        assert_eq!(
            (whole.netmask.as_str(), whole.network.as_str()),
            ("255.255.255.255", "10.1.2.3")
        );
        let none = binding4("10.1.2.3".parse().unwrap(), 0);
        assert_eq!(
            (none.netmask.as_str(), none.network.as_str()),
            ("0.0.0.0", "0.0.0.0")
        );
        let odd = binding4("10.1.2.3".parse().unwrap(), 20);
        assert_eq!(
            (odd.netmask.as_str(), odd.network.as_str()),
            ("255.255.240.0", "10.1.0.0")
        );
        let six = binding6("2001:db8::1".parse().unwrap(), 128);
        assert_eq!(six.network, "2001:db8::1");
        assert_eq!(binding6("2001:db8::1".parse().unwrap(), 0).netmask, "::");
    }

    #[test]
    fn how_far_an_address_reaches_is_said_as_facter_says_it() {
        let of = |address: &str| scope(address.parse().unwrap());
        assert_eq!(of("fe80::1"), "link");
        assert_eq!(of("fec0::1"), "site");
        assert_eq!(of("::1"), "host");
        assert_eq!(of("2001:db8::1"), "global");
        assert_eq!(of("fd00::1"), "global");
        assert_eq!(of("::192.168.0.1"), "compat,global");
    }

    fn two_interfaces() -> BTreeMap<String, Interface> {
        let loopback = [network("127.0.0.1/8")];
        let wired = [network("192.168.0.5/24"), network("2001:db8::5/64")];
        let tunnel = [network("10.8.0.2/24")];
        let all = vec![
            listed("lo", None, &loopback),
            listed("eth0", None, &wired),
            listed("tun0", None, &tunnel),
        ];
        described(all, &no_dhcp)
    }

    #[test]
    fn the_primary_interface_is_the_one_the_host_sends_from() {
        let interfaces = two_interfaces();
        let from = |address: &str| Some(address.parse::<IpAddr>().unwrap());

        // The tunnel has the way out, though it comes later by name.
        assert_eq!(
            primary(&interfaces, &[from("10.8.0.2"), None]).as_deref(),
            Some("tun0")
        );
        // IPv4 is asked first.
        let both = [from("192.168.0.5"), from("2001:db8::5")];
        assert_eq!(primary(&interfaces, &both).as_deref(), Some("eth0"));
        // Only IPv6 has a way out.
        assert_eq!(
            primary(&interfaces, &[None, from("2001:db8::5")]).as_deref(),
            Some("eth0")
        );
    }

    #[test]
    fn a_host_with_no_way_out_is_known_by_its_first_interface_that_reaches() {
        let interfaces = two_interfaces();
        assert_eq!(primary(&interfaces, &[None, None]).as_deref(), Some("eth0"));
        // An address no interface has is no help.
        let elsewhere = [Some("203.0.113.9".parse().unwrap())];
        assert_eq!(primary(&interfaces, &elsewhere).as_deref(), Some("eth0"));

        let loopback = [network("127.0.0.1/8")];
        let only_loopback = described(vec![listed("lo", None, &loopback)], &no_dhcp);
        assert_eq!(primary(&only_loopback, &[None, None]), None);
        assert_eq!(primary(&BTreeMap::new(), &[None, None]), None);
    }

    #[test]
    fn the_host_is_known_by_its_primary_interfaces_addresses() {
        let wired = [network("192.168.0.5/24")];
        let interfaces = vec![listed("eth0", Some("aa:bb:cc:dd:ee:ff"), &wired)];
        let networking = gather(Some(interfaces), Some("web-1"), None, no_dhcp);

        // Whatever this host's own routes are, there's only one to choose.
        assert_eq!(networking.primary.as_deref(), Some("eth0"));
        assert_eq!(networking.known_by.ip.as_deref(), Some("192.168.0.5"));
        assert_eq!(
            networking.known_by.mac.as_deref(),
            Some("aa:bb:cc:dd:ee:ff")
        );
        assert_eq!(
            networking.known_by,
            networking.interfaces.unwrap()["eth0"].known_by
        );
    }

    #[test]
    fn a_host_whose_interfaces_could_not_be_listed_has_none() {
        let networking = gather(None, Some("web-1"), None, no_dhcp);
        assert_eq!(networking.interfaces, None);
        assert_eq!(networking.primary, None);
        assert_eq!(networking.known_by, KnownBy::default());
        assert_eq!(networking.hostname.as_deref(), Some("web-1"));

        // One that has none says so.
        let networking = gather(Some(Vec::new()), Some("web-1"), None, no_dhcp);
        assert_eq!(networking.interfaces, Some(BTreeMap::new()));
    }

    #[test]
    fn the_primary_interfaces_values_are_written_beside_the_names() {
        let wired = [network("192.168.0.5/24")];
        let networking = gather(
            Some(vec![listed("eth0", None, &wired)]),
            Some("web-1"),
            None,
            no_dhcp,
        );
        let written = serde_json::to_value(networking).unwrap();

        assert_eq!(written["ip"], "192.168.0.5");
        assert_eq!(written["primary"], "eth0");
        assert_eq!(written["interfaces"]["eth0"]["ip"], "192.168.0.5");
        assert_eq!(
            written["interfaces"]["eth0"]["bindings"][0]["netmask"],
            "255.255.255.0"
        );
        assert!(written.get("known_by").is_none());
        assert!(written.get("ip6").is_none());
    }

    #[test]
    fn an_interface_says_which_dhcp_server_its_address_came_from() {
        let loopback = [network("127.0.0.1/8")];
        let wired = [network("192.168.0.5/24"), network("2001:db8::5/64")];
        let only_six = [network("2001:db8::6/64")];
        let interfaces = vec![
            listed("lo", None, &loopback),
            listed("eth0", None, &wired),
            listed("eth1", None, &only_six),
        ];
        // Asked of any interface, this one would answer.
        let asked = |interface: &str, addresses: &[Ipv4Addr]| {
            assert_eq!(interface, "eth0");
            assert_eq!(addresses, [Ipv4Addr::new(192, 168, 0, 5)]);
            Some(Ipv4Addr::new(192, 168, 0, 1))
        };
        let networking = gather(Some(interfaces), Some("web-1"), None, asked);

        let interfaces = networking.interfaces.unwrap();
        assert_eq!(
            interfaces["eth0"].known_by.dhcp.as_deref(),
            Some("192.168.0.1")
        );
        // Loopback and an interface with no IPv4 address aren't asked about.
        assert_eq!(interfaces["lo"].known_by.dhcp, None);
        assert_eq!(interfaces["eth1"].known_by.dhcp, None);
    }
}
