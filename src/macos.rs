//! macOS, which facter knows by its kernel, Darwin.

use sysinfo::System;

use crate::os::{Macosx, Os, Release};

pub(crate) use crate::unix::{kernel_release, processor_models, services};

pub(crate) const KERNEL: &str = "Darwin";

/// The release is Darwin's, and the version people know is under `macosx`.
pub(crate) fn os(kernelrelease: Option<&str>) -> Os {
    Os {
        name: KERNEL.to_string(),
        family: KERNEL.to_string(),
        release: kernelrelease.and_then(Release::of),
        architecture: Some(crate::unix::architecture()),
        distro: None,
        macosx: Some(Macosx {
            product: "macOS".to_string(),
            version: System::os_version().ok().as_deref().and_then(Release::of),
        }),
        windows: None,
    }
}
