//! What a Linux host runs inside, from the same signs its kind is told by.

use crate::Virtualization::{self, *};
use crate::hypervisors::{
    Docker as InDocker, HyperV as OnHyperV, Hypervisors, Kvm as OnKvm, Lxc as InLxc, OpenVz,
    SystemdNspawn as InSystemdNspawn, VirtualBox as OnVirtualBox, Vmware as OnVmware, Xen as OnXen,
    XenContext,
};
use crate::linux::signs::{Hardware, Signs};

/// Who makes the devices Xen gives a domain it makes up the hardware for.
const XEN_VENDOR: u16 = 0x5853;

/// Each thing the host runs inside, or nothing if it's in none. `container`
/// and `machine` are the kinds its signs come to.
pub(super) fn hypervisors(
    signs: &Signs,
    container: Option<Virtualization>,
    machine: Virtualization,
    hardware: &impl Hardware,
) -> Option<Hypervisors> {
    let text = |part: Option<&str>| part.map(str::to_string);
    let in_container = |kind| container == Some(kind);
    let on = |kind| machine == kind;
    let hypervisors = Hypervisors {
        docker: in_container(Docker).then(|| InDocker {
            id: text(signs.docker_id()),
        }),
        lxc: in_container(Lxc).then(|| InLxc {
            name: text(signs.lxc_name()),
        }),
        systemd_nspawn: in_container(SystemdNspawn).then(|| InSystemdNspawn {
            id: signs.machine_id.clone(),
        }),
        hyperv: on(HyperV).then_some(OnHyperV {}),
        kvm: kvm(signs, machine),
        openvz: signs.openvz_number().map(|id| OpenVz { id, host: id == 0 }),
        virtualbox: on(VirtualBox).then_some(OnVirtualBox {}),
        vmware: on(Vmware).then_some(OnVmware {}),
        xen: matches!(machine, XenHost | XenGuest | XenHvm).then(|| xen(signs, machine, hardware)),
    };
    (!hypervisors.is_empty()).then_some(hypervisors)
}

/// KVM is behind Google's machines and OpenStack's as well as its own, and
/// the machine's maker says whose it is.
fn kvm(signs: &Signs, machine: Virtualization) -> Option<OnKvm> {
    let product = signs.product.as_deref().unwrap_or_default();
    let maker = signs.maker();
    let is_kvm = matches!(machine, Kvm | Gce) || product.contains("OpenStack");
    is_kvm.then(|| OnKvm {
        google: maker == "Google",
        openstack: maker.starts_with("OpenStack"),
        amazon: maker.starts_with("Amazon"),
    })
}

/// A domain Xen makes up the hardware for is told so by its processor, is
/// named so by its maker, or has a device of Xen's. Any other is one whose
/// kernel knows it's Xen's.
fn xen(signs: &Signs, machine: Virtualization, hardware: &impl Hardware) -> OnXen {
    let product = signs.product.as_deref().unwrap_or_default();
    let made_up = machine == XenHvm
        || product.contains("HVM domU")
        || hardware.devices().any(|device| device.vendor == XEN_VENDOR);
    OnXen {
        context: if made_up {
            XenContext::Hvm
        } else {
            XenContext::Pv
        },
        privileged: Some(signs.controls_xen()),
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
    fn inside(
        signs: &Signs,
        container: Option<Virtualization>,
        machine: Virtualization,
    ) -> Hypervisors {
        hypervisors(signs, container, machine, &Made(Vec::new())).unwrap_or_default()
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
        assert_eq!(hypervisors(&host, None, Physical, &nothing), None);
        // Nor does one of a kind there's nothing more to say of.
        assert_eq!(hypervisors(&host, None, Generic, &nothing), None);
        assert_eq!(hypervisors(&host, Some(Podman), Physical, &nothing), None);
    }

    #[test]
    fn a_container_is_given_with_what_it_is_known_by() {
        let docker = Signs {
            cgroups: "12:devices:/docker/0a1b2c\n".to_string(),
            ..Signs::default()
        };
        let known = inside(&docker, Some(Docker), Physical).docker.unwrap();
        assert_eq!(known.id.as_deref(), Some("0a1b2c"));
        // One that's only told by the file Docker leaves has no more to give.
        let unnamed = inside(&Signs::default(), Some(Docker), Physical);
        assert_eq!(unnamed.docker, Some(InDocker { id: None }));

        let lxc = Signs {
            cgroups: "12:devices:/lxc/web-1/init.scope\n".to_string(),
            ..Signs::default()
        };
        let known = inside(&lxc, Some(Lxc), Physical).lxc.unwrap();
        assert_eq!(known.name.as_deref(), Some("web-1"));

        let nspawn = Signs {
            machine_id: Some("0123456789abcdef".to_string()),
            ..Signs::default()
        };
        let known = inside(&nspawn, Some(SystemdNspawn), Physical);
        let id = known.systemd_nspawn.unwrap().id;
        assert_eq!(id.as_deref(), Some("0123456789abcdef"));
        // A machine ID alone doesn't make a container, as every host has one.
        assert!(inside(&nspawn, None, Physical).is_empty());
    }

    #[test]
    fn a_container_on_a_virtual_machine_runs_inside_both() {
        let signs = made("QEMU", "Standard PC (Q35 + ICH9, 2009)");
        let both = inside(&signs, Some(Docker), Kvm);
        assert!(both.docker.is_some());
        assert_eq!(both.kvm, Some(OnKvm::default()));
    }

    #[test]
    fn kvm_says_whose_it_is() {
        let whose =
            |maker: &str, product: &str, machine| inside(&made(maker, product), None, machine).kvm;
        let google = OnKvm {
            google: true,
            ..OnKvm::default()
        };
        assert_eq!(whose("Google", "Google Compute Engine", Gce), Some(google));
        let amazon = OnKvm {
            amazon: true,
            ..OnKvm::default()
        };
        assert_eq!(whose("Amazon EC2", "t3.micro", Kvm), Some(amazon));
        let openstack = OnKvm {
            openstack: true,
            ..OnKvm::default()
        };
        assert_eq!(
            whose("OpenStack Foundation", "OpenStack Nova", Kvm),
            Some(openstack)
        );
        assert_eq!(whose("QEMU", "Standard PC", Kvm), Some(OnKvm::default()));
        // One of Amazon's that's a whole machine to itself isn't KVM's.
        assert_eq!(whose("Amazon EC2", "c5.metal", Physical), None);
        assert_eq!(whose("QEMU", "QEMU Virtual Machine", Qemu), None);
    }

    #[test]
    fn a_machine_of_another_kind_is_given_by_its_name() {
        let host = made("", "");
        assert_eq!(inside(&host, None, HyperV).hyperv, Some(OnHyperV {}));
        assert_eq!(
            inside(&host, None, VirtualBox).virtualbox,
            Some(OnVirtualBox {})
        );
        assert_eq!(inside(&host, None, Vmware).vmware, Some(OnVmware {}));
    }

    #[test]
    fn openvz_gives_the_number_and_whether_it_is_the_host() {
        let numbered = |status: &str| Signs {
            openvz: true,
            status: status.to_string(),
            ..Signs::default()
        };
        let container = inside(&numbered("envID:\t101\n"), None, OpenVzContainer);
        assert_eq!(
            container.openvz,
            Some(OpenVz {
                id: 101,
                host: false
            })
        );
        let host = inside(&numbered("envID:\t0\n"), None, OpenVzHost);
        assert_eq!(host.openvz, Some(OpenVz { id: 0, host: true }));
    }

    #[test]
    fn xen_says_how_the_domain_is_run_and_what_it_may_do() {
        let rights = |rights: &str| Signs {
            in_xen: true,
            xen_rights: Some(rights.to_string()),
            ..Signs::default()
        };
        let first = inside(&rights("control_d\n"), None, XenHost).xen.unwrap();
        assert_eq!(first.context, XenContext::Pv);
        assert_eq!(first.privileged, Some(true));

        let guest = inside(&rights(""), None, XenGuest).xen.unwrap();
        assert_eq!(guest.context, XenContext::Pv);
        assert_eq!(guest.privileged, Some(false));

        // Made-up hardware is told by its processor, is named so, or has a
        // device of Xen's.
        let told = inside(&Signs::default(), None, XenHvm).xen.unwrap();
        assert_eq!(told.context, XenContext::Hvm);
        let named = inside(&made("Xen", "HVM domU"), None, XenGuest);
        assert_eq!(named.xen.unwrap().context, XenContext::Hvm);
        let device = Device {
            vendor: XEN_VENDOR,
            device: 0x0001,
        };
        let with_device = hypervisors(&rights(""), None, XenGuest, &Made(vec![device]));
        assert_eq!(with_device.unwrap().xen.unwrap().context, XenContext::Hvm);
    }
}
