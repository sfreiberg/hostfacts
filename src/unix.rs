//! What Linux, macOS and the BSDs all answer the same way.

use std::ffi::CStr;
use std::mem::MaybeUninit;

use sysinfo::System;

use crate::{Processors, os};

/// How a host's processors are made up, where the system says.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Topology {
    pub(crate) physicalcount: Option<usize>,
    pub(crate) cores: Option<usize>,
    pub(crate) threads: Option<usize>,
}

/// Asks the resolver for a host's canonical name.
pub(crate) const AI_CANONNAME: i32 = libc::AI_CANONNAME;

/// The kernel's release, as `uname -r` prints it.
pub(crate) fn kernel_release() -> Option<String> {
    let mut name = MaybeUninit::<libc::utsname>::uninit();
    // SAFETY: `uname` fills in the whole of what it's given, and says if it couldn't.
    if unsafe { libc::uname(name.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: it said it filled it in.
    let name = unsafe { name.assume_init() };
    // SAFETY: each field it fills in ends with a NUL.
    let release = unsafe { CStr::from_ptr(name.release.as_ptr()) };
    crate::said(Some(release.to_string_lossy().into_owned()))
}

pub(crate) fn architecture() -> String {
    os::architecture(&System::cpu_arch())
}

/// The processors the system schedules on, each with its name, and how they're
/// made up where the system says.
pub(crate) fn processors(system: &System, topology: Topology) -> Processors {
    let models = system
        .cpus()
        .iter()
        .map(|cpu| cpu.brand().trim().to_string());
    Processors {
        count: system.cpus().len(),
        physicalcount: topology.physicalcount,
        cores: topology.cores,
        threads: topology.threads,
        models: models.filter(|model| !model.is_empty()).collect(),
    }
}

/// None of these list their services yet.
pub(crate) fn services() -> Option<Vec<String>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernel_says_its_release() {
        let release = kernel_release().unwrap();
        assert!(
            release.starts_with(|first: char| first.is_ascii_digit()),
            "{release}"
        );
    }
}
