use super::*;

#[test]
fn the_kind_of_machine_is_what_the_kernel_says() {
    let facts = facts();
    // A processor the kernel can't tell with has nothing under the name.
    let (said, hypervisor) = ran("sysctl", &["-n", "machdep.hypervisor"]);
    let guest = said && hypervisor != "none";
    assert_eq!(facts.is_virtual, guest, "{hypervisor}");
    if ["KVM", "VMware", "VirtualBox"].contains(&hypervisor.as_str()) {
        assert_eq!(facts.virtualization.as_str(), hypervisor.to_lowercase());
    }
}
