//! FreeBSD.

use sysinfo::System;

use crate::Processors;
use crate::os::{Os, Release};
use crate::unix::Topology;

pub(crate) use crate::privacy_addresses::among as privacy_addresses;
pub(crate) use crate::unix::{AI_CANONNAME, kernel_release, services};

pub(crate) const KERNEL: &str = "FreeBSD";

/// The system's release is its kernel's, such as `14.1-RELEASE`.
pub(crate) fn os(kernelrelease: Option<&str>) -> Os {
    Os {
        name: KERNEL.to_string(),
        family: KERNEL.to_string(),
        release: kernelrelease.and_then(Release::of),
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
}
