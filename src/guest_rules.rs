//! How a virtual machine is told by what its maker calls it, where Linux and
//! Windows are given the same names and go by the same rules.

use crate::Virtualization::{self, *};

/// The kind of machine one of Amazon's is, by the size it's named for. Its
/// newer ones run on KVM. One that's a whole machine to itself, such as a
/// `c5.metal` or an `m7i.metal-24xl`, has nothing to tell it by here.
pub(crate) fn of_amazons(size: &str) -> Option<Virtualization> {
    (!size.contains(".metal")).then_some(Kvm)
}

/// The kind of machine a processor says it is, weighed against who made it.
/// Hyper-V's name is given by other hypervisors too, and a guest of Hyper-V
/// itself is known by its maker's name before its processor is asked. So a
/// machine QEMU made that gives only Hyper-V's name is QEMU's.
pub(crate) fn of_processor(says: Option<Virtualization>, maker: &str) -> Option<Virtualization> {
    match says {
        Some(HyperV) => of_maker(maker).or(says),
        says => says,
    }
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
    fn hyper_vs_name_from_a_machine_qemu_made_is_not_believed() {
        assert_eq!(of_processor(Some(HyperV), "QEMU"), Some(Qemu));
        assert_eq!(of_processor(Some(HyperV), ""), Some(HyperV));
        assert_eq!(of_processor(Some(Kvm), "QEMU"), Some(Kvm));
        assert_eq!(of_processor(Some(Physical), "QEMU"), Some(Physical));
        assert_eq!(of_processor(None, "QEMU"), None);
    }

    #[test]
    fn a_machine_qemu_made_is_qemus() {
        assert_eq!(of_maker("QEMU"), Some(Qemu));
        assert_eq!(of_maker("Dell Inc."), None);
        assert_eq!(of_maker(""), None);
    }
}
