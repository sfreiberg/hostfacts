//! What kind of machine the host is: a physical one, or a virtual machine or
//! a container, and whose. The kinds are named as facter names them.

use crate::Hypervisors;

/// What kind of machine the host is, and what it runs inside where the
/// system has a way to tell.
pub(crate) struct Virtualization {
    pub(crate) kind: String,
    pub(crate) hypervisors: Option<Hypervisors>,
}

/// A machine that's nothing but itself.
pub(crate) const PHYSICAL: &str = "physical";

/// The kinds that run on a machine of their own and keep others on it: Xen's
/// first domain, and the hosts of OpenVZ and Linux-VServer containers.
const HOSTS: [&str; 3] = ["xen0", "openvzhn", "vserver_host"];

/// Whether a kind of machine is one that runs inside another.
pub(crate) fn is_virtual(kind: &str) -> bool {
    kind != PHYSICAL && !HOSTS.contains(&kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_is_virtual_unless_it_runs_on_itself() {
        for kind in ["kvm", "docker", "xenu", "openvzve", "vserver", "generic"] {
            assert!(is_virtual(kind), "{kind}");
        }
        for kind in ["physical", "xen0", "openvzhn", "vserver_host"] {
            assert!(!is_virtual(kind), "{kind}");
        }
    }
}
