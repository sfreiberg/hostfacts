//! What hypervisor a processor says it's provided by, which one tells the
//! processors it provides so that systems on them can ask.
//!
//! It's asked after the machine's own name for itself and not before, as
//! hypervisors pass for one another here: VirtualBox gives KVM's name or
//! Hyper-V's, and KVM gives Hyper-V's to Windows.

use std::arch::x86_64::__cpuid;

use crate::Virtualization::{self, *};

/// Where a processor says what it can do, one of which is that a hypervisor
/// provides it.
const FEATURES: u32 = 1;
const PROVIDED: u32 = 1 << 31;

/// Where a hypervisor names itself.
const NAMED: u32 = 0x4000_0000;

/// Where one that also gives Hyper-V's name puts its own.
const NAMED_BESIDE: u32 = NAMED + 0x100;

/// Where Hyper-V says what the system on it may do, the first of which is
/// to make other machines.
const HYPERV_RIGHTS: u32 = NAMED + 3;
const MAKES_MACHINES: u32 = 1;

/// What Hyper-V calls itself.
const HYPERV: &str = "Microsoft Hv";

/// What this host's processor is provided by: a hypervisor, or nothing, in
/// which case it's a physical one. It can't say of a system that runs
/// Hyper-V itself, which is on Hyper-V whatever is beneath that.
pub(crate) fn hypervisor() -> Option<Virtualization> {
    if __cpuid(FEATURES).ecx & PROVIDED == 0 {
        return Some(Physical);
    }
    let name = name_at(NAMED);
    // Windows runs on Hyper-V whenever that's turned on, as the one system
    // that may make other machines. That's so on a physical machine and on
    // a guest of something else alike, and Hyper-V is all that shows.
    if name == HYPERV && __cpuid(HYPERV_RIGHTS).ebx & MAKES_MACHINES != 0 {
        return None;
    }
    let beside = (name == HYPERV).then(|| name_at(NAMED_BESIDE));
    Some(kind(&name, beside.as_deref()))
}

/// The name a hypervisor gives at one of the places it may.
fn name_at(place: u32) -> String {
    let said = __cpuid(place);
    let letters = [said.ebx, said.ecx, said.edx]
        .map(u32::to_le_bytes)
        .concat();
    let name = String::from_utf8_lossy(&letters);
    name.trim_end_matches('\0').to_string()
}

/// The kind of machine a hypervisor of this name provides. `beside` is the
/// name beside Hyper-V's, which is the hypervisor's own if it's one known
/// here, and otherwise whatever the processor had there.
fn kind(name: &str, beside: Option<&str>) -> Virtualization {
    let known = |name: &str| match name {
        "KVMKVMKVM" | "Linux KVM Hv" => Some(Kvm),
        "VMwareVMware" => Some(Vmware),
        "XenVMMXenVMM" => Some(Xen),
        "TCGTCGTCGTCG" => Some(Qemu),
        "bhyve bhyve " => Some(Bhyve),
        "VBoxVBoxVBox" => Some(VirtualBox),
        "OpenBSDVMM58" => Some(Vmm),
        HYPERV => Some(HyperV),
        _ if name.contains("prl hyperv") || name.contains("lrpepyh") => Some(Parallels),
        _ => None,
    };
    let own = beside.and_then(known).filter(|own| *own != HyperV);
    // One with a name that isn't known here is still a hypervisor.
    own.or_else(|| known(name)).unwrap_or(Generic)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hypervisor_is_known_by_its_name() {
        assert_eq!(kind("KVMKVMKVM", None), Kvm);
        assert_eq!(kind("VMwareVMware", None), Vmware);
        assert_eq!(kind("XenVMMXenVMM", None), Xen);
        assert_eq!(kind("TCGTCGTCGTCG", None), Qemu);
        assert_eq!(kind("bhyve bhyve ", None), Bhyve);
        assert_eq!(kind("VBoxVBoxVBox", None), VirtualBox);
        assert_eq!(kind(" lrpepyh  vr", None), Parallels);
        assert_eq!(kind("Microsoft Hv", None), HyperV);
        // One that isn't known here is a hypervisor all the same.
        assert_eq!(kind("ACRNACRNACRN", None), Generic);
        assert_eq!(kind("", None), Generic);
    }

    #[test]
    fn one_that_also_gives_hyper_vs_name_is_known_by_its_own() {
        assert_eq!(kind("Microsoft Hv", Some("KVMKVMKVM")), Kvm);
        assert_eq!(kind("Microsoft Hv", Some("XenVMMXenVMM")), Xen);
        // Hyper-V itself has nothing beside it, or has its own name again.
        assert_eq!(kind("Microsoft Hv", Some("")), HyperV);
        assert_eq!(kind("Microsoft Hv", Some("Microsoft Hv")), HyperV);
        assert_eq!(kind("Microsoft Hv", Some("GenuineIntel")), HyperV);
    }

    #[test]
    fn this_hosts_processor_can_be_asked() {
        // Whatever it says, asking goes through, and a name is text.
        let _ = hypervisor();
        assert!(name_at(NAMED).len() <= 12);
    }
}
