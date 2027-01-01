//! What kind of machine Windows runs on, by who made it and what they call it.

use crate::Dmi;
use crate::virtualization::PHYSICAL;

/// What the models of virtual machines start with, and the kind each is.
const MODELS: [(&str, &str); 7] = [
    ("VirtualBox", "virtualbox"),
    ("VMware", "vmware"),
    ("KVM", "kvm"),
    ("Bochs", "bochs"),
    ("Google", "gce"),
    ("OpenStack", "openstack"),
    ("AHV", "ahv"),
];

/// The kind of machine this is. A virtual one's maker and model are its
/// hypervisor's, which is how facter tells too.
pub(crate) fn virtualization(dmi: &Dmi) -> String {
    let manufacturer = dmi.manufacturer.as_deref().unwrap_or_default();
    let model = dmi.product.name.as_deref().unwrap_or_default();
    kind(manufacturer, model).to_string()
}

fn kind(manufacturer: &str, model: &str) -> &'static str {
    let by_model = MODELS.iter().find(|(start, _)| model.starts_with(start));
    if let Some((_, kind)) = by_model {
        kind
    } else if model.starts_with("Virtual Machine") && manufacturer.starts_with("Microsoft") {
        "hyperv"
    } else if manufacturer.starts_with("Xen") {
        "xen"
    } else if manufacturer.starts_with("Amazon EC2") {
        // Amazon's newer machines run on KVM.
        "kvm"
    } else {
        PHYSICAL
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_virtual_machine_is_known_by_its_model() {
        assert_eq!(kind("innotek GmbH", "VirtualBox"), "virtualbox");
        assert_eq!(kind("VMware, Inc.", "VMware7,1"), "vmware");
        assert_eq!(kind("QEMU", "KVM Virtual Machine"), "kvm");
        assert_eq!(kind("Google", "Google Compute Engine"), "gce");
        assert_eq!(kind("OpenStack Foundation", "OpenStack Nova"), "openstack");
        assert_eq!(kind("Nutanix", "AHV"), "ahv");
        assert_eq!(kind("Bochs", "Bochs"), "bochs");
    }

    #[test]
    fn or_by_who_made_it() {
        assert_eq!(kind("Microsoft Corporation", "Virtual Machine"), "hyperv");
        assert_eq!(kind("Xen", "HVM domU"), "xen");
        assert_eq!(kind("Amazon EC2", "t3.micro"), "kvm");
    }

    #[test]
    fn anything_else_is_a_physical_machine() {
        assert_eq!(kind("Dell Inc.", "PowerEdge R650"), PHYSICAL);
        // Microsoft makes machines too.
        assert_eq!(kind("Microsoft Corporation", "Surface Laptop 5"), PHYSICAL);
        assert_eq!(kind("", ""), PHYSICAL);
    }
}
