//! What Windows says of its interfaces beyond their addresses: which one a route
//! leaves by, which addresses are privacy addresses, and where a lease came from.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ptr;

use windows_registry::LOCAL_MACHINE;
use windows_sys::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetBestInterfaceEx, GetIfTable2, GetUnicastIpAddressTable, MIB_IF_ROW2,
    MIB_IF_TABLE2, MIB_UNICASTIPADDRESS_ROW, MIB_UNICASTIPADDRESS_TABLE,
};
use windows_sys::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, IpPrefixOriginRouterAdvertisement, IpSuffixOriginRandom, SOCKADDR,
    SOCKADDR_IN, SOCKADDR_IN6,
};
use windows_sys::core::GUID;

use crate::networking::Listed;

/// Where Windows records what each interface was given, under the interface's ID.
const LEASES: &str = r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces";

/// An interface by the three things Windows knows it by.
struct Known {
    /// Its number, which routes name it by.
    index: u32,
    /// The name people see, such as `Ethernet`, which is what's listed.
    name: String,
    /// Its ID, such as `{4D36E972-E325-11CE-BFC1-08002BE10318}`, which the
    /// registry keeps its settings under.
    id: String,
}

/// Every interface Windows has.
fn known() -> Vec<Known> {
    let mut table: *mut MIB_IF_TABLE2 = ptr::null_mut();
    // SAFETY: Windows makes the table and points this at it, or says it couldn't.
    if unsafe { GetIfTable2(&mut table) } != 0 || table.is_null() {
        return Vec::new();
    }
    // SAFETY: the table says how many rows it has, and they follow one another
    // from where its first is.
    let rows: &[MIB_IF_ROW2] = unsafe {
        let first = (&raw const (*table).Table).cast::<MIB_IF_ROW2>();
        std::slice::from_raw_parts(first, (*table).NumEntries as usize)
    };
    let known = rows.iter().map(|row| Known {
        index: row.InterfaceIndex,
        name: text(&row.Alias),
        id: braced(&row.InterfaceGuid),
    });
    let known = known.collect();
    // SAFETY: it's the table Windows made, which nothing refers to any more.
    unsafe { FreeMibTable(table.cast()) };
    known
}

/// Text that ends at its first NUL, as Windows keeps names.
pub(super) fn text(wide: &[u16]) -> String {
    let end = wide
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..end])
}

/// An ID as the registry writes it.
fn braced(id: &GUID) -> String {
    let [a, b, c, d, e, f, g, h] = id.data4;
    format!(
        "{{{:08X}-{:04X}-{:04X}-{a:02X}{b:02X}-{c:02X}{d:02X}{e:02X}{f:02X}{g:02X}{h:02X}}}",
        id.data1, id.data2, id.data3
    )
}

/// The interface Windows would leave by to reach an address.
pub(crate) fn route_interface(target: IpAddr) -> Option<String> {
    let index = best_interface(target)?;
    let mut known = known().into_iter();
    known
        .find(|known| known.index == index)
        .map(|known| known.name)
}

/// The number of the interface Windows would leave by to reach an address.
fn best_interface(target: IpAddr) -> Option<u32> {
    let mut index = 0;
    let found = match target {
        IpAddr::V4(target) => {
            // SAFETY: every field is a number, for which zero is valid.
            let mut address: SOCKADDR_IN = unsafe { std::mem::zeroed() };
            address.sin_family = AF_INET;
            address.sin_addr.S_un.S_addr = u32::from_ne_bytes(target.octets());
            // SAFETY: the address is the kind its own first field says it is,
            // and it and the number both outlive the call.
            unsafe { GetBestInterfaceEx((&raw const address).cast::<SOCKADDR>(), &mut index) }
        }
        IpAddr::V6(target) => {
            // SAFETY: as above.
            let mut address: SOCKADDR_IN6 = unsafe { std::mem::zeroed() };
            address.sin6_family = AF_INET6;
            address.sin6_addr.u.Byte = target.octets();
            // SAFETY: as above.
            unsafe { GetBestInterfaceEx((&raw const address).cast::<SOCKADDR>(), &mut index) }
        }
    };
    (found == 0).then_some(index)
}

/// The IPv6 privacy addresses, which Windows calls temporary. They're made up
/// and replaced about daily, so they say nothing lasting of a host. Windows makes
/// up the end of one at random, under a prefix a router gave.
pub(crate) fn privacy_addresses(_interfaces: &[Listed<'_>]) -> BTreeSet<Ipv6Addr> {
    let mut table: *mut MIB_UNICASTIPADDRESS_TABLE = ptr::null_mut();
    // SAFETY: Windows makes the table and points this at it, or says it couldn't.
    if unsafe { GetUnicastIpAddressTable(AF_INET6, &mut table) } != 0 || table.is_null() {
        return BTreeSet::new();
    }
    // SAFETY: the table says how many rows it has, and they follow one another
    // from where its first is.
    let rows: &[MIB_UNICASTIPADDRESS_ROW] = unsafe {
        let first = (&raw const (*table).Table).cast::<MIB_UNICASTIPADDRESS_ROW>();
        std::slice::from_raw_parts(first, (*table).NumEntries as usize)
    };
    let made_up = rows.iter().filter(|row| {
        row.PrefixOrigin == IpPrefixOriginRouterAdvertisement
            && row.SuffixOrigin == IpSuffixOriginRandom
    });
    // SAFETY: only IPv6 addresses were asked for, so each row holds one.
    let privacy = made_up.map(|row| Ipv6Addr::from(unsafe { row.Address.Ipv6.sin6_addr.u.Byte }));
    let privacy = privacy.collect();
    // SAFETY: it's the table Windows made, which nothing refers to any more.
    unsafe { FreeMibTable(table.cast()) };
    privacy
}

/// Finds the DHCP server an interface's address came from. Windows records what
/// each interface was given under the interface's own ID, so one that's
/// unplugged, with a lease of its own still recorded, isn't mistaken for it.
pub(crate) fn dhcp_servers() -> impl Fn(&str, &[Ipv4Addr]) -> Option<Ipv4Addr> {
    let known = known();
    move |interface, addresses| {
        let known = known.iter().find(|known| known.name == interface)?;
        let recorded = LOCAL_MACHINE.open(format!(r"{LEASES}\{}", known.id)).ok()?;
        let text = |name: &str| recorded.get_string(name).ok();
        let enabled = recorded.get_u32("EnableDHCP").ok()? != 0;
        leased_from(
            enabled,
            text("DhcpIPAddress")?.as_str(),
            text("DhcpServer")?.as_str(),
            addresses,
        )
    }
}

/// The server of a lease, if it's turned on and is for one of these addresses.
/// A lease that was never given names a server that's no host's address.
fn leased_from(
    enabled: bool,
    given: &str,
    server: &str,
    addresses: &[Ipv4Addr],
) -> Option<Ipv4Addr> {
    let given: Ipv4Addr = given.trim().parse().ok()?;
    let server: Ipv4Addr = server.trim().parse().ok()?;
    let real = !server.is_broadcast() && !server.is_unspecified();
    (enabled && real && addresses.contains(&given)).then_some(server)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lease_names_its_server_to_the_interface_with_its_address() {
        let here = [Ipv4Addr::new(10, 0, 0, 5)];
        let server = Some(Ipv4Addr::new(10, 0, 0, 1));
        assert_eq!(leased_from(true, "10.0.0.5", "10.0.0.1", &here), server);
        // A lease left behind, one that's turned off, and one never given.
        assert_eq!(leased_from(true, "10.0.9.9", "10.0.0.1", &here), None);
        assert_eq!(leased_from(false, "10.0.0.5", "10.0.0.1", &here), None);
        assert_eq!(
            leased_from(true, "10.0.0.5", "255.255.255.255", &here),
            None
        );
        assert_eq!(leased_from(true, "", "10.0.0.1", &here), None);
    }

    #[test]
    fn an_id_is_written_as_the_registry_writes_it() {
        let id = GUID {
            data1: 0x4d36_e972,
            data2: 0xe325,
            data3: 0x11ce,
            data4: [0xbf, 0xc1, 0x08, 0x00, 0x2b, 0xe1, 0x03, 0x18],
        };
        assert_eq!(braced(&id), "{4D36E972-E325-11CE-BFC1-08002BE10318}");
    }

    #[test]
    fn a_name_ends_at_its_first_nul() {
        let wide: Vec<u16> = "Ethernet\0left over".encode_utf16().collect();
        assert_eq!(text(&wide), "Ethernet");
        assert_eq!(text(&[]), "");
    }

    #[test]
    fn windows_knows_each_interface_by_a_number_a_name_and_an_id() {
        let known = known();
        assert!(!known.is_empty());
        for interface in &known {
            assert!(interface.id.starts_with('{') && interface.id.len() == 38);
        }
        // Each has a number of its own.
        let numbers: BTreeSet<u32> = known.iter().map(|known| known.index).collect();
        assert_eq!(numbers.len(), known.len());
    }

    #[test]
    fn windows_says_which_interface_leads_to_the_host_itself() {
        let loopback = route_interface(IpAddr::V4(Ipv4Addr::LOCALHOST)).unwrap();
        assert!(loopback.starts_with("Loopback"), "{loopback}");
        let loopback = route_interface(IpAddr::V6(Ipv6Addr::LOCALHOST)).unwrap();
        assert!(loopback.starts_with("Loopback"), "{loopback}");
    }

    #[test]
    fn an_interface_windows_does_not_have_has_no_dhcp_server() {
        let given = [Ipv4Addr::new(10, 0, 0, 5)];
        assert_eq!(dhcp_servers()("no such interface", &given), None);
    }

    #[test]
    fn loopbacks_address_is_not_a_privacy_address() {
        assert!(!privacy_addresses(&[]).contains(&Ipv6Addr::LOCALHOST));
    }
}
