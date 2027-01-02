//! What a Linux host runs inside, from the same signs its kind is told by.

use crate::Virtualization::{self, *};
use crate::guest_rules::{if_any, on_machine};
use crate::hypervisors::{self, Hypervisors, XenContext};
use crate::linux::signs::{Hardware, Signs};
use crate::linux::virtualization::by_device;

/// Each thing the host runs inside, or nothing if it's in none. `container`
/// and `machine` are the kinds its signs come to.
pub(super) fn inside(
    signs: &Signs,
    container: Option<Virtualization>,
    machine: Virtualization,
    hardware: &impl Hardware,
) -> Option<Hypervisors> {
    let text = |part: Option<&str>| part.map(str::to_string);
    let in_container = |kind| container == Some(kind);
    let product = signs.product.as_deref().unwrap_or_default();
    if_any(Hypervisors {
        docker: in_container(Docker).then(|| hypervisors::Docker {
            id: text(signs.docker_id()),
        }),
        lxc: in_container(Lxc).then(|| hypervisors::Lxc {
            name: text(signs.lxc_name()),
        }),
        systemd_nspawn: in_container(SystemdNspawn).then(|| hypervisors::SystemdNspawn {
            id: signs.machine_id.clone(),
        }),
        openvz: signs.openvz_id().map(|id| hypervisors::OpenVz {
            id: id.parse().ok(),
            host: id == "0",
        }),
        xen: matches!(machine, XenHost | XenGuest | XenHvm).then(|| xen(signs, machine, hardware)),
        ..on_machine(machine, signs.maker(), product)
    })
}

/// A domain Xen makes up the hardware for is told so by its processor, is
/// named so by its maker, or has a device of Xen's. Any other is one whose
/// kernel knows it's Xen's.
fn xen(signs: &Signs, machine: Virtualization, hardware: &impl Hardware) -> hypervisors::Xen {
    let product = signs.product.as_deref().unwrap_or_default();
    let made_up = machine == XenHvm
        || product.contains("HVM domU")
        || hardware
            .devices()
            .any(|device| by_device(device) == Some(XenHvm));
    hypervisors::Xen {
        context: if made_up {
            XenContext::Hvm
        } else {
            XenContext::Pv
        },
        privileged: signs.controls_xen(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::signs::Device;

    /// The devices a made-up host has, on a processor that can't say what
    /// provides it.
    struct Made(Vec<Device>);

    impl Hardware for Made {
        fn processor(&self) -> Option<Virtualization> {
            None
        }

        fn devices(&self) -> Box<dyn Iterator<Item = Device> + '_> {
            Box::new(self.0.iter().copied())
        }
    }

    /// What a host with these signs and no devices runs inside.
    fn within(
        signs: &Signs,
        container: Option<Virtualization>,
        machine: Virtualization,
    ) -> Hypervisors {
        inside(signs, container, machine, &Made(Vec::new())).unwrap_or_default()
    }

    fn made(maker: &str, product: &str) -> Signs {
        Signs {
            maker: Some(maker.to_string()),
            product: Some(product.to_string()),
            ..Signs::default()
        }
    }

    #[test]
    fn a_physical_host_in_no_container_runs_inside_nothing() {
        let host = made("Dell Inc.", "PowerEdge R650");
        let nothing = Made(Vec::new());
        assert_eq!(inside(&host, None, Physical, &nothing), None);
        // Nor does one of a kind there's nothing more to say of.
        assert_eq!(inside(&host, None, Generic, &nothing), None);
        assert_eq!(inside(&host, Some(Podman), Physical, &nothing), None);
    }

    #[test]
    fn a_container_is_given_with_what_it_is_known_by() {
        let grouped = |cgroups: &str| Signs {
            cgroups: cgroups.to_string(),
            ..Signs::default()
        };
        let docker = |cgroups: &str| {
            let known = within(&grouped(cgroups), Some(Docker), Physical);
            known.docker.unwrap().id
        };
        assert_eq!(
            docker("12:devices:/docker/0a1b2c\n").as_deref(),
            Some("0a1b2c")
        );
        // Not the groups the container has made under its own.
        let with_systemd = docker("1:name=systemd:/docker/0a1b2c/init.scope\n");
        assert_eq!(with_systemd.as_deref(), Some("0a1b2c"));
        // One that's only told by the file Docker leaves has no more to give.
        assert_eq!(docker("0::/\n"), None);

        let lxc = grouped("12:devices:/lxc/web-1/init.scope\n");
        let known = within(&lxc, Some(Lxc), Physical).lxc.unwrap();
        assert_eq!(known.name.as_deref(), Some("web-1"));

        let nspawn = Signs {
            machine_id: Some("0123456789abcdef".to_string()),
            ..Signs::default()
        };
        let known = within(&nspawn, Some(SystemdNspawn), Physical);
        let id = known.systemd_nspawn.unwrap().id;
        assert_eq!(id.as_deref(), Some("0123456789abcdef"));
        // A machine ID alone doesn't make a container, as every host has one.
        assert!(within(&nspawn, None, Physical).is_empty());
    }

    #[test]
    fn a_container_on_a_virtual_machine_runs_inside_both() {
        let signs = made("QEMU", "Standard PC (Q35 + ICH9, 2009)");
        let both = within(&signs, Some(Docker), Kvm);
        assert!(both.docker.is_some());
        assert_eq!(both.kvm, Some(hypervisors::Kvm::default()));
    }

    #[test]
    fn a_machine_is_on_kvm_only_if_its_kind_says_so() {
        let on_kvm =
            |maker: &str, product: &str, machine| within(&made(maker, product), None, machine).kvm;
        assert!(on_kvm("Amazon EC2", "t3.micro", Kvm).unwrap().amazon);
        assert!(
            on_kvm("OpenStack Foundation", "OpenStack Nova", Kvm)
                .unwrap()
                .openstack
        );
        // One of OpenStack's that KVM isn't behind, whatever it's named.
        assert_eq!(on_kvm("OpenStack Foundation", "OpenStack Nova", Qemu), None);
        // One of Amazon's that's a whole machine to itself.
        assert_eq!(on_kvm("Amazon EC2", "c5.metal", Physical), None);
    }

    #[test]
    fn openvz_gives_the_number_and_whether_it_is_the_host() {
        let numbered = |status: &str| Signs {
            openvz: true,
            status: status.to_string(),
            ..Signs::default()
        };
        let openvz = |status: &str| within(&numbered(status), None, Physical).openvz.unwrap();
        let container = openvz("envID:\t101\n");
        assert_eq!((container.id, container.host), (Some(101), false));
        let host = openvz("envID:\t0\n");
        assert_eq!((host.id, host.host), (Some(0), true));
        // One the kernel knows by something other than a number.
        let named = openvz("envID:\t0a1b2c3d-4e5f\n");
        assert_eq!((named.id, named.host), (None, false));
    }

    #[test]
    fn xen_says_how_the_domain_is_run_and_what_it_may_do() {
        let rights = |rights: &str| Signs {
            in_xen: true,
            xen_rights: Some(rights.to_string()),
            ..Signs::default()
        };
        let first = within(&rights("control_d\n"), None, XenHost).xen.unwrap();
        assert_eq!(first.context, XenContext::Pv);
        assert_eq!(first.privileged, Some(true));

        let guest = within(&rights(""), None, XenGuest).xen.unwrap();
        assert_eq!(guest.context, XenContext::Pv);
        assert_eq!(guest.privileged, Some(false));

        // Where Xen doesn't say what the domain may do, neither does this.
        let unsaid = Signs {
            in_xen: true,
            ..Signs::default()
        };
        let unknown = within(&unsaid, None, XenGuest).xen.unwrap();
        assert_eq!(unknown.privileged, None);

        // Made-up hardware is told by its processor, is named so, or has a
        // device of Xen's.
        let told = within(&Signs::default(), None, XenHvm).xen.unwrap();
        assert_eq!(told.context, XenContext::Hvm);
        let named = within(&made("Xen", "HVM domU"), None, XenGuest);
        assert_eq!(named.xen.unwrap().context, XenContext::Hvm);
        let device = Device {
            vendor: 0x5853,
            device: 0x0001,
        };
        let with_device = inside(&rights(""), None, XenGuest, &Made(vec![device]));
        assert_eq!(with_device.unwrap().xen.unwrap().context, XenContext::Hvm);
    }
}
