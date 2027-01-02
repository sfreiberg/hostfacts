//! What kind of machine Linux runs on, from what the kernel shows of it in
//! `/proc`, `/sys`, `/run` and `/dev`.
//!
//! The kinds are told as facter tells them and in its order, except that no
//! program is run to ask. Where facter reads what `lspci` prints, the devices
//! are read from where `lspci` reads them, and `virt-what` isn't asked at all.
//! A virtual machine that nothing names is still told for one by its
//! processor, which facter leaves to `virt-what`.
//!
//! A processor that says what provides it has the last word. The devices are
//! only gone by on one that doesn't say, as a device of KVM's is on other
//! hypervisors' machines too.

use crate::Dmi;
use crate::Virtualization::{self, *};
use crate::guest_rules::{of_amazons, of_maker, of_processor};
use crate::linux::hypervisors::inside;
use crate::linux::signs::{Device, Hardware, Signs, ThisHost};
use crate::virtualization::Machine;

/// What a virtual machine's name has in it, and the kind each is. The first
/// that's found counts, so a `KVM Virtual Machine` is KVM's and a `QEMU
/// Virtual Machine` is QEMU's, and neither is Hyper-V's.
const PRODUCTS: [(&str, Virtualization); 13] = [
    ("VMware", Vmware),
    ("VirtualBox", VirtualBox),
    ("Parallels", Parallels),
    ("KVM", Kvm),
    ("QEMU", Qemu),
    ("Virtual Machine", HyperV),
    ("RHEV Hypervisor", Rhev),
    ("oVirt Node", Ovirt),
    ("HVM domU", XenHvm),
    ("Bochs", Bochs),
    ("OpenBSD", Vmm),
    ("BHYVE", Bhyve),
    // Apple's own hypervisor, which gives its guests KVM's devices.
    ("Apple Virtualization", Generic),
];

/// What a machine's description says it's a guest of, and the kind each is.
const DESCRIBED: [(&str, Virtualization); 3] = [
    ("linux,kvm", Kvm),
    ("xen,xen", XenGuest),
    ("vmware", Vmware),
];

/// What the first process is told it runs in, and the kind each is.
const CONTAINERS: [(&str, Virtualization); 7] = [
    ("wsl", Wsl),
    ("docker", Docker),
    ("lxc", Lxc),
    ("lxc-virtwhat", LxcVirtWhat),
    ("podman", Podman),
    ("crio", Crio),
    ("systemd-nspawn", SystemdNspawn),
];
/// The kind of virtual machine that has a device, if only one does.
pub(super) fn by_device(device: Device) -> Option<Virtualization> {
    match (device.vendor, device.device) {
        (0x80ee, _) => Some(VirtualBox),
        (0x5853, _) => Some(XenHvm),
        // Microsoft's display adapter for Hyper-V.
        (0x1414, 0x5353) => Some(HyperV),
        (0x15ad, _) => Some(Vmware),
        (0x1ab8, _) => Some(Parallels),
        // Red Hat's virtio devices, which a KVM guest is given.
        (0x1af4, 0x1000..=0x107f) => Some(Kvm),
        _ => None,
    }
}

/// The kind of machine this is, and what it runs inside. Who made it and
/// what they called it are read here and not taken from `dmi`, which on a
/// board with no such record has another name for it.
pub(crate) fn virtualization(_dmi: &Dmi) -> Machine {
    Signs::read().told(&ThisHost)
}

impl Signs {
    /// What the signs come to: the kind the host is given, which is its
    /// container's if it's in one and otherwise its machine's, and what it
    /// runs inside. A container is on a machine of some kind, so that's
    /// worked out either way.
    pub(super) fn told(&self, hardware: &impl Hardware) -> Machine {
        let container = self.container();
        let machine = self.machine(hardware);
        Machine {
            kind: container.unwrap_or(machine),
            inside: inside(self, container, machine, hardware),
        }
    }

    /// The kind of machine it is, whatever container it may be in on it: the
    /// first there's a sign of, looked for in facter's order, and then what
    /// facter leaves to `virt-what`.
    pub(super) fn machine(&self, hardware: &impl Hardware) -> Virtualization {
        self.by_firmware()
            .or_else(|| self.xen())
            .or_else(|| self.by_product())
            .or_else(|| self.by_processor(hardware))
            .or_else(|| self.by_description())
            .or_else(|| hardware.devices().find_map(by_device))
            .or_else(|| of_maker(self.maker()))
            .unwrap_or(Physical)
    }

    /// A container is known by the control groups of its first process, by
    /// the file Docker or Podman leaves, by what the first process is told,
    /// or by the number its kernel gives it. The host that numbered
    /// containers are on is told here too, and is on a machine like them.
    pub(super) fn container(&self) -> Option<Virtualization> {
        if self.docker_file || self.docker_id().is_some() {
            return Some(Docker);
        }
        if self.lxc_name().is_some() {
            return Some(Lxc);
        }
        // A zone of illumos is told it's in one, and is known further on by
        // its kernel.
        if let Some(told) = self.container.as_deref().filter(|told| *told != "zone") {
            let known = CONTAINERS.iter().find(|(name, _)| *name == told);
            // One of a kind that isn't known here is a container all the same.
            return Some(known.map_or(Generic, |(_, kind)| *kind));
        }
        if self.podman_file {
            return Some(Podman);
        }
        // Windows's own Linux is told so only where systemd runs in it, and
        // is always on a kernel Microsoft names for it.
        let release = self.kernel_release.as_deref().unwrap_or_default();
        if release.contains("Microsoft") || release.contains("microsoft") {
            return Some(Wsl);
        }
        self.openvz().or_else(|| self.vserver())
    }

    /// The kind the processor says, if it's of a kind that says, which
    /// settles it: one that nothing provides is a physical machine's. Xen
    /// only shows itself this way to a domain it makes up the hardware for.
    fn by_processor(&self, hardware: &impl Hardware) -> Option<Virtualization> {
        match of_processor(hardware.processor(), self.maker())? {
            Xen => Some(XenHvm),
            kind => Some(kind),
        }
    }

    /// Google's machines say so in their firmware, and a zone of illumos that
    /// passes for Linux says so where the kernel's version would be.
    fn by_firmware(&self) -> Option<Virtualization> {
        let google = |vendor: &String| vendor.contains("Google");
        if self.bios_vendor.as_ref().is_some_and(google) {
            return Some(Gce);
        }
        (self.kernel_version.as_deref() == Some("BrandZ virtual linux")).then_some(IllumosLx)
    }

    /// OpenVZ numbers its containers, and the host they're on is number 0.
    fn openvz(&self) -> Option<Virtualization> {
        match self.openvz_id()? {
            "0" => Some(OpenVzHost),
            _ => Some(OpenVzContainer),
        }
    }

    /// Linux-VServer does the same, under either of two names.
    fn vserver(&self) -> Option<Virtualization> {
        match self.vserver_id()? {
            "0" => Some(VserverHost),
            _ => Some(Vserver),
        }
    }

    /// Xen's first domain is the one let to control the others. facter takes
    /// any with the device they're run through for it, which a guest can
    /// have too.
    fn xen(&self) -> Option<Virtualization> {
        if self.controls_xen() == Some(true) {
            Some(XenHost)
        } else {
            (self.in_xen || self.xen_disk).then_some(XenGuest)
        }
    }

    /// A virtual machine's maker is its hypervisor, which names it after
    /// itself. Amazon's newer machines run on KVM and are named for their
    /// size, but for the ones that are a whole machine to themselves.
    fn by_product(&self) -> Option<Virtualization> {
        let product = self.product.as_deref().unwrap_or_default();
        let amazon = |vendor: &String| vendor.contains("Amazon EC2");
        if self.bios_vendor.as_ref().is_some_and(amazon) {
            return of_amazons(product);
        }
        let known = PRODUCTS.iter().find(|(part, _)| product.contains(part));
        known.map(|(_, kind)| *kind)
    }

    /// A machine described to the kernel by its firmware, as most are that
    /// aren't PCs, has what it's a guest of in the description.
    fn by_description(&self) -> Option<Virtualization> {
        let guest_of = self.described_guest_of.as_deref()?;
        let known = DESCRIBED
            .iter()
            .find(|(start, _)| guest_of.starts_with(start));
        Some(known.map_or(Generic, |(_, kind)| *kind))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hardware of a made-up host.
    #[derive(Default)]
    struct Made {
        /// What its processor says, which is nothing on one that can't.
        processor: Option<Virtualization>,
        devices: Vec<Device>,
    }

    impl Hardware for Made {
        fn processor(&self) -> Option<Virtualization> {
            self.processor
        }

        fn devices(&self) -> Box<dyn Iterator<Item = Device> + '_> {
            Box::new(self.devices.iter().copied())
        }
    }

    /// A host that should have been told before its hardware was asked.
    struct Unasked;

    impl Hardware for Unasked {
        fn processor(&self) -> Option<Virtualization> {
            panic!("the processor was asked")
        }

        fn devices(&self) -> Box<dyn Iterator<Item = Device> + '_> {
            panic!("the devices were read")
        }
    }

    /// The kind of a host with these signs and hardware that says nothing.
    fn kind(signs: &Signs) -> Virtualization {
        signs.told(&Made::default()).kind
    }

    /// Hardware whose processor says this of what provides it.
    fn processor(says: Virtualization) -> Made {
        Made {
            processor: Some(says),
            devices: Vec::new(),
        }
    }

    /// Hardware with these devices, and a processor that can't say.
    fn devices(devices: &[Device]) -> Made {
        Made {
            processor: None,
            devices: devices.to_vec(),
        }
    }

    fn product(name: &str) -> Signs {
        Signs {
            product: Some(name.to_string()),
            ..Signs::default()
        }
    }

    fn device(vendor: u16, device: u16) -> Device {
        Device { vendor, device }
    }

    #[test]
    fn a_host_that_shows_nothing_is_physical() {
        assert_eq!(kind(&Signs::default()), Physical);
        assert_eq!(kind(&product("PowerEdge R650")), Physical);
        // Every host has control groups, and most have devices.
        let ordinary = Signs {
            cgroups: "0::/init.scope\n".to_string(),
            status: "Name:\tcat\nPid:\t4242\n".to_string(),
            maker: Some("Dell Inc.".to_string()),
            ..product("PowerEdge R650")
        };
        let hardware = devices(&[device(0x8086, 0x1237), device(0x10de, 0x1c82)]);
        assert_eq!(ordinary.told(&hardware).kind, Physical);
        assert_eq!(ordinary.told(&processor(Physical)).kind, Physical);
    }

    #[test]
    fn a_container_is_known_by_its_first_process() {
        let grouped = |cgroups: &str| Signs {
            cgroups: cgroups.to_string(),
            ..Signs::default()
        };
        assert_eq!(kind(&grouped("12:devices:/docker/0a1b2c\n")), Docker);
        assert_eq!(kind(&grouped("0::/system.slice/docker/0a1b2c\n")), Docker);
        assert_eq!(kind(&grouped("12:devices:/lxc/web-1\n")), Lxc);
        // A group that's only named for one holds none.
        assert_eq!(kind(&grouped("12:devices:/docker/\n")), Physical);
        assert_eq!(kind(&grouped("12:devices:/lxc/\n")), Physical);

        let docker_file = Signs {
            docker_file: true,
            ..Signs::default()
        };
        assert_eq!(kind(&docker_file), Docker);

        let told = |container: &str| Signs {
            container: Some(container.to_string()),
            ..Signs::default()
        };
        assert_eq!(kind(&told("lxc")), Lxc);
        assert_eq!(kind(&told("docker")), Docker);
        assert_eq!(kind(&told("podman")), Podman);
        assert_eq!(kind(&told("crio")), Crio);
        assert_eq!(kind(&told("systemd-nspawn")), SystemdNspawn);
        // One of a kind that isn't known here is a container all the same.
        assert_eq!(kind(&told("oci")), Generic);
        assert_eq!(kind(&told("wsl")), Wsl);

        let podman_file = Signs {
            podman_file: true,
            ..Signs::default()
        };
        assert_eq!(kind(&podman_file), Podman);
    }

    #[test]
    fn windowss_own_linux_is_known_with_systemd_or_without() {
        let on = |release: &str| Signs {
            kernel_release: Some(release.to_string()),
            ..Signs::default()
        };
        let wsl = on("5.15.167.4-microsoft-standard-WSL2");
        // Whatever its processor says, which is Hyper-V.
        assert_eq!(wsl.told(&processor(HyperV)).kind, Wsl);
        assert_eq!(kind(&on("4.4.0-19041-Microsoft")), Wsl);
        // Microsoft's cloud has kernels of its own that aren't this.
        assert_eq!(kind(&on("6.8.0-1017-azure")), Physical);
    }

    #[test]
    fn a_container_is_told_before_the_machine_it_is_on() {
        let contained = Signs {
            docker_file: true,
            bios_vendor: Some("Google".to_string()),
            maker: Some("Google".to_string()),
            ..product("Google Compute Engine")
        };
        let told = contained.told(&Unasked);
        assert_eq!(told.kind, Docker);
        // And its machine is told as well.
        assert!(told.inside.unwrap().kvm.unwrap().google);
    }

    #[test]
    fn a_virtual_machine_is_known_by_its_firmware_and_its_name() {
        let made_by = |vendor: &str, name: &str| Signs {
            bios_vendor: Some(vendor.to_string()),
            ..product(name)
        };
        let google = made_by("Google", "Google Compute Engine");
        assert_eq!(google.told(&Unasked).kind, Gce);
        assert_eq!(made_by("Amazon EC2", "t3.micro").told(&Unasked).kind, Kvm);
        assert_eq!(
            product("VMware Virtual Platform").told(&Unasked).kind,
            Vmware
        );
        assert_eq!(kind(&product("VirtualBox")), VirtualBox);
        assert_eq!(kind(&product("Virtual Machine")), HyperV);
        assert_eq!(kind(&product("KVM Virtual Machine")), Kvm);
        // What QEMU calls one that KVM isn't behind.
        assert_eq!(kind(&product("QEMU Virtual Machine")), Qemu);
        assert_eq!(kind(&product("HVM domU")), XenHvm);
        assert_eq!(kind(&product("BHYVE")), Bhyve);
        assert_eq!(kind(&product("Parallels ARM Virtual Machine")), Parallels);
        let apples = product("Apple Virtualization Generic Platform");
        assert_eq!(apples.told(&Unasked).kind, Generic);

        // Its first process is told it's in a zone, which isn't what it's
        // known by.
        let zone = Signs {
            container: Some("zone".to_string()),
            kernel_version: Some("BrandZ virtual linux".to_string()),
            ..Signs::default()
        };
        assert_eq!(kind(&zone), IllumosLx);
    }

    #[test]
    fn the_name_counts_for_more_than_what_the_processor_says() {
        // VirtualBox gives its guests KVM's name on their processors.
        assert_eq!(product("VirtualBox").told(&processor(Kvm)).kind, VirtualBox);
    }

    #[test]
    fn one_of_amazons_whole_machines_is_physical() {
        let metal = |size: &str| Signs {
            bios_vendor: Some("Amazon EC2".to_string()),
            ..product(size)
        };
        assert_eq!(metal("c5.metal").told(&processor(Physical)).kind, Physical);
        assert_eq!(
            metal("m7i.metal-24xl").told(&processor(Physical)).kind,
            Physical
        );
        assert_eq!(kind(&metal("r8g.metal-24xl")), Physical);
    }

    #[test]
    fn one_whose_name_says_nothing_is_what_its_processor_says() {
        let named = product("Standard PC (Q35 + ICH9, 2009)");
        assert_eq!(named.told(&processor(Kvm)).kind, Kvm);
        assert_eq!(named.told(&processor(Qemu)).kind, Qemu);
        assert_eq!(named.told(&processor(HyperV)).kind, HyperV);
        // One that isn't known by name is still a hypervisor.
        assert_eq!(named.told(&processor(Generic)).kind, Generic);
        // Xen shows itself this way to a domain it makes up the hardware for.
        assert_eq!(named.told(&processor(Xen)).kind, XenHvm);

        // A processor that nothing provides is a physical machine's, whatever
        // devices it has: a device of KVM's can be a real one.
        let real = Made {
            processor: Some(Physical),
            devices: vec![device(0x1af4, 0x1041)],
        };
        assert_eq!(named.told(&real).kind, Physical);
        let qemus = Signs {
            maker: Some("QEMU".to_string()),
            ..Signs::default()
        };
        assert_eq!(qemus.told(&processor(Kvm)).kind, Kvm);
        // Hyper-V's name from a machine QEMU made isn't believed.
        assert_eq!(qemus.told(&processor(HyperV)).kind, Qemu);
    }

    #[test]
    fn where_the_processor_cannot_say_the_devices_are_gone_by() {
        let named = product("vServer");
        let with = |found: &[Device]| named.told(&devices(found)).kind;
        let bridge = device(0x8086, 0x29c0);
        assert_eq!(with(&[bridge, device(0x1af4, 0x1041)]), Kvm);
        assert_eq!(with(&[bridge, device(0x1af4, 0x1000)]), Kvm);
        assert_eq!(with(&[device(0x80ee, 0xcafe)]), VirtualBox);
        assert_eq!(with(&[device(0x5853, 0x0001)]), XenHvm);
        assert_eq!(with(&[device(0x1414, 0x5353)]), HyperV);
        assert_eq!(with(&[device(0x15ad, 0x0405)]), Vmware);
        assert_eq!(with(&[device(0x1ab8, 0x4005)]), Parallels);
        // The first on the bus that tells.
        let mixed = [bridge, device(0x15ad, 0x0405), device(0x80ee, 0xcafe)];
        assert_eq!(with(&mixed), Vmware);
        // Red Hat makes devices that aren't virtio, and Microsoft ones that
        // aren't Hyper-V's.
        assert_eq!(with(&[device(0x1af4, 0x1110)]), Physical);
        assert_eq!(with(&[device(0x1414, 0x0001)]), Physical);

        // With no device that tells, a machine QEMU made is QEMU's.
        let qemus = Signs {
            maker: Some("QEMU".to_string()),
            ..Signs::default()
        };
        assert_eq!(qemus.told(&devices(&[bridge])).kind, Qemu);
        assert_eq!(qemus.told(&devices(&[device(0x1af4, 0x1041)])).kind, Kvm);
    }

    #[test]
    fn a_machine_described_by_its_firmware_says_what_it_is_a_guest_of() {
        let described = |guest_of: &str| Signs {
            described_guest_of: Some(guest_of.to_string()),
            ..Signs::default()
        };
        assert_eq!(kind(&described("linux,kvm")), Kvm);
        assert_eq!(kind(&described("xen,xen-4.17")), XenGuest);
        assert_eq!(kind(&described("vmware")), Vmware);
        // A hypervisor that isn't known here is one all the same.
        assert_eq!(kind(&described("something,new")), Generic);
    }

    #[test]
    fn a_numbered_container_is_on_a_machine_that_is_told_too() {
        let numbered = |status: &str| Signs {
            openvz: true,
            status: status.to_string(),
            ..product("Standard PC (Q35 + ICH9, 2009)")
        };
        let container = numbered("envID:\t101\n").told(&processor(Kvm));
        assert_eq!(container.kind, OpenVzContainer);
        assert!(container.inside.unwrap().kvm.is_some());
        // The host they're on is a machine of its own, and may be a guest.
        let host = numbered("envID:\t0\n").told(&processor(Kvm));
        assert_eq!(host.kind, OpenVzHost);
        assert!(host.inside.unwrap().kvm.is_some());
        // A number that isn't one is still a container's.
        let named = numbered("envID:\t0a1b2c3d-4e5f\n").told(&processor(Physical));
        assert_eq!(named.kind, OpenVzContainer);
    }

    #[test]
    fn containers_that_are_numbered_tell_the_host_by_its_number() {
        let numbered = |openvz: bool, status: &str| Signs {
            openvz,
            status: status.to_string(),
            ..Signs::default()
        };
        assert_eq!(kind(&numbered(true, "Name:\tcat\nenvID:\t0\n")), OpenVzHost);
        assert_eq!(
            kind(&numbered(true, "Name:\tcat\nenvID:\t101\n")),
            OpenVzContainer
        );
        // Without its kernel, the number means nothing.
        assert_eq!(kind(&numbered(false, "envID:\t101\n")), Physical);
        assert_eq!(kind(&numbered(true, "Name:\tcat\n")), Physical);
        assert_eq!(kind(&numbered(false, "VxID:\t0\n")), VserverHost);
        assert_eq!(kind(&numbered(false, "s_context: 49152\n")), Vserver);
    }

    #[test]
    fn xen_tells_its_first_domain_by_what_it_may_do() {
        let allowed = |rights: &str| Signs {
            in_xen: true,
            xen_rights: Some(rights.to_string()),
            ..Signs::default()
        };
        assert_eq!(kind(&allowed("control_d\n")), XenHost);
        // A guest has the file too, with nothing in it.
        assert_eq!(kind(&allowed("")), XenGuest);
        // And one that can't read it is still in a domain.
        let unread = Signs {
            in_xen: true,
            ..Signs::default()
        };
        assert_eq!(kind(&unread), XenGuest);
        let disk = Signs {
            xen_disk: true,
            ..product("HVM domU")
        };
        assert_eq!(kind(&disk), XenGuest);
        assert_eq!(kind(&product("HVM domU")), XenHvm);
    }

    #[test]
    fn this_host_is_of_some_kind() {
        // Whatever it comes to, reading every sign of it goes through.
        let kind = Signs::read().told(&ThisHost).kind;
        assert!(!kind.as_str().is_empty());
    }
}
