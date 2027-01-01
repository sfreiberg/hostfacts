//! FreeBSD.

use std::net::Ipv4Addr;

use sysinfo::System;

use crate::Processors;
use crate::os::Os;
use crate::unix::Topology;

pub(crate) use crate::unix::{AI_CANONNAME, kernel_release, services};

pub(crate) const KERNEL: &str = "FreeBSD";

/// The system's release is its kernel's, such as `14.1-RELEASE`.
pub(crate) fn os(kernelrelease: Option<&str>) -> Os {
    Os {
        name: KERNEL.to_string(),
        family: KERNEL.to_string(),
        release: kernelrelease.and_then(crate::unix::release),
        architecture: Some(crate::unix::architecture()),
        distro: None,
        macosx: None,
        windows: None,
    }
}

/// The kernel says how many threads each core has. It only says how many
/// processors are fitted as it starts, so that and the cores of each are left out.
pub(crate) fn processors(system: &System) -> Processors {
    let threads = crate::sysctl::number(c"kern.smp.threads_per_core");
    let topology = Topology {
        threads: threads.filter(|threads| *threads > 0),
        ..Topology::default()
    };
    crate::unix::processors(system, topology)
}

/// The DHCP server an interface's address came from, from the leases `dhclient`
/// or `dhcpcd` keeps.
pub(crate) fn dhcp_server(interface: &str, _addresses: &[Ipv4Addr]) -> Option<Ipv4Addr> {
    crate::leases::server(interface, &["/var/db/"], &["/var/db/dhcpcd/"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_release_is_the_kernels_with_its_branch() {
        let os = os(Some("14.1-RELEASE"));
        let release = os.release.unwrap();
        assert_eq!(release.full, "14.1-RELEASE");
        assert_eq!(
            (release.major.as_str(), release.minor.as_deref()),
            ("14", Some("1"))
        );
    }

    #[test]
    fn each_core_has_at_least_one_thread() {
        let mut system = System::new().unwrap();
        system.refresh_cpu_list(sysinfo::CpuRefreshKind::nothing());
        assert!(processors(&system).threads.unwrap() >= 1);
    }

    #[test]
    fn an_interface_that_is_not_there_has_no_dhcp_server() {
        assert_eq!(dhcp_server("no-such-interface", &[]), None);
    }
}
