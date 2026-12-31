//! What Linux, macOS and the BSDs all answer the same way.

use sysinfo::System;

use crate::os;

pub(crate) fn kernel_release() -> Option<String> {
    System::kernel_version().ok()
}

pub(crate) fn architecture() -> String {
    os::architecture(&System::cpu_arch())
}

/// The name of each processor.
pub(crate) fn processor_models(system: &System) -> Vec<String> {
    let models = system.cpus().iter().map(|cpu| cpu.brand().to_string());
    models.collect()
}

/// None of these list their services yet.
pub(crate) fn services() -> Option<Vec<String>> {
    None
}
