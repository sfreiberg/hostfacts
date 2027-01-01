use std::collections::{BTreeMap, BTreeSet};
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
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bindings: Vec<Binding>,
    /// Each IPv6 address it has.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bindings6: Vec<Binding6>,
    #[serde(flatten)]
    pub known_by: KnownBy,
}

impl Interface {
    /// Every address it has, of either kind.
    pub fn addresses(&self) -> impl Iterator<Item = IpAddr> {
        let four = self.bindings.iter();
        let six = self.bindings6.iter();
        four.map(|binding| IpAddr::V4(binding.address))
            .chain(six.map(|binding| IpAddr::V6(binding.address)))
    }
}

/// The one address of each kind an interface is known by, which is the first
/// that reaches beyond the host and its own link, and what else it says of
/// itself.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct KnownBy {
    /// The DHCP server its address came from, if one did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dhcp: Option<Ipv4Addr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ip: Option<Ipv4Addr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ip6: Option<Ipv6Addr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mac: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mtu: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub netmask: Option<Ipv4Addr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub netmask6: Option<Ipv6Addr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network: Option<Ipv4Addr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network6: Option<Ipv6Addr>,
    /// How far `ip6` reaches: `global`, `site`, `link` or `host`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope6: Option<String>,
}

/// An IPv4 address with the network it's in.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Binding {
    pub address: Ipv4Addr,
    pub netmask: Ipv4Addr,
    pub network: Ipv4Addr,
}

/// An IPv6 address with the network it's in.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Binding6 {
    pub address: Ipv6Addr,
    pub netmask: Ipv6Addr,
    pub network: Ipv6Addr,
    /// How far the address reaches: `global`, `site`, `link` or `host`.
    pub scope6: String,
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

/// How the system would reach another network, by IPv4 or by IPv6.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Route {
    /// The interface it would leave by, where the system says.
    pub(crate) interface: Option<String>,
    /// The address it would send from.
    pub(crate) source: Option<IpAddr>,
}

/// What the system says of its addresses beyond listing them.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Routing {
    /// How it reaches other networks, by IPv4 and then by IPv6.
    pub(crate) routes: [Route; 2],
    /// The IPv6 privacy addresses, which are made up and replaced about daily.
    pub(crate) privacy: BTreeSet<Ipv6Addr>,
}

impl Routing {
    fn sends_from(&self, address: IpAddr) -> bool {
        let mut sources = self.routes.iter().filter_map(|route| route.source);
        sources.any(|source| source == address)
    }

    fn lasts(&self, address: IpAddr) -> bool {
        match address {
            IpAddr::V4(_) => true,
            IpAddr::V6(address) => !self.privacy.contains(&address),
        }
    }
}

/// How the host would reach other networks, by IPv4 and then by IPv6. It's
/// asked about documentation addresses, which are routed like any other and
/// never answer. `interface_to` is the system's own way of saying which
/// interface leads to an address.
pub(crate) fn routes(interface_to: impl Fn(IpAddr) -> Option<String>) -> [Route; 2] {
    let four = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
    let six = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1));
    [four, six].map(|target| Route {
        interface: interface_to(target),
        source: route_source(SocketAddr::from((target, 9))),
    })
}

/// `dhcp_server` finds the DHCP server an interface's addresses came from, which
/// each system keeps somewhere of its own.
pub(crate) fn gather(
    listed: Option<Vec<Listed<'_>>>,
    hostname: Option<&str>,
    canonical: Option<&str>,
    routing: &Routing,
    dhcp_server: impl Fn(&str, &[Ipv4Addr]) -> Option<Ipv4Addr>,
) -> Networking {
    let names = Names::of(hostname, canonical);
    let interfaces = listed.map(|listed| interfaces_by_name(listed, routing, &dhcp_server));
    let primary = interfaces
        .as_ref()
        .and_then(|interfaces| primary_interface(interfaces, &routing.routes));
    let known_by = primary
        .as_ref()
        .and_then(|primary| Some(interfaces.as_ref()?.get(primary)?.known_by.clone()));
    Networking {
        hostname: names.hostname,
        fqdn: names.fqdn,
        domain: names.domain,
        primary,
        known_by: known_by.unwrap_or_default(),
        interfaces,
    }
}

/// The host's names, as facter calls them.
#[derive(Debug, Default, PartialEq)]
struct Names {
    /// The short name.
    hostname: Option<String>,
    /// The name with its domain.
    fqdn: Option<String>,
    /// The name without its first part.
    domain: Option<String>,
}

impl Names {
    /// From the hostname the system has and the name the resolver gave for it.
    /// The resolver's answer only counts if it's this host's name with a domain,
    /// as it can know the host by another, such as `localhost.localdomain`.
    /// Without one, a hostname that already has dots in it is its own fully
    /// qualified name.
    fn of(hostname: Option<&str>, canonical: Option<&str>) -> Self {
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
        let fqdn = match (qualified, &short) {
            (Some(qualified), _) => Some(qualified),
            (None, Some(short)) => Some(short.clone()),
            // With no hostname to hold it against, the resolver's answer is all
            // there is.
            (None, None) => canonical.map(spelled),
        };
        Self {
            hostname: short,
            fqdn,
            domain,
        }
    }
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

/// The interface the host reaches other networks through, by IPv4 if it has a
/// route and by IPv6 if not. That's the one the system says the route leaves by,
/// or where it doesn't say, the one with the address the host sends from. A
/// host with no way out is known by its first interface with an address that
/// reaches beyond itself, as facter has it.
fn primary_interface(interfaces: &BTreeMap<String, Interface>, routes: &[Route]) -> Option<String> {
    let first_with = |wanted: &dyn Fn(IpAddr) -> bool| {
        let mut named = interfaces.iter();
        let found = named.find(|(_, interface)| interface.addresses().any(wanted));
        found.map(|(name, _)| name.clone())
    };
    let routed = routes.iter().find_map(|route| {
        let left_by = route.interface.as_ref();
        let listed = left_by.filter(|name| interfaces.contains_key(*name));
        let sent_from = || first_with(&|address| Some(address) == route.source);
        listed.cloned().or_else(sent_from)
    });
    routed.or_else(|| first_with(&|address| !stays_near(address)))
}

/// Every interface with its addresses, and the one of each kind it's known by.
fn interfaces_by_name(
    listed: Vec<Listed<'_>>,
    routing: &Routing,
    dhcp_server: &impl Fn(&str, &[Ipv4Addr]) -> Option<Ipv4Addr>,
) -> BTreeMap<String, Interface> {
    let named = listed.into_iter().map(|listed| {
        let interface = interface_from(&listed, routing, dhcp_server);
        (listed.name, interface)
    });
    named.collect()
}

fn interface_from(
    listed: &Listed<'_>,
    routing: &Routing,
    dhcp_server: &impl Fn(&str, &[Ipv4Addr]) -> Option<Ipv4Addr>,
) -> Interface {
    let (bindings, bindings6) = bindings(listed.networks);
    let four = known_by(&bindings, |binding| binding.address.into(), routing);
    let six = known_by(&bindings6, |binding| binding.address.into(), routing);
    let known_by = KnownBy {
        dhcp: dhcp_server_of(listed, dhcp_server),
        ip: four.map(|binding| binding.address),
        netmask: four.map(|binding| binding.netmask),
        network: four.map(|binding| binding.network),
        ip6: six.map(|binding| binding.address),
        netmask6: six.map(|binding| binding.netmask),
        network6: six.map(|binding| binding.network),
        scope6: six.map(|binding| binding.scope6.clone()),
        mac: (!listed.mac.is_unspecified()).then(|| listed.mac.to_string()),
        mtu: (listed.mtu > 0).then_some(listed.mtu),
    };
    Interface {
        known_by,
        bindings,
        bindings6,
    }
}

/// The DHCP server an interface's addresses came from. Loopback's addresses are
/// never handed out, so an interface with no others isn't asked about.
fn dhcp_server_of(
    listed: &Listed<'_>,
    dhcp_server: &impl Fn(&str, &[Ipv4Addr]) -> Option<Ipv4Addr>,
) -> Option<Ipv4Addr> {
    let addresses = listed
        .networks
        .iter()
        .filter_map(|network| match network.addr {
            IpAddr::V4(address) if !address.is_loopback() => Some(address),
            _ => None,
        });
    let handed_out: Vec<Ipv4Addr> = addresses.collect();
    if handed_out.is_empty() {
        return None;
    }
    dhcp_server(&listed.name, &handed_out)
}

/// An interface's addresses of each kind, in order. The system lists them in
/// none, and one that changed between runs would look like a change to the host.
fn bindings(networks: &[IpNetwork]) -> (Vec<Binding>, Vec<Binding6>) {
    let as_sent = |network: &IpNetwork| match network.addr {
        IpAddr::V6(address) => (
            IpAddr::V6(without_interface_number(address)),
            network.prefix,
        ),
        four => (four, network.prefix),
    };
    let mut networks: Vec<(IpAddr, u8)> = networks.iter().map(as_sent).collect();
    networks.sort();
    let mut four = Vec::new();
    let mut six = Vec::new();
    for (address, prefix) in networks {
        match address {
            IpAddr::V4(address) => four.push(binding4(address, prefix)),
            IpAddr::V6(address) => six.push(binding6(address, prefix)),
        }
    }
    (four, six)
}

/// An address on an interface's own link as it's sent. NetBSD, and systems like
/// it, keep the interface's number in the second part of such an address, which
/// is nothing in the address itself: `fe80:2::1` is `fe80::1` on interface 2.
fn without_interface_number(address: Ipv6Addr) -> Ipv6Addr {
    let mut segments = address.segments();
    if segments[0] == 0xfe80 {
        segments[1] = 0;
    }
    Ipv6Addr::from(segments)
}

/// The binding an interface is known by. It's the address the host sends from,
/// if that's one of these, then the first that reaches beyond the host and its
/// link, then the first of any. An address that's replaced about daily is only
/// taken if no other reaches as far, as it says nothing lasting of the host.
fn known_by<'a, B>(
    bindings: &'a [B],
    address: impl Fn(&B) -> IpAddr,
    routing: &Routing,
) -> Option<&'a B> {
    let sent_from = |binding: &&B| routing.sends_from(address(binding));
    let reaches = |binding: &&B| !stays_near(address(binding));
    let lasts = |binding: &&B| routing.lasts(address(binding));
    let first = |wanted: &dyn Fn(&&B) -> bool| bindings.iter().find(|binding| wanted(binding));
    first(&|binding| sent_from(binding) && lasts(binding))
        .or_else(|| first(&|binding| reaches(binding) && lasts(binding)))
        .or_else(|| first(&reaches))
        .or_else(|| bindings.first())
}

/// Whether an address only means something on the host, on its own link or
/// within its own site, which facter passes over when it has another.
fn stays_near(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => address.is_loopback() || address.is_link_local(),
        IpAddr::V6(address) => {
            address.is_loopback() || address.is_unicast_link_local() || address.is_unique_local()
        }
    }
}

fn binding4(address: Ipv4Addr, prefix: u8) -> Binding {
    let mask = u32::MAX
        .checked_shl(32 - u32::from(prefix.min(32)))
        .unwrap_or(0);
    Binding {
        address,
        netmask: Ipv4Addr::from(mask),
        network: Ipv4Addr::from(u32::from(address) & mask),
    }
}

fn binding6(address: Ipv6Addr, prefix: u8) -> Binding6 {
    let mask = u128::MAX
        .checked_shl(128 - u32::from(prefix.min(128)))
        .unwrap_or(0);
    Binding6 {
        address,
        netmask: Ipv6Addr::from(mask),
        network: Ipv6Addr::from(u128::from(address) & mask),
        scope6: scope(address),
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
        let names = Names::of(hostname, canonical);
        [names.hostname, names.fqdn, names.domain]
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

    fn four(address: &str) -> Ipv4Addr {
        address.parse().unwrap()
    }

    fn six(address: &str) -> Ipv6Addr {
        address.parse().unwrap()
    }

    #[test]
    fn an_interface_lists_each_address_with_its_network() {
        let wired = [
            network("192.168.0.5/24"),
            network("fe80::1/64"),
            network("2001:db8:1:2::5/64"),
        ];
        let interfaces = interfaces_by_name(
            vec![listed("eth0", Some("aa:bb:cc:dd:ee:ff"), &wired)],
            &Routing::default(),
            &no_dhcp,
        );
        let eth0 = &interfaces["eth0"];

        assert_eq!(
            eth0.bindings,
            vec![Binding {
                address: four("192.168.0.5"),
                netmask: four("255.255.255.0"),
                network: four("192.168.0.0"),
            }]
        );
        assert_eq!(
            eth0.bindings6,
            vec![
                Binding6 {
                    address: six("2001:db8:1:2::5"),
                    netmask: six("ffff:ffff:ffff:ffff::"),
                    network: six("2001:db8:1:2::"),
                    scope6: "global".to_string(),
                },
                Binding6 {
                    address: six("fe80::1"),
                    netmask: six("ffff:ffff:ffff:ffff::"),
                    network: six("fe80::"),
                    scope6: "link".to_string(),
                },
            ]
        );
        // They're in order, and it's known by the ones that reach furthest.
        let known_by = &eth0.known_by;
        assert_eq!(known_by.ip, Some(four("192.168.0.5")));
        assert_eq!(known_by.netmask, Some(four("255.255.255.0")));
        assert_eq!(known_by.network, Some(four("192.168.0.0")));
        assert_eq!(known_by.ip6, Some(six("2001:db8:1:2::5")));
        assert_eq!(known_by.network6, Some(six("2001:db8:1:2::")));
        assert_eq!(known_by.scope6.as_deref(), Some("global"));
        assert_eq!(known_by.mac.as_deref(), Some("aa:bb:cc:dd:ee:ff"));
        assert_eq!(known_by.mtu, Some(1500));
    }

    #[test]
    fn an_interface_with_only_near_addresses_is_known_by_its_first() {
        let loopback = [network("127.0.0.1/8"), network("::1/128")];
        let interfaces = interfaces_by_name(
            vec![listed("lo", None, &loopback)],
            &Routing::default(),
            &no_dhcp,
        );
        let lo = &interfaces["lo"];

        assert_eq!(lo.known_by.ip, Some(four("127.0.0.1")));
        assert_eq!(lo.known_by.netmask, Some(four("255.0.0.0")));
        assert_eq!(lo.known_by.ip6, Some(six("::1")));
        assert_eq!(lo.known_by.scope6.as_deref(), Some("host"));
        assert_eq!(lo.known_by.mac, None);
    }

    #[test]
    fn an_interface_with_no_address_has_no_bindings() {
        let interfaces = interfaces_by_name(
            vec![listed("eth1", Some("aa:bb:cc:dd:ee:01"), &[])],
            &Routing::default(),
            &no_dhcp,
        );
        let eth1 = &interfaces["eth1"];
        assert!(eth1.bindings.is_empty() && eth1.bindings6.is_empty());
        assert_eq!(eth1.known_by.ip, None);
        assert_eq!(eth1.known_by.mac.as_deref(), Some("aa:bb:cc:dd:ee:01"));
    }

    #[test]
    fn networks_are_worked_out_from_any_prefix() {
        let whole = binding4(four("10.1.2.3"), 32);
        assert_eq!(
            (whole.netmask, whole.network),
            (four("255.255.255.255"), four("10.1.2.3"))
        );
        let none = binding4(four("10.1.2.3"), 0);
        assert_eq!(
            (none.netmask, none.network),
            (four("0.0.0.0"), four("0.0.0.0"))
        );
        let odd = binding4(four("10.1.2.3"), 20);
        assert_eq!(
            (odd.netmask, odd.network),
            (four("255.255.240.0"), four("10.1.0.0"))
        );
        let host = binding6(six("2001:db8::1"), 128);
        assert_eq!(host.network, six("2001:db8::1"));
        assert_eq!(binding6(six("2001:db8::1"), 0).netmask, six("::"));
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
        interfaces_by_name(all, &Routing::default(), &no_dhcp)
    }

    /// A route that leaves by an interface, sending from an address.
    fn route(interface: Option<&str>, source: Option<&str>) -> Route {
        Route {
            interface: interface.map(String::from),
            source: source.map(|source| source.parse().unwrap()),
        }
    }

    fn primary(interfaces: &BTreeMap<String, Interface>, routes: [Route; 2]) -> Option<String> {
        primary_interface(interfaces, &routes)
    }

    #[test]
    fn the_primary_interface_is_the_one_the_route_leaves_by() {
        let interfaces = two_interfaces();
        let none = Route::default;

        // The tunnel has the way out, though it comes later by name.
        let tunnel = route(Some("tun0"), Some("10.8.0.2"));
        assert_eq!(
            primary(&interfaces, [tunnel, none()]).as_deref(),
            Some("tun0")
        );
        // The address it sends from is on another interface, as a router's can be.
        let elsewhere = route(Some("tun0"), Some("127.0.0.1"));
        assert_eq!(
            primary(&interfaces, [elsewhere, none()]).as_deref(),
            Some("tun0")
        );
        // IPv4 is asked first.
        let both = [
            route(Some("eth0"), Some("192.168.0.5")),
            route(Some("tun0"), None),
        ];
        assert_eq!(primary(&interfaces, both).as_deref(), Some("eth0"));
        // Only IPv6 has a way out.
        let six = route(Some("eth0"), Some("2001:db8::5"));
        assert_eq!(primary(&interfaces, [none(), six]).as_deref(), Some("eth0"));
    }

    #[test]
    fn where_the_system_names_no_interface_it_is_the_one_sent_from() {
        let interfaces = two_interfaces();
        let none = Route::default;

        let tunnel = route(None, Some("10.8.0.2"));
        assert_eq!(
            primary(&interfaces, [tunnel, none()]).as_deref(),
            Some("tun0")
        );
        let six = route(None, Some("2001:db8::5"));
        assert_eq!(primary(&interfaces, [none(), six]).as_deref(), Some("eth0"));
        // An interface that isn't listed is no answer, so the address decides.
        let unlisted = route(Some("utun9"), Some("10.8.0.2"));
        assert_eq!(
            primary(&interfaces, [unlisted, none()]).as_deref(),
            Some("tun0")
        );
    }

    #[test]
    fn a_host_with_no_way_out_is_known_by_its_first_interface_that_reaches() {
        let interfaces = two_interfaces();
        let none = Route::default;
        assert_eq!(
            primary(&interfaces, [none(), none()]).as_deref(),
            Some("eth0")
        );
        // An address no interface has is no help.
        let elsewhere = route(None, Some("203.0.113.9"));
        assert_eq!(
            primary(&interfaces, [elsewhere, none()]).as_deref(),
            Some("eth0")
        );

        let loopback = [network("127.0.0.1/8")];
        let only_loopback = interfaces_by_name(
            vec![listed("lo", None, &loopback)],
            &Routing::default(),
            &no_dhcp,
        );
        assert_eq!(primary(&only_loopback, [none(), none()]), None);
        assert_eq!(primary(&BTreeMap::new(), [none(), none()]), None);
    }

    #[test]
    fn an_interface_is_known_by_the_address_the_host_sends_from() {
        // A second address that sorts first, as one shared between hosts can.
        let wired = [network("192.168.1.10/24"), network("192.168.1.50/24")];
        let routing = Routing {
            routes: [route(Some("eth0"), Some("192.168.1.50")), Route::default()],
            privacy: BTreeSet::new(),
        };
        let eth0 = interface_from(&listed("eth0", None, &wired), &routing, &no_dhcp);
        assert_eq!(eth0.known_by.ip, Some(four("192.168.1.50")));

        // Without a route, it's the first.
        let unrouted = interface_from(&listed("eth0", None, &wired), &Routing::default(), &no_dhcp);
        assert_eq!(unrouted.known_by.ip, Some(four("192.168.1.10")));
    }

    #[test]
    fn an_interface_is_not_known_by_an_address_that_is_replaced_daily() {
        let lasting = "2001:db8::aabb:ccff:fedd:eeff";
        let temporary = "2001:db8::1c2d:3e4f:5a6b:7c8d";
        let wired = [
            network(&format!("{temporary}/64")),
            network(&format!("{lasting}/64")),
            network("fe80::1/64"),
        ];
        // The system sends from the temporary one, which also sorts first.
        let routing = Routing {
            routes: [Route::default(), route(Some("eth0"), Some(temporary))],
            privacy: BTreeSet::from([six(temporary)]),
        };
        let eth0 = interface_from(&listed("eth0", None, &wired), &routing, &no_dhcp);
        assert_eq!(eth0.known_by.ip6, Some(six(lasting)));
        // Both are still listed.
        assert_eq!(eth0.bindings6.len(), 3);

        // With no other that reaches as far, it's all there is.
        let only = [network(&format!("{temporary}/64")), network("fe80::1/64")];
        let eth1 = interface_from(&listed("eth1", None, &only), &routing, &no_dhcp);
        assert_eq!(eth1.known_by.ip6, Some(six(temporary)));

        // One that lasts is taken when it's sent from.
        let sent_from = Routing {
            routes: [Route::default(), route(Some("eth0"), Some(lasting))],
            privacy: BTreeSet::from([six(temporary)]),
        };
        let eth0 = interface_from(&listed("eth0", None, &wired), &sent_from, &no_dhcp);
        assert_eq!(eth0.known_by.ip6, Some(six(lasting)));
    }

    #[test]
    fn an_address_on_its_own_link_is_listed_without_the_interfaces_number() {
        let wired = [network("fe80:2::abcd/64"), network("2001:db8:2::1/64")];
        let eth0 = interface_from(&listed("eth0", None, &wired), &Routing::default(), &no_dhcp);
        let addresses: Vec<Ipv6Addr> = eth0
            .bindings6
            .iter()
            .map(|binding| binding.address)
            .collect();
        // Only an address on the link has a number there to take out.
        assert_eq!(addresses, [six("2001:db8:2::1"), six("fe80::abcd")]);
        assert_eq!(eth0.bindings6[1].network, six("fe80::"));
    }

    #[test]
    fn the_system_is_asked_which_interface_leads_to_each_kind_of_address() {
        let asked =
            routes(|target| Some(if target.is_ipv4() { "four" } else { "six" }.to_string()));
        assert_eq!(asked[0].interface.as_deref(), Some("four"));
        assert_eq!(asked[1].interface.as_deref(), Some("six"));
        // Whatever this host's routes are, it sends IPv4 from an IPv4 address.
        assert!(asked[0].source.is_none_or(|source| source.is_ipv4()));
        assert!(asked[1].source.is_none_or(|source| source.is_ipv6()));
    }

    #[test]
    fn the_host_is_known_by_its_primary_interfaces_addresses() {
        let wired = [network("192.168.0.5/24")];
        let interfaces = vec![listed("eth0", Some("aa:bb:cc:dd:ee:ff"), &wired)];
        let networking = gather(
            Some(interfaces),
            Some("web-1"),
            None,
            &Routing::default(),
            no_dhcp,
        );

        // Whatever this host's own routes are, there's only one to choose.
        assert_eq!(networking.primary.as_deref(), Some("eth0"));
        assert_eq!(networking.known_by.ip, Some(four("192.168.0.5")));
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
        let networking = gather(None, Some("web-1"), None, &Routing::default(), no_dhcp);
        assert_eq!(networking.interfaces, None);
        assert_eq!(networking.primary, None);
        assert_eq!(networking.known_by, KnownBy::default());
        assert_eq!(networking.hostname.as_deref(), Some("web-1"));

        // One that has none says so.
        let networking = gather(
            Some(Vec::new()),
            Some("web-1"),
            None,
            &Routing::default(),
            no_dhcp,
        );
        assert_eq!(networking.interfaces, Some(BTreeMap::new()));
    }

    #[test]
    fn the_primary_interfaces_values_are_written_beside_the_names() {
        let wired = [network("192.168.0.5/24")];
        let networking = gather(
            Some(vec![listed("eth0", None, &wired)]),
            Some("web-1"),
            None,
            &Routing::default(),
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
        let networking = gather(
            Some(interfaces),
            Some("web-1"),
            None,
            &Routing::default(),
            asked,
        );

        let interfaces = networking.interfaces.unwrap();
        assert_eq!(interfaces["eth0"].known_by.dhcp, Some(four("192.168.0.1")));
        // Loopback and an interface with no IPv4 address aren't asked about.
        assert_eq!(interfaces["lo"].known_by.dhcp, None);
        assert_eq!(interfaces["eth1"].known_by.dhcp, None);
    }
}
