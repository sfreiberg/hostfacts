//! What kind of machine Windows runs on, by who made it and what they call
//! it, and then by what its processor says.

use crate::Dmi;
use crate::Virtualization::{self, *};
use crate::guest_rules::{of_amazons, of_maker, of_processor};
use crate::hypervisors::{
    HyperV as OnHyperV, Hypervisors, Kvm as OnKvm, VirtualBox as OnVirtualBox, Vmware as OnVmware,
    Xen as OnXen, XenContext,
};
use crate::virtualization::Machine;

/// What the models of virtual machines start with, and the kind each is.
const MODELS: [(&str, Virtualization); 8] = [
    ("VirtualBox", VirtualBox),
    ("VMware", Vmware),
    ("KVM", Kvm),
    ("Bochs", Bochs),
    ("Google", Gce),
    ("OpenStack", OpenStack),
    ("AHV", Ahv),
    ("Parallels", Parallels),
];

/// The kind of machine this is. A virtual one's maker and model are its
/// hypervisor's, which is how facter tells too.
pub(crate) fn virtualization(dmi: &Dmi) -> Machine {
    let manufacturer = dmi.manufacturer.as_deref().unwrap_or_default();
    let model = dmi.product.name.as_deref().unwrap_or_default();
    let kind = kind(manufacturer, model, crate::processor::hypervisor);
    Machine {
        kind,
        inside: hypervisors(kind, manufacturer, model),
    }
}

/// What a machine of this kind runs inside, or nothing if it's a physical
/// one or of a kind there's nothing more to say of.
fn hypervisors(kind: Virtualization, manufacturer: &str, model: &str) -> Option<Hypervisors> {
    let on = |named| kind == named;
    let hypervisors = Hypervisors {
        hyperv: on(HyperV).then_some(OnHyperV {}),
        // KVM is behind Google's machines and OpenStack's as well as its own.
        kvm: matches!(kind, Kvm | Gce | OpenStack).then(|| OnKvm {
            google: manufacturer == "Google",
            openstack: model.starts_with("OpenStack"),
            amazon: manufacturer.starts_with("Amazon"),
        }),
        virtualbox: on(VirtualBox).then_some(OnVirtualBox {}),
        vmware: on(Vmware).then_some(OnVmware {}),
        // A domain Xen makes up the hardware for is named so by its maker.
        xen: on(Xen).then(|| OnXen {
            context: if model.starts_with("HVM") {
                XenContext::Hvm
            } else {
                XenContext::Pv
            },
            privileged: None,
        }),
        ..Hypervisors::default()
    };
    (!hypervisors.is_empty()).then_some(hypervisors)
}

/// The kind of machine with this maker and model. `processor` is what the
/// processor says provides it, if it's of a kind that says, and it's only
/// asked of a machine whose maker and model don't tell.
///
/// facter stops at the maker and the model, and has the rest for physical.
fn kind(
    manufacturer: &str,
    model: &str,
    processor: impl FnOnce() -> Option<Virtualization>,
) -> Virtualization {
    let by_model = MODELS.iter().find(|(start, _)| model.starts_with(start));
    let named = if let Some((_, kind)) = by_model {
        Some(*kind)
    } else if model.starts_with("Virtual Machine") && manufacturer.starts_with("Microsoft") {
        Some(HyperV)
    } else if manufacturer.starts_with("Xen") {
        Some(Xen)
    } else if manufacturer.starts_with("Amazon EC2") {
        of_amazons(model)
    } else {
        None
    };
    named
        // A processor that nothing provides is a physical machine's.
        .or_else(|| of_processor(processor(), manufacturer))
        .or_else(|| of_maker(manufacturer))
        .unwrap_or(Physical)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A processor that nothing should have needed to ask.
    fn unasked() -> Option<Virtualization> {
        panic!("the processor was asked")
    }

    /// A processor of a kind that doesn't say what provides it.
    fn silent() -> Option<Virtualization> {
        None
    }

    #[test]
    fn a_virtual_machine_is_known_by_its_model() {
        assert_eq!(kind("innotek GmbH", "VirtualBox", unasked), VirtualBox);
        assert_eq!(kind("VMware, Inc.", "VMware7,1", unasked), Vmware);
        assert_eq!(kind("QEMU", "KVM Virtual Machine", unasked), Kvm);
        assert_eq!(kind("Google", "Google Compute Engine", unasked), Gce);
        assert_eq!(
            kind("OpenStack Foundation", "OpenStack Nova", unasked),
            OpenStack
        );
        assert_eq!(kind("Nutanix", "AHV", unasked), Ahv);
        assert_eq!(kind("Bochs", "Bochs", unasked), Bochs);
        let parallels = "Parallels ARM Virtual Machine";
        assert_eq!(
            kind("Parallels International GmbH.", parallels, unasked),
            Parallels
        );
    }

    #[test]
    fn or_by_who_made_it() {
        let hyperv = kind("Microsoft Corporation", "Virtual Machine", unasked);
        assert_eq!(hyperv, HyperV);
        assert_eq!(kind("Xen", "HVM domU", unasked), Xen);
        assert_eq!(kind("Amazon EC2", "t3.micro", unasked), Kvm);
    }

    #[test]
    fn one_they_do_not_tell_is_what_its_processor_says() {
        let model = "Standard PC (Q35 + ICH9, 2009)";
        assert_eq!(kind("QEMU", model, || Some(Kvm)), Kvm);
        assert_eq!(kind("QEMU", model, || Some(Qemu)), Qemu);
        // KVM's machines under other names.
        assert_eq!(kind("Hetzner", "vServer", || Some(Kvm)), Kvm);
        assert_eq!(kind("DigitalOcean", "Droplet", || Some(Kvm)), Kvm);
        // A hypervisor that isn't known by name is one all the same.
        assert_eq!(kind("", "", || Some(Generic)), Generic);
        // KVM gives Windows Hyper-V's name, and can be kept from giving its
        // own.
        assert_eq!(kind("QEMU", model, || Some(HyperV)), Qemu);
    }

    #[test]
    fn where_the_processor_cannot_say_a_machine_of_qemus_is_qemus() {
        assert_eq!(kind("QEMU", "QEMU Virtual Machine", silent), Qemu);
        // As on a guest that runs Hyper-V itself, which is all that shows.
        assert_eq!(kind("QEMU", "Standard PC (Q35 + ICH9, 2009)", silent), Qemu);
        assert_eq!(kind("Dell Inc.", "PowerEdge R650", silent), Physical);
    }

    #[test]
    fn what_a_machine_runs_inside_follows_from_its_kind() {
        assert_eq!(hypervisors(Physical, "Dell Inc.", "PowerEdge R650"), None);
        // A kind there's nothing more to say of.
        assert_eq!(hypervisors(Qemu, "QEMU", "Standard PC"), None);

        let hyperv = hypervisors(HyperV, "Microsoft Corporation", "Virtual Machine");
        assert_eq!(hyperv.unwrap().hyperv, Some(OnHyperV {}));
        let kvm = |kind, manufacturer: &str, model: &str| {
            hypervisors(kind, manufacturer, model).unwrap().kvm.unwrap()
        };
        assert_eq!(kvm(Kvm, "QEMU", "Standard PC"), OnKvm::default());
        assert!(kvm(Gce, "Google", "Google Compute Engine").google);
        assert!(kvm(OpenStack, "OpenStack Foundation", "OpenStack Nova").openstack);
        assert!(kvm(Kvm, "Amazon EC2", "t3.micro").amazon);
        let xen = |model: &str| hypervisors(Xen, "Xen", model).unwrap().xen.unwrap();
        assert_eq!(xen("HVM domU").context, XenContext::Hvm);
        assert_eq!(xen("PV domU").context, XenContext::Pv);
        assert_eq!(xen("HVM domU").privileged, None);
    }

    #[test]
    fn a_processor_that_nothing_provides_is_a_physical_machines() {
        let physical = || Some(Physical);
        assert_eq!(kind("Dell Inc.", "PowerEdge R650", physical), Physical);
        // Microsoft makes machines too.
        let surface = kind("Microsoft Corporation", "Surface Laptop 5", physical);
        assert_eq!(surface, Physical);
        assert_eq!(kind("", "", physical), Physical);
        // Amazon's whole machines, under either way of naming them.
        assert_eq!(kind("Amazon EC2", "c5.metal", physical), Physical);
        assert_eq!(kind("Amazon EC2", "m7i.metal-24xl", physical), Physical);
    }
}
