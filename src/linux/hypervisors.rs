//! What a Linux host runs inside, from the same signs its kind is told by.

use crate::hypervisors::{
    Docker, HyperV, Hypervisors, Kvm, Lxc, OpenVz, SystemdNspawn, VirtualBox, Vmware, Xen,
    XenContext,
};
use crate::linux::virtualization::{Signs, Slower};

/// Who makes the devices Xen gives a domain it makes up the hardware for.
const XEN_VENDOR: u16 = 0x5853;

/// Each thing the host runs inside, or nothing if it's in none. `container`
/// and `machine` are the kinds its signs come to.
pub(super) fn hypervisors(
    signs: &Signs,
    container: Option<&str>,
    machine: &str,
    slower: &impl Slower,
) -> Option<Hypervisors> {
    let text = |part: Option<&str>| part.map(str::to_string);
    let in_container = |kind: &str| container == Some(kind);
    let on = |kind: &str| machine == kind;
    let hypervisors = Hypervisors {
        docker: in_container("docker").then(|| Docker {
            id: text(signs.docker_id()),
        }),
        lxc: in_container("lxc").then(|| Lxc {
            name: text(signs.lxc_name()),
        }),
        systemd_nspawn: in_container("systemd_nspawn").then(|| SystemdNspawn {
            id: signs.machine_id.clone(),
        }),
        hyperv: on("hyperv").then_some(HyperV {}),
        kvm: kvm(signs, machine),
        openvz: signs.openvz_number().map(|id| OpenVz { id, host: id == 0 }),
        virtualbox: on("virtualbox").then_some(VirtualBox {}),
        vmware: on("vmware").then_some(Vmware {}),
        xen: machine.starts_with("xen").then(|| xen(signs, slower)),
    };
    (!hypervisors.is_empty()).then_some(hypervisors)
}

/// KVM is behind Google's machines and OpenStack's as well as its own, and
/// the machine's maker says whose it is.
fn kvm(signs: &Signs, machine: &str) -> Option<Kvm> {
    let product = signs.product.as_deref().unwrap_or_default();
    let maker = signs.maker.as_deref().unwrap_or_default();
    let is_kvm = matches!(machine, "kvm" | "gce") || product.contains("OpenStack");
    is_kvm.then(|| Kvm {
        google: maker == "Google",
        openstack: maker.starts_with("OpenStack"),
        amazon: maker.starts_with("Amazon"),
    })
}

/// A domain Xen makes up the hardware for is named so by its maker, or has a
/// device of Xen's. Any other is one whose kernel knows it's Xen's.
fn xen(signs: &Signs, slower: &impl Slower) -> Xen {
    let product = signs.product.as_deref().unwrap_or_default();
    let made_up = product.contains("HVM domU")
        || slower
            .devices()
            .iter()
            .any(|device| device.vendor == XEN_VENDOR);
    Xen {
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
    use crate::linux::virtualization::Device;

    /// The devices a made-up host has.
    struct Made(Vec<Device>);

    impl Slower for Made {
        fn devices(&self) -> Vec<Device> {
            self.0.clone()
        }

        fn processor_is_provided(&self) -> bool {
            true
        }
    }

    /// What a host with these signs and no devices runs inside.
    fn inside(signs: &Signs, container: Option<&str>, machine: &str) -> Hypervisors {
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
        assert_eq!(
            hypervisors(&host, None, "physical", &Made(Vec::new())),
            None
        );
        // Nor does one of a kind there's nothing more to say of.
        assert_eq!(hypervisors(&host, None, "generic", &Made(Vec::new())), None);
    }

    #[test]
    fn a_container_is_given_with_what_it_is_known_by() {
        let docker = Signs {
            cgroups: "12:devices:/docker/0a1b2c\n".to_string(),
            ..Signs::default()
        };
        let known = inside(&docker, Some("docker"), "physical").docker.unwrap();
        assert_eq!(known.id.as_deref(), Some("0a1b2c"));
        // One that's only told by the file Docker leaves has no more to give.
        let unnamed = inside(&Signs::default(), Some("docker"), "physical");
        assert_eq!(unnamed.docker, Some(Docker { id: None }));

        let lxc = Signs {
            cgroups: "12:devices:/lxc/web-1/init.scope\n".to_string(),
            ..Signs::default()
        };
        let known = inside(&lxc, Some("lxc"), "physical").lxc.unwrap();
        assert_eq!(known.name.as_deref(), Some("web-1"));

        let nspawn = Signs {
            machine_id: Some("0123456789abcdef".to_string()),
            ..Signs::default()
        };
        let known = inside(&nspawn, Some("systemd_nspawn"), "physical");
        let id = known.systemd_nspawn.unwrap().id;
        assert_eq!(id.as_deref(), Some("0123456789abcdef"));
        // A machine ID alone doesn't make a container, as every host has one.
        assert_eq!(inside(&nspawn, None, "physical"), Hypervisors::default());
        // Podman's have nothing said of them, as in facter.
        assert_eq!(
            inside(&Signs::default(), Some("podman"), "physical"),
            Hypervisors::default()
        );
    }

    #[test]
    fn a_container_on_a_virtual_machine_runs_inside_both() {
        let signs = made("QEMU", "Standard PC (Q35 + ICH9, 2009)");
        let both = inside(&signs, Some("docker"), "kvm");
        assert!(both.docker.is_some());
        assert_eq!(both.kvm, Some(Kvm::default()));
    }

    #[test]
    fn kvm_says_whose_it_is() {
        let whose = |maker: &str, product: &str, machine: &str| {
            inside(&made(maker, product), None, machine).kvm
        };
        let google = Kvm {
            google: true,
            ..Kvm::default()
        };
        assert_eq!(
            whose("Google", "Google Compute Engine", "gce"),
            Some(google)
        );
        let amazon = Kvm {
            amazon: true,
            ..Kvm::default()
        };
        assert_eq!(whose("Amazon EC2", "t3.micro", "kvm"), Some(amazon));
        let openstack = Kvm {
            openstack: true,
            ..Kvm::default()
        };
        assert_eq!(
            whose("OpenStack Foundation", "OpenStack Nova", "kvm"),
            Some(openstack)
        );
        assert_eq!(whose("QEMU", "Standard PC", "kvm"), Some(Kvm::default()));
        // One of Amazon's that's a whole machine to itself isn't KVM's.
        assert_eq!(whose("Amazon EC2", "c5.metal", "physical"), None);
        assert_eq!(whose("QEMU", "QEMU Virtual Machine", "qemu"), None);
    }

    #[test]
    fn a_machine_of_another_kind_is_given_by_its_name() {
        let host = made("", "");
        assert_eq!(inside(&host, None, "hyperv").hyperv, Some(HyperV {}));
        assert_eq!(
            inside(&host, None, "virtualbox").virtualbox,
            Some(VirtualBox {})
        );
        assert_eq!(inside(&host, None, "vmware").vmware, Some(Vmware {}));
    }

    #[test]
    fn openvz_gives_the_number_and_whether_it_is_the_host() {
        let numbered = |status: &str| Signs {
            openvz: true,
            status: status.to_string(),
            ..Signs::default()
        };
        let container = inside(&numbered("envID:\t101\n"), None, "openvzve");
        assert_eq!(
            container.openvz,
            Some(OpenVz {
                id: 101,
                host: false
            })
        );
        let host = inside(&numbered("envID:\t0\n"), None, "openvzhn");
        assert_eq!(host.openvz, Some(OpenVz { id: 0, host: true }));
    }

    #[test]
    fn xen_says_how_the_domain_is_run_and_what_it_may_do() {
        let rights = |rights: &str| Signs {
            xen_rights: Some(rights.to_string()),
            ..Signs::default()
        };
        let first = inside(&rights("control_d\n"), None, "xen0").xen.unwrap();
        assert_eq!(first.context, XenContext::Pv);
        assert_eq!(first.privileged, Some(true));

        let guest = inside(&rights(""), None, "xenu").xen.unwrap();
        assert_eq!(guest.context, XenContext::Pv);
        assert_eq!(guest.privileged, Some(false));

        // Made-up hardware is named so, or has a device of Xen's.
        let named = inside(&made("Xen", "HVM domU"), None, "xenhvm");
        assert_eq!(named.xen.unwrap().context, XenContext::Hvm);
        let device = Device {
            vendor: XEN_VENDOR,
            device: 0x0001,
        };
        let with_device = hypervisors(&rights(""), None, "xenu", &Made(vec![device]));
        let xen = with_device.unwrap().xen.unwrap();
        assert_eq!(xen.context, XenContext::Hvm);
    }
}
