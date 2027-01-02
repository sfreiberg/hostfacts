use super::*;

#[test]
fn the_kind_of_machine_is_what_the_kernel_says() {
    let facts = facts();
    let jailed = output_of("sysctl", &["-n", "security.jail.jailed"]) != "0";
    let guest = output_of("sysctl", &["-n", "kern.vm_guest"]);
    assert_eq!(facts.is_virtual, jailed || guest != "none", "{guest}");
    // Where the kernel's name for it is facter's too.
    if !jailed && ["kvm", "vmware", "bhyve", "generic"].contains(&guest.as_str()) {
        assert_eq!(facts.virtualization.as_str(), guest);
    }
}
