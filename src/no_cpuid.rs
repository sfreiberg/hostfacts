//! For processors that have no way to say what hypervisor provides them, or
//! none that's asked here.

use crate::Virtualization;

/// Nothing, as this kind of processor doesn't say either way.
pub(crate) fn hypervisor() -> Option<Virtualization> {
    None
}
