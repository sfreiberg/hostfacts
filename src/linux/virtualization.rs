//! What kind of machine Linux runs on, from what the kernel shows of it in
//! `/proc`, `/sys`, `/run` and `/dev`.
//!
//! The kinds are told as facter tells them and in its order, except that no
//! program is run to ask. Where facter reads what `lspci` prints, the devices
//! are read from where `lspci` reads them, and `virt-what` isn't asked at all.
//! A virtual machine that nothing names is still told for one by its
//! processor, which facter leaves to `virt-what`.

use std::fs;
use std::path::Path;

use crate::linux::hypervisors::hypervisors;
use crate::unix::GENERIC;
use crate::virtualization::{PHYSICAL, Virtualization};
use crate::{Dmi, said};

/// What a virtual machine's name has in it, and the kind each is. The first
/// that's found counts, so a `KVM Virtual Machine` is KVM's and a `QEMU
/// Virtual Machine` is QEMU's, and neither is Hyper-V's.
const PRODUCTS: [(&str, &str); 12] = [
    ("VMware", "vmware"),
    ("VirtualBox", "virtualbox"),
    ("Parallels", "parallels"),
    ("KVM", "kvm"),
    ("QEMU", "qemu"),
    ("Virtual Machine", "hyperv"),
    ("RHEV Hypervisor", "rhev"),
    ("oVirt Node", "ovirt"),
    ("HVM domU", "xenhvm"),
    ("Bochs", "bochs"),
    ("OpenBSD", "vmm"),
    ("BHYVE", "bhyve"),
];

/// What the first process is told it runs in, and the kind each is.
const CONTAINERS: [(&str, &str); 6] = [
    ("docker", "docker"),
    ("lxc", "lxc"),
    ("lxc-virtwhat", "lxc-virtwhat"),
    ("podman", "podman"),
    ("crio", "crio"),
    ("systemd-nspawn", "systemd_nspawn"),
];

/// One of the devices on the PCI bus, by the numbers of its maker and itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Device {
    pub(super) vendor: u16,
    pub(super) device: u16,
}

impl Device {
    /// The kind of virtual machine that has this device, if only one does.
    fn kind(self) -> Option<&'static str> {
        match (self.vendor, self.device) {
            (0x80ee, _) => Some("virtualbox"),
            (0x5853, _) => Some("xenhvm"),
            // Microsoft's display adapter for Hyper-V.
            (0x1414, 0x5353) => Some("hyperv"),
            (0x15ad, _) => Some("vmware"),
            (0x1ab8, _) => Some("parallels"),
            // Red Hat's virtio devices, which a KVM guest is given.
            (0x1af4, 0x1000..=0x107f) => Some("kvm"),
            _ => None,
        }
    }
}

/// What the host shows of where it runs, all of it quick to read.
#[derive(Debug, Default)]
pub(super) struct Signs {
    /// The control groups of the first process.
    pub(super) cgroups: String,
    /// Whether there's the file Docker leaves at the root of a container.
    pub(super) docker_file: bool,
    /// Whether there's the file Podman leaves in one.
    pub(super) podman_file: bool,
    /// What the first process is told it runs in, which only root can read,
    /// or what systemd notes of it for everyone else.
    pub(super) container: Option<String>,
    /// Who made the firmware.
    pub(super) bios_vendor: Option<String>,
    /// Who made the machine.
    pub(super) maker: Option<String>,
    /// What the machine's maker calls it.
    pub(super) product: Option<String>,
    /// What `uname -v` prints.
    pub(super) kernel_version: Option<String>,
    /// Whether OpenVZ's kernel is running, and not CloudLinux's, which has
    /// the same folder.
    pub(super) openvz: bool,
    /// What the kernel says of this process.
    pub(super) status: String,
    /// What Xen lets this domain do, which it only says to its domains.
    pub(super) xen_rights: Option<String>,
    /// Whether a disk is one Xen gives a guest.
    pub(super) xen_disk: bool,
    /// What systemd knows this system by, which a container of its own has
    /// one of too.
    pub(super) machine_id: Option<String>,
}

/// What takes longer to read, and is only read when nothing else tells.
pub(super) trait Slower {
    /// The PCI devices, in the order of their places on the bus.
    fn devices(&self) -> Vec<Device>;
    /// Whether the processor says it's one a hypervisor provides.
    fn processor_is_provided(&self) -> bool;
}

/// This host's own.
struct Kernel;

impl Slower for Kernel {
    fn devices(&self) -> Vec<Device> {
        devices(Path::new("/sys/bus/pci/devices"))
    }

    fn processor_is_provided(&self) -> bool {
        fs::read_to_string("/proc/cpuinfo").is_ok_and(|processors| flagged(&processors))
    }
}

/// The kind of machine this is, and what it runs inside. What the maker
/// called it is read here and not taken from `dmi`, which on a board with no
/// such record has another name for it.
pub(crate) fn virtualization(_dmi: &Dmi) -> Virtualization {
    let signs = Signs::read();
    let container = signs.container();
    // A container is on a machine of some kind, which is told too.
    let machine = signs.machine(&Kernel);
    Virtualization {
        kind: container.unwrap_or(machine).to_string(),
        hypervisors: hypervisors(&signs, container, machine, &Kernel),
    }
}

impl Signs {
    fn read() -> Self {
        let read = |path: &str| fs::read_to_string(path).ok();
        let exists = |path: &str| Path::new(path).exists();
        let told = fs::read("/proc/1/environ")
            .ok()
            .and_then(|environment| variable(&environment, "container"));
        Self {
            cgroups: read("/proc/1/cgroup").unwrap_or_default(),
            docker_file: exists("/.dockerenv"),
            podman_file: exists("/run/.containerenv"),
            container: told.or_else(|| said(read("/run/systemd/container"))),
            bios_vendor: said(read("/sys/class/dmi/id/bios_vendor")),
            maker: said(read("/sys/class/dmi/id/sys_vendor")),
            product: said(read("/sys/class/dmi/id/product_name")),
            kernel_version: crate::unix::named(|name| &name.version),
            openvz: fs::read_dir("/proc/vz").is_ok_and(|mut kept| kept.next().is_some())
                && !Path::new("/proc/lve/list").is_file(),
            status: read("/proc/self/status").unwrap_or_default(),
            xen_rights: read("/proc/xen/capabilities"),
            // One that's only a link was made by hand, for a guest of another kind.
            xen_disk: fs::symlink_metadata("/dev/xvda1").is_ok_and(|disk| !disk.is_symlink()),
            machine_id: said(read("/etc/machine-id")),
        }
    }

    /// The kind of machine it is, whatever container it may be in on it: the
    /// first there's a sign of, looked for in facter's order, and then what
    /// facter leaves to `virt-what`.
    pub(super) fn machine(&self, slower: &impl Slower) -> &'static str {
        self.by_firmware()
            .or_else(|| self.openvz())
            .or_else(|| self.vserver())
            .or_else(|| self.xen())
            .or_else(|| self.by_product())
            .or_else(|| slower.devices().into_iter().find_map(Device::kind))
            .or_else(|| self.by_maker())
            .or_else(|| slower.processor_is_provided().then_some(GENERIC))
            .unwrap_or(PHYSICAL)
    }

    /// A container is known by the control groups of its first process, by
    /// the file Docker or Podman leaves, or by what the first process is told.
    pub(super) fn container(&self) -> Option<&'static str> {
        if self.docker_file || self.docker_id().is_some() {
            return Some("docker");
        }
        if self.lxc_name().is_some() {
            return Some("lxc");
        }
        let told = self.container.as_deref().unwrap_or_default();
        let known = CONTAINERS.iter().find(|(name, _)| *name == told);
        let kind = known.map(|(_, kind)| *kind);
        kind.or_else(|| self.podman_file.then_some("podman"))
    }

    /// Google's machines say so in their firmware, and a zone of illumos that
    /// passes for Linux says so where the kernel's version would be.
    fn by_firmware(&self) -> Option<&'static str> {
        let google = |vendor: &String| vendor.contains("Google");
        if self.bios_vendor.as_ref().is_some_and(google) {
            return Some("gce");
        }
        (self.kernel_version.as_deref() == Some("BrandZ virtual linux")).then_some("illumos-lx")
    }

    /// What Docker knows the container by, which is where its control
    /// groups are kept.
    pub(super) fn docker_id(&self) -> Option<&str> {
        let mut groups = self.cgroups.lines().filter_map(group);
        groups.find_map(|group| Some(group.split_once("docker/")?.1).filter(|id| !id.is_empty()))
    }

    /// What LXC calls the container, which its control groups are kept under.
    pub(super) fn lxc_name(&self) -> Option<&str> {
        let mut groups = self.cgroups.lines().filter_map(group);
        groups.find_map(|group| {
            let name = group.strip_prefix("/lxc/")?.split('/').next()?;
            (!name.is_empty()).then_some(name)
        })
    }

    /// OpenVZ numbers its containers, and the host they're on is number 0.
    fn openvz(&self) -> Option<&'static str> {
        match self.openvz_number()? {
            0 => Some("openvzhn"),
            _ => Some("openvzve"),
        }
    }

    /// The number OpenVZ gives this container, or this host.
    pub(super) fn openvz_number(&self) -> Option<u64> {
        if !self.openvz {
            return None;
        }
        self.status_of(&["envID:"])?.parse().ok()
    }

    /// Whether Xen lets this domain control the others.
    pub(super) fn controls_xen(&self) -> bool {
        let rights = self.xen_rights.as_deref().unwrap_or_default();
        rights.contains("control_d")
    }

    /// Linux-VServer does the same, under either of two names.
    fn vserver(&self) -> Option<&'static str> {
        match self.status_of(&["s_context:", "VxID:"])? {
            "0" => Some("vserver_host"),
            _ => Some("vserver"),
        }
    }

    /// Xen's first domain is the one let to control the others. facter takes
    /// any with the device they're run through for it, which a guest can
    /// have too.
    fn xen(&self) -> Option<&'static str> {
        if self.controls_xen() {
            Some("xen0")
        } else {
            (self.xen_rights.is_some() || self.xen_disk).then_some("xenu")
        }
    }

    /// A virtual machine's maker is its hypervisor, which names it after
    /// itself. Amazon's newer machines run on KVM and are named for their
    /// size, but for the ones that are a whole machine to themselves.
    fn by_product(&self) -> Option<&'static str> {
        let product = self.product.as_deref().unwrap_or_default();
        let amazon = |vendor: &String| vendor.contains("Amazon EC2");
        if self.bios_vendor.as_ref().is_some_and(amazon) {
            return (!product.ends_with(".metal")).then_some("kvm");
        }
        let known = PRODUCTS.iter().find(|(part, _)| product.contains(part));
        known.map(|(_, kind)| *kind)
    }

    /// QEMU makes machines it names after real ones, and with no device of
    /// KVM's there's nothing to say it's more than QEMU.
    fn by_maker(&self) -> Option<&'static str> {
        let qemu = |maker: &String| maker.contains("QEMU");
        self.maker.as_ref().is_some_and(qemu).then_some("qemu")
    }

    /// What the kernel says of this process under one of these names.
    fn status_of(&self, names: &[&str]) -> Option<&str> {
        self.status.lines().find_map(|line| {
            let (name, value) = line.split_once(char::is_whitespace)?;
            names.contains(&name).then(|| value.trim())
        })
    }
}

/// Whether the first processor the kernel lists has the flag a hypervisor
/// sets on the ones it provides. Only some kinds of processor have flags.
fn flagged(processors: &str) -> bool {
    let mut flags = processors.lines().filter_map(|line| {
        let (name, flags) = line.split_once(':')?;
        (name.trim() == "flags").then_some(flags)
    });
    flags
        .next()
        .is_some_and(|flags| flags.split_whitespace().any(|flag| flag == "hypervisor"))
}

/// The path of a control group, which comes after its number and what it
/// controls, as in `12:devices:/docker/0a1b2c`.
fn group(line: &str) -> Option<&str> {
    line.splitn(3, ':').nth(2)
}

/// What a process's environment has under a name. Each variable ends in a NUL.
fn variable(environment: &[u8], name: &str) -> Option<String> {
    let variables = environment.split(|byte| *byte == 0);
    let mut values = variables.filter_map(|variable| {
        let (named, value) = std::str::from_utf8(variable).ok()?.split_once('=')?;
        (named == name).then(|| value.to_string())
    });
    values.next()
}

/// The devices on the PCI bus, in the order of their places on it, which is
/// the order `lspci` lists them in. A host without the bus has none.
fn devices(bus: &Path) -> Vec<Device> {
    let Ok(places) = fs::read_dir(bus) else {
        return Vec::new();
    };
    let mut places: Vec<_> = places.flatten().map(|place| place.path()).collect();
    places.sort();
    let number = |place: &Path, of: &str| {
        let written = fs::read_to_string(place.join(of)).ok()?;
        u16::from_str_radix(written.trim().trim_start_matches("0x"), 16).ok()
    };
    let described = places.iter().filter_map(|place| {
        Some(Device {
            vendor: number(place, "vendor")?,
            device: number(place, "device")?,
        })
    });
    described.collect()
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

    impl Signs {
        /// The kind the host is given: its container's, if it's in one, and
        /// otherwise its machine's.
        fn kind(&self, slower: &impl Slower) -> &'static str {
            let container = self.container();
            container.unwrap_or_else(|| self.machine(slower))
        }
    }

    /// The kind of a host with these signs and nothing slower to tell by.
    fn kind(signs: &Signs) -> &'static str {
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
        assert_eq!(kind(&Signs::default()), PHYSICAL);
        assert_eq!(kind(&product("PowerEdge R650")), PHYSICAL);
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
        assert_eq!(ordinary.kind(&devices), PHYSICAL);
    }

    #[test]
    fn a_container_is_known_by_its_first_process() {
        let grouped = |cgroups: &str| Signs {
            cgroups: cgroups.to_string(),
            ..Signs::default()
        };
        assert_eq!(kind(&grouped("12:devices:/docker/0a1b2c\n")), "docker");
        assert_eq!(kind(&grouped("0::/system.slice/docker/0a1b2c\n")), "docker");
        assert_eq!(kind(&grouped("12:devices:/lxc/web-1\n")), "lxc");
        // A group that's only named for one holds none.
        assert_eq!(kind(&grouped("12:devices:/docker/\n")), PHYSICAL);
        assert_eq!(kind(&grouped("12:devices:/lxc/\n")), PHYSICAL);

        let docker_file = Signs {
            docker_file: true,
            ..Signs::default()
        };
        assert_eq!(kind(&docker_file), "docker");

        let told = |container: &str| Signs {
            container: Some(container.to_string()),
            ..Signs::default()
        };
        assert_eq!(kind(&told("lxc")), "lxc");
        assert_eq!(kind(&told("docker")), "docker");
        assert_eq!(kind(&told("podman")), "podman");
        assert_eq!(kind(&told("crio")), "crio");
        assert_eq!(kind(&told("systemd-nspawn")), "systemd_nspawn");
        assert_eq!(kind(&told("something-new")), PHYSICAL);

        let podman_file = Signs {
            podman_file: true,
            ..Signs::default()
        };
        assert_eq!(kind(&podman_file), "podman");
    }

    #[test]
    fn a_container_is_told_before_the_machine_it_is_on() {
        let contained = Signs {
            docker_file: true,
            bios_vendor: Some("Google".to_string()),
            ..product("Google Compute Engine")
        };
        assert_eq!(kind(&contained), "docker");
        assert_eq!(contained.machine(&Unread), "gce");
    }

    #[test]
    fn what_a_process_is_told_is_read_by_name() {
        let environment = b"PATH=/usr/bin\0container=podman\0container_uuid=1=2\0";
        assert_eq!(
            variable(environment, "container"),
            Some("podman".to_string())
        );
        assert_eq!(
            variable(environment, "container_uuid"),
            Some("1=2".to_string())
        );
        assert_eq!(variable(environment, "HOME"), None);
        assert_eq!(variable(b"", "container"), None);
    }

    #[test]
    fn a_virtual_machine_is_known_by_its_firmware_and_its_name() {
        let made_by = |vendor: &str, name: &str| Signs {
            bios_vendor: Some(vendor.to_string()),
            ..product(name)
        };
        let google = made_by("Google", "Google Compute Engine");
        assert_eq!(google.kind(&Unread), "gce");
        assert_eq!(made_by("Amazon EC2", "t3.micro").kind(&Unread), "kvm");
        // One of Amazon's that's a whole machine to itself.
        assert_eq!(kind(&made_by("Amazon EC2", "c5.metal")), PHYSICAL);
        assert_eq!(product("VMware Virtual Platform").kind(&Unread), "vmware");
        assert_eq!(kind(&product("VirtualBox")), "virtualbox");
        assert_eq!(kind(&product("Virtual Machine")), "hyperv");
        assert_eq!(kind(&product("KVM Virtual Machine")), "kvm");
        // What QEMU calls one that KVM isn't behind.
        assert_eq!(kind(&product("QEMU Virtual Machine")), "qemu");
        assert_eq!(kind(&product("HVM domU")), "xenhvm");
        assert_eq!(kind(&product("BHYVE")), "bhyve");
        assert_eq!(kind(&product("Parallels ARM Virtual Machine")), "parallels");

        let zone = Signs {
            kernel_version: Some("BrandZ virtual linux".to_string()),
            ..Signs::default()
        };
        assert_eq!(kind(&zone), "illumos-lx");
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
        assert_eq!(with(&[bridge, device(0x1af4, 0x1041)]), "kvm");
        assert_eq!(with(&[bridge, device(0x1af4, 0x1000)]), "kvm");
        assert_eq!(with(&[device(0x80ee, 0xcafe)]), "virtualbox");
        assert_eq!(with(&[device(0x5853, 0x0001)]), "xenhvm");
        assert_eq!(with(&[device(0x1414, 0x5353)]), "hyperv");
        assert_eq!(with(&[device(0x15ad, 0x0405)]), "vmware");
        assert_eq!(with(&[device(0x1ab8, 0x4005)]), "parallels");
        // The first on the bus that tells.
        let mixed = [bridge, device(0x15ad, 0x0405), device(0x80ee, 0xcafe)];
        assert_eq!(with(&mixed), "vmware");
        // Red Hat makes devices that aren't virtio, and Microsoft ones that
        // aren't Hyper-V's, so these are only known to be virtual.
        assert_eq!(with(&[device(0x1af4, 0x1110)]), GENERIC);
        assert_eq!(with(&[device(0x1414, 0x0001)]), GENERIC);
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
        assert_eq!(qemus.kind(&provided), "qemu");
        // One with no maker's record at all, as the smallest have.
        assert_eq!(Signs::default().kind(&provided), GENERIC);
        // A device of KVM's still says more than the maker does.
        let virtio = Made {
            devices: vec![device(0x1af4, 0x1041)],
            provided: true,
        };
        assert_eq!(qemus.kind(&virtio), "kvm");
    }

    #[test]
    fn a_processor_says_if_a_hypervisor_provides_it() {
        let guest = "processor\t: 0\nflags\t\t: fpu vme hypervisor lahf_lm\n";
        assert!(flagged(guest));
        let host = "processor\t: 0\nflags\t\t: fpu vme lahf_lm\nbugs\t\t: hypervisor\n";
        assert!(!flagged(host));
        // A kind of processor that has no flags.
        assert!(!flagged("processor\t: 0\nFeatures\t: fp asimd\n"));
        assert!(!flagged(""));
    }

    #[test]
    fn containers_that_are_numbered_tell_the_host_by_its_number() {
        let numbered = |openvz: bool, status: &str| Signs {
            openvz,
            status: status.to_string(),
            ..Signs::default()
        };
        assert_eq!(kind(&numbered(true, "Name:\tcat\nenvID:\t0\n")), "openvzhn");
        assert_eq!(
            kind(&numbered(true, "Name:\tcat\nenvID:\t101\n")),
            "openvzve"
        );
        // Without its kernel, the number means nothing.
        assert_eq!(kind(&numbered(false, "envID:\t101\n")), PHYSICAL);
        assert_eq!(kind(&numbered(true, "Name:\tcat\n")), PHYSICAL);
        assert_eq!(kind(&numbered(false, "VxID:\t0\n")), "vserver_host");
        assert_eq!(kind(&numbered(false, "s_context: 49152\n")), "vserver");
    }

    #[test]
    fn xen_tells_its_first_domain_by_what_it_may_do() {
        let allowed = |rights: &str| Signs {
            xen_rights: Some(rights.to_string()),
            ..Signs::default()
        };
        assert_eq!(kind(&allowed("control_d\n")), "xen0");
        // A guest has the file too, with nothing in it.
        assert_eq!(kind(&allowed("")), "xenu");
        let disk = Signs {
            xen_disk: true,
            ..product("HVM domU")
        };
        assert_eq!(kind(&disk), "xenu");
        assert_eq!(kind(&product("HVM domU")), "xenhvm");
    }

    #[test]
    fn this_hosts_signs_can_be_read() {
        let signs = Signs::read();
        // Every process has a name, whatever else is said of it.
        assert!(signs.status.starts_with("Name:"), "{}", signs.status);
        assert!(signs.kernel_version.is_some());
        // Whatever kind it comes to, it's one with a name.
        assert!(!signs.kind(&Kernel).is_empty());
    }

    #[test]
    fn devices_are_read_in_the_order_of_their_places() {
        let bus = std::env::temp_dir().join(format!("hostfacts-pci-{}", std::process::id()));
        let place = |name: &str, vendor: &str, device: &str| {
            let place = bus.join(name);
            fs::create_dir_all(&place).unwrap();
            fs::write(place.join("vendor"), vendor).unwrap();
            fs::write(place.join("device"), device).unwrap();
        };
        place("0000:00:03.0", "0x1af4\n", "0x1000\n");
        place("0000:00:00.0", "0x8086\n", "0x1237\n");
        // One that can't be read is left out.
        fs::create_dir_all(bus.join("0000:00:01.0")).unwrap();

        let read = devices(&bus);
        fs::remove_dir_all(&bus).unwrap();
        assert_eq!(read, [device(0x8086, 0x1237), device(0x1af4, 0x1000)]);
        assert_eq!(devices(&bus), []);
    }
}
