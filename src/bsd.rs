//! FreeBSD and NetBSD.

use sysinfo::System;

use crate::os::{Os, Release};

pub(crate) use crate::unix::{kernel_release, processor_models, services};

#[cfg(target_os = "freebsd")]
pub(crate) const KERNEL: &str = "FreeBSD";
#[cfg(target_os = "netbsd")]
pub(crate) const KERNEL: &str = "NetBSD";

pub(crate) fn os(kernelrelease: Option<&str>) -> Os {
    let version = System::os_version().ok();
    Os {
        name: KERNEL.to_string(),
        family: KERNEL.to_string(),
        release: version.as_deref().or(kernelrelease).and_then(Release::of),
        architecture: Some(crate::unix::architecture()),
        distro: None,
        macosx: None,
        windows: None,
    }
}

/// facter has no sockets, cores or threads for the BSDs either.
pub(crate) fn topology(_system: &System) -> crate::Topology {
    crate::Topology::default()
}
