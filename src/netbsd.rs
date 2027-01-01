//! NetBSD.

use sysinfo::System;

use crate::Processors;
use crate::os::Os;
use crate::unix::Topology;

pub(crate) use crate::bsd::dhcp_server;
pub(crate) use crate::unix::{AI_CANONNAME, kernel_release, services};

pub(crate) const KERNEL: &str = "NetBSD";

pub(crate) fn os(kernelrelease: Option<&str>) -> Os {
    crate::bsd::os(KERNEL, kernelrelease)
}

/// The kernel knows which socket and core each processor is in, and doesn't say.
pub(crate) fn processors(system: &System) -> Processors {
    crate::unix::processors(system, Topology::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_release_is_the_kernels() {
        let release = os(Some("10.0")).release.unwrap();
        assert_eq!(
            (release.major.as_str(), release.minor.as_deref()),
            ("10", Some("0"))
        );
    }
}
