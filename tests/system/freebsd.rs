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

#[test]
fn the_host_has_been_up_since_the_kernel_says_it_started() {
    // Such as `{ sec = 1798761600, usec = 0 } Fri Jan  1 00:00:00 2027`.
    let started = output_of("sysctl", &["-n", "kern.boottime"]);
    let started = started.split("sec = ").nth(1).unwrap();
    let started: i64 = started.split(',').next().unwrap().parse().unwrap();
    let now: i64 = output_of("date", &["+%s"]).parse().unwrap();
    let up = i64::try_from(facts().system_uptime.unwrap().seconds).unwrap();
    // The two are asked moments apart.
    assert!((now - started - up).abs() < 60, "{up} since {started}");
}
