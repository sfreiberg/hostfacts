//! Linux, which says what distribution it is in its `os-release` file.

mod dhcp;
mod hypervisors;
mod limited;
mod mounts;
mod os_release;
mod privacy;
mod route;
mod signs;
mod space;
mod topology;
mod uptime;
mod virtualization;

use sysinfo::System;

use crate::Processors;
use crate::os::Os;

pub(crate) use crate::unix::{AI_CANONNAME, kernel_release, load_averages, services};
pub(crate) use dhcp::dhcp_servers;
pub(crate) use mounts::mounts;
pub(crate) use privacy::privacy_addresses;
pub(crate) use route::route_interface;
pub(crate) use uptime::uptime;
pub(crate) use virtualization::virtualization;

pub(crate) const KERNEL: &str = "Linux";

pub(crate) fn os() -> Os {
    let described = ["/etc/os-release", "/usr/lib/os-release"]
        .iter()
        .find_map(|path| std::fs::read_to_string(path).ok())
        .unwrap_or_default();
    os_release::from_os_release(&described, Some(crate::unix::architecture()))
}

pub(crate) fn processors(system: &System) -> Processors {
    crate::unix::processors(system, topology::topology())
}
