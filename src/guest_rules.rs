//! How a virtual machine is told by what its maker calls it, where Linux and
//! Windows are given the same names and go by the same rules.

use crate::Virtualization::{self, *};

/// The kind of machine one of Amazon's is, by the size it's named for. Its
/// newer ones run on KVM. One that's a whole machine to itself, such as a
/// `c5.metal` or an `m7i.metal-24xl`, has nothing to tell it by here.
pub(crate) fn of_amazons(size: &str) -> Option<Virtualization> {
    (!size.contains(".metal")).then_some(Kvm)
}

/// The kind of machine one of QEMU's is, going by its maker alone. QEMU
/// names its machines after real ones, and with nothing to say KVM is behind
/// one, it's only known to be QEMU's.
pub(crate) fn of_maker(maker: &str) -> Option<Virtualization> {
    maker.contains("QEMU").then_some(Qemu)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amazons_whole_machines_are_not_kvms() {
        assert_eq!(of_amazons("t3.micro"), Some(Kvm));
        assert_eq!(of_amazons("m7i.24xlarge"), Some(Kvm));
        assert_eq!(of_amazons("c5.metal"), None);
        assert_eq!(of_amazons("m7i.metal-24xl"), None);
    }

    #[test]
    fn a_machine_qemu_made_is_qemus() {
        assert_eq!(of_maker("QEMU"), Some(Qemu));
        assert_eq!(of_maker("Dell Inc."), None);
        assert_eq!(of_maker(""), None);
    }
}
