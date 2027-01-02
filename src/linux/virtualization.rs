//! What kind of machine Linux runs on, from what the kernel shows of it in
//! `/proc`, `/sys`, `/run` and `/dev`.
//!
//! The kinds are told as facter tells them and in its order, except that no
//! program is run to ask. Where facter reads what `lspci` prints, the devices
//! are read from where `lspci` reads them, and `virt-what` isn't asked at all.
//! A virtual machine that nothing names is still told for one by its
//! processor, which facter leaves to `virt-what`.

use crate::Dmi;
use crate::Virtualization::{self, *};
use crate::linux::signs::{Device, Kernel, Signs, Slower, group, within};

/// What a virtual machine's name has in it, and the kind each is. The first
/// that's found counts, so a `KVM Virtual Machine` is KVM's and a `QEMU
/// Virtual Machine` is QEMU's, and neither is Hyper-V's.
const PRODUCTS: [(&str, Virtualization); 12] = [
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
];

/// What the first process is told it runs in, and the kind each is.
const CONTAINERS: [(&str, Virtualization); 6] = [
    ("docker", Docker),
    ("lxc", Lxc),
    ("lxc-virtwhat", LxcVirtWhat),
    ("podman", Podman),
    ("crio", Crio),
    ("systemd-nspawn", SystemdNspawn),
];
/// The kind of virtual machine that has a device, if only one does.
fn by_device(device: Device) -> Option<Virtualization> {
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

/// The kind of machine this is. What the maker called it is read here and
/// not taken from `dmi`, which on a board with no such record has another
/// name for it.
pub(crate) fn virtualization(_dmi: &Dmi) -> Virtualization {
    Signs::read().kind(&Kernel)
}

impl Signs {
    /// The first kind there's a sign of, looked for in facter's order, and
    /// then what facter leaves to `virt-what`.
    fn kind(&self, slower: &impl Slower) -> Virtualization {
        self.container()
            .or_else(|| self.by_firmware())
            .or_else(|| self.openvz())
            .or_else(|| self.vserver())
            .or_else(|| self.xen())
            .or_else(|| self.by_product())
            .or_else(|| slower.devices().into_iter().find_map(by_device))
            .or_else(|| self.by_maker())
            .or_else(|| slower.processor_is_provided().then_some(Generic))
            .unwrap_or(Physical)
    }

    /// A container is known by the control groups of its first process, by
    /// the file Docker or Podman leaves, or by what the first process is told.
    fn container(&self) -> Option<Virtualization> {
        let groups = || self.cgroups.lines().filter_map(group);
        if self.docker_file || groups().any(|group| within(group, "docker/")) {
            return Some(Docker);
        }
        if groups().any(|group| {
            group
                .strip_prefix("/lxc/")
                .is_some_and(|name| !name.is_empty())
        }) {
            return Some(Lxc);
        }
        let told = self.container.as_deref().unwrap_or_default();
        let known = CONTAINERS.iter().find(|(name, _)| *name == told);
        let kind = known.map(|(_, kind)| *kind);
        kind.or_else(|| self.podman_file.then_some(Podman))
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
        if !self.openvz {
            return None;
        }
        match self.status_of(&["envID:"])? {
            "0" => Some(OpenVzHost),
            _ => Some(OpenVzContainer),
        }
    }

    /// Linux-VServer does the same, under either of two names.
    fn vserver(&self) -> Option<Virtualization> {
        match self.status_of(&["s_context:", "VxID:"])? {
            "0" => Some(VserverHost),
            _ => Some(Vserver),
        }
    }

    /// Xen's first domain is the one let to control the others. facter takes
    /// any with the device they're run through for it, which a guest can
    /// have too.
    fn xen(&self) -> Option<Virtualization> {
        match self.xen_rights.as_deref() {
            Some(rights) if rights.contains("control_d") => Some(XenHost),
            Some(_) => Some(XenGuest),
            None => self.xen_disk.then_some(XenGuest),
        }
    }

    /// A virtual machine's maker is its hypervisor, which names it after
    /// itself. Amazon's newer machines run on KVM and are named for their
    /// size, but for the ones that are a whole machine to themselves.
    fn by_product(&self) -> Option<Virtualization> {
        let product = self.product.as_deref().unwrap_or_default();
        let amazon = |vendor: &String| vendor.contains("Amazon EC2");
        if self.bios_vendor.as_ref().is_some_and(amazon) {
            return (!product.ends_with(".metal")).then_some(Kvm);
        }
        let known = PRODUCTS.iter().find(|(part, _)| product.contains(part));
        known.map(|(_, kind)| *kind)
    }

    /// QEMU makes machines it names after real ones, and with no device of
    /// KVM's there's nothing to say it's more than QEMU.
    fn by_maker(&self) -> Option<Virtualization> {
        let qemu = |maker: &String| maker.contains("QEMU");
        self.maker.as_ref().is_some_and(qemu).then_some(Qemu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a made-up host has that takes longer to read.
    #[derive(Default)]
    struct Made {
        devices: Vec<Device>,
        provided: bool,
    }

    impl Slower for Made {
        fn devices(&self) -> Vec<Device> {
            self.devices.clone()
        }

        fn processor_is_provided(&self) -> bool {
            self.provided
        }
    }

    /// A host that should have been told before anything slower was read.
    struct Unread;

    impl Slower for Unread {
        fn devices(&self) -> Vec<Device> {
            panic!("the devices were read")
        }

        fn processor_is_provided(&self) -> bool {
            panic!("the processors were read")
        }
    }

    /// The kind of a host with these signs and nothing slower to tell by.
    fn kind(signs: &Signs) -> Virtualization {
        signs.kind(&Made::default())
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
        let devices = Made {
            devices: vec![device(0x8086, 0x1237), device(0x10de, 0x1c82)],
            provided: false,
        };
        assert_eq!(ordinary.kind(&devices), Physical);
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
        assert_eq!(kind(&told("something-new")), Physical);

        let podman_file = Signs {
            podman_file: true,
            ..Signs::default()
        };
        assert_eq!(kind(&podman_file), Podman);
    }

    #[test]
    fn a_container_is_told_before_the_machine_it_is_on() {
        let contained = Signs {
            docker_file: true,
            bios_vendor: Some("Google".to_string()),
            ..product("Google Compute Engine")
        };
        assert_eq!(contained.kind(&Unread), Docker);
    }

    #[test]
    fn a_virtual_machine_is_known_by_its_firmware_and_its_name() {
        let made_by = |vendor: &str, name: &str| Signs {
            bios_vendor: Some(vendor.to_string()),
            ..product(name)
        };
        let google = made_by("Google", "Google Compute Engine");
        assert_eq!(google.kind(&Unread), Gce);
        assert_eq!(made_by("Amazon EC2", "t3.micro").kind(&Unread), Kvm);
        // One of Amazon's that's a whole machine to itself.
        assert_eq!(kind(&made_by("Amazon EC2", "c5.metal")), Physical);
        assert_eq!(product("VMware Virtual Platform").kind(&Unread), Vmware);
        assert_eq!(kind(&product("VirtualBox")), VirtualBox);
        assert_eq!(kind(&product("Virtual Machine")), HyperV);
        assert_eq!(kind(&product("KVM Virtual Machine")), Kvm);
        // What QEMU calls one that KVM isn't behind.
        assert_eq!(kind(&product("QEMU Virtual Machine")), Qemu);
        assert_eq!(kind(&product("HVM domU")), XenHvm);
        assert_eq!(kind(&product("BHYVE")), Bhyve);
        assert_eq!(kind(&product("Parallels ARM Virtual Machine")), Parallels);

        let zone = Signs {
            kernel_version: Some("BrandZ virtual linux".to_string()),
            ..Signs::default()
        };
        assert_eq!(kind(&zone), IllumosLx);
    }

    #[test]
    fn one_whose_name_says_nothing_is_known_by_its_devices() {
        let named = product("Standard PC (Q35 + ICH9, 2009)");
        let with = |devices: &[Device]| {
            named.kind(&Made {
                devices: devices.to_vec(),
                provided: true,
            })
        };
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
        // aren't Hyper-V's, so these are only known to be virtual.
        assert_eq!(with(&[device(0x1af4, 0x1110)]), Generic);
        assert_eq!(with(&[device(0x1414, 0x0001)]), Generic);
    }

    #[test]
    fn one_with_nothing_to_name_it_is_still_told_for_virtual() {
        let provided = Made {
            devices: vec![device(0x8086, 0x100e)],
            provided: true,
        };
        // QEMU's, with the devices of a real machine.
        let qemus = Signs {
            maker: Some("QEMU".to_string()),
            ..product("Standard PC (i440FX + PIIX, 1996)")
        };
        assert_eq!(qemus.kind(&provided), Qemu);
        // One with no maker's record at all, as the smallest have.
        assert_eq!(Signs::default().kind(&provided), Generic);
        // A device of KVM's still says more than the maker does.
        let virtio = Made {
            devices: vec![device(0x1af4, 0x1041)],
            provided: true,
        };
        assert_eq!(qemus.kind(&virtio), Kvm);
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
            xen_rights: Some(rights.to_string()),
            ..Signs::default()
        };
        assert_eq!(kind(&allowed("control_d\n")), XenHost);
        // A guest has the file too, with nothing in it.
        assert_eq!(kind(&allowed("")), XenGuest);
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
        let kind = Signs::read().kind(&Kernel);
        assert!(!kind.as_str().is_empty());
    }
}
