//! What kind of machine Windows runs on, by who made it and what they call it.

use windows_registry::LOCAL_MACHINE;

use crate::Dmi;
use crate::hypervisors::{HyperV, Hypervisors, Kvm, VirtualBox, Vmware, Xen, XenContext};
use crate::virtualization::{PHYSICAL, Virtualization};

/// What the models of virtual machines start with, and the kind each is.
const MODELS: [(&str, &str); 8] = [
    ("VirtualBox", "virtualbox"),
    ("VMware", "vmware"),
    ("KVM", "kvm"),
    ("Bochs", "bochs"),
    ("Google", "gce"),
    ("OpenStack", "openstack"),
    ("AHV", "ahv"),
    ("Parallels", "parallels"),
];

/// Where Windows keeps every PCI device it has seen, each under its maker's
/// number and its own.
const PCI_DEVICES: &str = r"SYSTEM\CurrentControlSet\Enum\PCI";

/// What Red Hat's virtio devices are kept under, which a KVM guest is given.
const VIRTIO: &str = "VEN_1AF4&DEV_10";

/// The kind of machine this is. A virtual one's maker and model are its
/// hypervisor's, which is how facter tells too.
pub(crate) fn virtualization(dmi: &Dmi) -> Virtualization {
    let manufacturer = dmi.manufacturer.as_deref().unwrap_or_default();
    let model = dmi.product.name.as_deref().unwrap_or_default();
    let kind = kind(manufacturer, model, has_virtio);
    Virtualization {
        kind: kind.to_string(),
        hypervisors: hypervisors(kind, manufacturer, model),
    }
}

/// What a machine of this kind runs inside, or nothing if it's a physical
/// one or of a kind there's nothing more to say of.
fn hypervisors(kind: &str, manufacturer: &str, model: &str) -> Option<Hypervisors> {
    let on = |named: &str| kind == named;
    let hypervisors = Hypervisors {
        hyperv: on("hyperv").then_some(HyperV {}),
        // KVM is behind Google's machines and OpenStack's as well as its own.
        kvm: matches!(kind, "kvm" | "gce" | "openstack").then(|| Kvm {
            google: manufacturer == "Google",
            openstack: model.starts_with("OpenStack"),
            amazon: manufacturer.starts_with("Amazon"),
        }),
        virtualbox: on("virtualbox").then_some(VirtualBox {}),
        vmware: on("vmware").then_some(Vmware {}),
        // A domain Xen makes up the hardware for is named so by its maker.
        xen: on("xen").then(|| Xen {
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

/// Whether Windows has seen a virtio device.
fn has_virtio() -> bool {
    let Ok(seen) = LOCAL_MACHINE.open(PCI_DEVICES) else {
        return false;
    };
    seen.keys()
        .is_ok_and(|mut devices| devices.any(|device| device.to_uppercase().starts_with(VIRTIO)))
}

/// The kind of machine with this maker and model. `has_virtio` is asked only
/// of a machine QEMU made, which is KVM's if it has such a device.
fn kind(manufacturer: &str, model: &str, has_virtio: impl FnOnce() -> bool) -> &'static str {
    let by_model = MODELS.iter().find(|(start, _)| model.starts_with(start));
    if let Some((_, kind)) = by_model {
        kind
    } else if model.starts_with("Virtual Machine") && manufacturer.starts_with("Microsoft") {
        "hyperv"
    } else if manufacturer.starts_with("Xen") {
        "xen"
    } else if manufacturer.starts_with("Amazon EC2") && !model.ends_with(".metal") {
        // Amazon's newer machines run on KVM, but for the ones that are a
        // whole machine to themselves.
        "kvm"
    } else if manufacturer.starts_with("QEMU") {
        // facter has these for physical. QEMU names its machines after real
        // ones, and without a device of KVM's it's only known to be QEMU.
        if has_virtio() { "kvm" } else { "qemu" }
    } else {
        PHYSICAL
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A look for devices that nothing should have needed.
    fn unasked() -> bool {
        panic!("the devices were looked through")
    }

    #[test]
    fn a_virtual_machine_is_known_by_its_model() {
        assert_eq!(kind("innotek GmbH", "VirtualBox", unasked), "virtualbox");
        assert_eq!(kind("VMware, Inc.", "VMware7,1", unasked), "vmware");
        assert_eq!(kind("QEMU", "KVM Virtual Machine", unasked), "kvm");
        assert_eq!(kind("Google", "Google Compute Engine", unasked), "gce");
        assert_eq!(
            kind("OpenStack Foundation", "OpenStack Nova", unasked),
            "openstack"
        );
        assert_eq!(kind("Nutanix", "AHV", unasked), "ahv");
        assert_eq!(kind("Bochs", "Bochs", unasked), "bochs");
        let parallels = "Parallels ARM Virtual Machine";
        assert_eq!(
            kind("Parallels International GmbH.", parallels, unasked),
            "parallels"
        );
    }

    #[test]
    fn or_by_who_made_it() {
        let hyperv = kind("Microsoft Corporation", "Virtual Machine", unasked);
        assert_eq!(hyperv, "hyperv");
        assert_eq!(kind("Xen", "HVM domU", unasked), "xen");
        assert_eq!(kind("Amazon EC2", "t3.micro", unasked), "kvm");
    }

    #[test]
    fn a_machine_of_qemus_is_kvms_if_it_has_a_device_of_kvms() {
        let model = "Standard PC (Q35 + ICH9, 2009)";
        assert_eq!(kind("QEMU", model, || true), "kvm");
        assert_eq!(kind("QEMU", model, || false), "qemu");
        assert_eq!(kind("QEMU", "QEMU Virtual Machine", || false), "qemu");
    }

    #[test]
    fn anything_else_is_a_physical_machine() {
        assert_eq!(kind("Dell Inc.", "PowerEdge R650", unasked), PHYSICAL);
        // Microsoft makes machines too.
        let surface = kind("Microsoft Corporation", "Surface Laptop 5", unasked);
        assert_eq!(surface, PHYSICAL);
        assert_eq!(kind("", "", unasked), PHYSICAL);
        // One of Amazon's that's a whole machine to itself.
        assert_eq!(kind("Amazon EC2", "c5.metal", unasked), PHYSICAL);
    }

    #[test]
    fn what_a_machine_runs_inside_follows_from_its_kind() {
        assert_eq!(hypervisors(PHYSICAL, "Dell Inc.", "PowerEdge R650"), None);
        // A kind there's nothing more to say of.
        assert_eq!(hypervisors("qemu", "QEMU", "Standard PC"), None);

        let only = |hypervisors: Hypervisors| Some(hypervisors);
        assert_eq!(
            hypervisors("hyperv", "Microsoft Corporation", "Virtual Machine"),
            only(Hypervisors {
                hyperv: Some(HyperV {}),
                ..Hypervisors::default()
            })
        );
        let kvm = |kvm: Kvm| {
            only(Hypervisors {
                kvm: Some(kvm),
                ..Hypervisors::default()
            })
        };
        assert_eq!(
            hypervisors("kvm", "QEMU", "Standard PC"),
            kvm(Kvm::default())
        );
        assert_eq!(
            hypervisors("gce", "Google", "Google Compute Engine"),
            kvm(Kvm {
                google: true,
                ..Kvm::default()
            })
        );
        assert_eq!(
            hypervisors("openstack", "OpenStack Foundation", "OpenStack Nova"),
            kvm(Kvm {
                openstack: true,
                ..Kvm::default()
            })
        );
        assert_eq!(
            hypervisors("kvm", "Amazon EC2", "t3.micro"),
            kvm(Kvm {
                amazon: true,
                ..Kvm::default()
            })
        );
        let xen = |context| {
            only(Hypervisors {
                xen: Some(Xen {
                    context,
                    privileged: None,
                }),
                ..Hypervisors::default()
            })
        };
        assert_eq!(hypervisors("xen", "Xen", "HVM domU"), xen(XenContext::Hvm));
        assert_eq!(hypervisors("xen", "Xen", "PV domU"), xen(XenContext::Pv));
    }

    #[test]
    fn the_devices_windows_has_seen_can_be_looked_through() {
        // Whichever it comes to, it's from a list that's there to read.
        assert!(LOCAL_MACHINE.open(PCI_DEVICES).is_ok());
        let _ = has_virtio();
    }
}
