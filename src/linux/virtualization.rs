//! What kind of machine Linux runs on, from what the kernel shows of it in
//! `/proc`, `/sys` and `/dev`.
//!
//! The kinds are told as facter tells them and in its order, except that no
//! program is run to ask. Where facter reads what `lspci` prints, the devices
//! are read from where `lspci` reads them, and `virt-what` isn't asked at all.

use std::fs;
use std::path::Path;

use crate::virtualization::PHYSICAL;
use crate::{Dmi, said};

/// What a virtual machine's name has in it, and the kind each is. The first
/// that's found counts, so a `KVM Virtual Machine` is KVM's and not Hyper-V's.
const PRODUCTS: [(&str, &str); 11] = [
    ("VMware", "vmware"),
    ("VirtualBox", "virtualbox"),
    ("Parallels", "parallels"),
    ("KVM", "kvm"),
    ("Virtual Machine", "hyperv"),
    ("RHEV Hypervisor", "rhev"),
    ("oVirt Node", "ovirt"),
    ("HVM domU", "xenhvm"),
    ("Bochs", "bochs"),
    ("OpenBSD", "vmm"),
    ("BHYVE", "bhyve"),
];

/// What the first process is told it runs in, and the kind each is.
const CONTAINERS: [(&str, &str); 4] = [
    ("lxc", "lxc"),
    ("podman", "podman"),
    ("crio", "crio"),
    ("systemd-nspawn", "systemd_nspawn"),
];

/// One of the devices on the PCI bus, by the numbers of its maker and itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Device {
    vendor: u16,
    device: u16,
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

/// What the host shows of where it runs.
#[derive(Debug, Default)]
struct Signs {
    /// The control groups of the first process.
    cgroups: String,
    /// Whether there's the file Docker leaves at the root of a container.
    docker_file: bool,
    /// What the first process is told it runs in, which only root can read.
    container: Option<String>,
    /// Who made the firmware.
    bios_vendor: Option<String>,
    /// What the machine's maker calls it.
    product: Option<String>,
    /// What `uname -v` prints.
    kernel_version: Option<String>,
    /// Whether OpenVZ's kernel is running, and not CloudLinux's, which has
    /// the same folder.
    openvz: bool,
    /// What the kernel says of this process.
    status: String,
    /// Whether there's the device that Xen's other domains are run through.
    runs_xen: bool,
    /// Whether the kernel or a disk is a Xen guest's.
    xen_guest: bool,
    /// The PCI devices, in the order of their places on the bus.
    devices: Vec<Device>,
}

/// The kind of machine this is.
pub(crate) fn virtualization(dmi: &Dmi) -> String {
    Signs::read(dmi.product.name.clone()).kind().to_string()
}

impl Signs {
    fn read(product: Option<String>) -> Self {
        let read = |path: &str| fs::read_to_string(path).ok();
        let exists = |path: &str| Path::new(path).exists();
        // One that's only a link was made by hand, for a guest of another kind.
        let xen_disk = fs::symlink_metadata("/dev/xvda1").is_ok_and(|disk| !disk.is_symlink());
        Self {
            cgroups: read("/proc/1/cgroup").unwrap_or_default(),
            docker_file: exists("/.dockerenv"),
            container: fs::read("/proc/1/environ")
                .ok()
                .and_then(|environment| variable(&environment, "container")),
            bios_vendor: said(read("/sys/class/dmi/id/bios_vendor")),
            product,
            kernel_version: said(read("/proc/sys/kernel/version")),
            openvz: fs::read_dir("/proc/vz").is_ok_and(|mut kept| kept.next().is_some())
                && !Path::new("/proc/lve/list").is_file(),
            status: read("/proc/self/status").unwrap_or_default(),
            runs_xen: exists("/dev/xen/evtchn"),
            xen_guest: exists("/proc/xen") || xen_disk,
            devices: devices(Path::new("/sys/bus/pci/devices")),
        }
    }

    /// The first kind there's a sign of, looked for in facter's order.
    fn kind(&self) -> &'static str {
        self.container()
            .or_else(|| self.by_firmware())
            .or_else(|| self.openvz())
            .or_else(|| self.vserver())
            .or_else(|| self.xen())
            .or_else(|| self.by_product())
            .or_else(|| self.devices.iter().find_map(|device| device.kind()))
            .unwrap_or(PHYSICAL)
    }

    /// A container is known by the control groups of its first process, by
    /// the file Docker leaves, or by what the first process is told.
    fn container(&self) -> Option<&'static str> {
        let groups = || self.cgroups.lines().filter_map(group);
        if self.docker_file || groups().any(|group| within(group, "docker/")) {
            return Some("docker");
        }
        if groups().any(|group| {
            group
                .strip_prefix("/lxc/")
                .is_some_and(|name| !name.is_empty())
        }) {
            return Some("lxc");
        }
        let told = self.container.as_deref()?;
        let known = CONTAINERS.iter().find(|(name, _)| *name == told);
        known.map(|(_, kind)| *kind)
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

    /// OpenVZ numbers its containers, and the host they're on is number 0.
    fn openvz(&self) -> Option<&'static str> {
        if !self.openvz {
            return None;
        }
        match self.status_of(&["envID:"])? {
            "0" => Some("openvzhn"),
            _ => Some("openvzve"),
        }
    }

    /// Linux-VServer does the same, under either of two names.
    fn vserver(&self) -> Option<&'static str> {
        match self.status_of(&["s_context:", "VxID:"])? {
            "0" => Some("vserver_host"),
            _ => Some("vserver"),
        }
    }

    fn xen(&self) -> Option<&'static str> {
        if self.runs_xen {
            Some("xen0")
        } else {
            self.xen_guest.then_some("xenu")
        }
    }

    /// A virtual machine's maker is its hypervisor, which names it after
    /// itself. Amazon's newer machines run on KVM and are named for their size.
    fn by_product(&self) -> Option<&'static str> {
        let amazon = |vendor: &String| vendor.contains("Amazon EC2");
        if self.bios_vendor.as_ref().is_some_and(amazon) {
            return Some("kvm");
        }
        let product = self.product.as_deref()?;
        let known = PRODUCTS.iter().find(|(part, _)| product.contains(part));
        known.map(|(_, kind)| *kind)
    }

    /// What the kernel says of this process under one of these names.
    fn status_of(&self, names: &[&str]) -> Option<&str> {
        self.status.lines().find_map(|line| {
            let (name, value) = line.split_once(char::is_whitespace)?;
            names.contains(&name).then(|| value.trim())
        })
    }
}

/// The path of a control group, which comes after its number and what it
/// controls, as in `12:devices:/docker/0a1b2c`.
fn group(line: &str) -> Option<&str> {
    line.splitn(3, ':').nth(2)
}

/// Whether a path goes on past something that's in it.
fn within(path: &str, part: &str) -> bool {
    path.split_once(part)
        .is_some_and(|(_, rest)| !rest.is_empty())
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
        assert_eq!(Signs::default().kind(), PHYSICAL);
        assert_eq!(product("PowerEdge R650").kind(), PHYSICAL);
        // Every host has control groups, and most have devices.
        let ordinary = Signs {
            cgroups: "0::/init.scope\n".to_string(),
            status: "Name:\tcat\nPid:\t4242\n".to_string(),
            devices: vec![device(0x8086, 0x1237), device(0x10de, 0x1c82)],
            ..product("PowerEdge R650")
        };
        assert_eq!(ordinary.kind(), PHYSICAL);
    }

    #[test]
    fn a_container_is_known_by_its_first_process() {
        let grouped = |cgroups: &str| Signs {
            cgroups: cgroups.to_string(),
            ..Signs::default()
        };
        assert_eq!(grouped("12:devices:/docker/0a1b2c\n").kind(), "docker");
        assert_eq!(grouped("0::/system.slice/docker/0a1b2c\n").kind(), "docker");
        assert_eq!(grouped("12:devices:/lxc/web-1\n").kind(), "lxc");
        // A group that's only named for one holds none.
        assert_eq!(grouped("12:devices:/docker/\n").kind(), PHYSICAL);
        assert_eq!(grouped("12:devices:/lxc/\n").kind(), PHYSICAL);

        let docker_file = Signs {
            docker_file: true,
            ..Signs::default()
        };
        assert_eq!(docker_file.kind(), "docker");

        let told = |container: &str| Signs {
            container: Some(container.to_string()),
            ..Signs::default()
        };
        assert_eq!(told("lxc").kind(), "lxc");
        assert_eq!(told("podman").kind(), "podman");
        assert_eq!(told("crio").kind(), "crio");
        assert_eq!(told("systemd-nspawn").kind(), "systemd_nspawn");
        assert_eq!(told("something-new").kind(), PHYSICAL);
    }

    #[test]
    fn a_container_is_told_before_the_machine_it_is_on() {
        let contained = Signs {
            docker_file: true,
            bios_vendor: Some("Google".to_string()),
            ..product("Google Compute Engine")
        };
        assert_eq!(contained.kind(), "docker");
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
        assert_eq!(made_by("Google", "Google Compute Engine").kind(), "gce");
        assert_eq!(made_by("Amazon EC2", "t3.micro").kind(), "kvm");
        assert_eq!(product("VMware Virtual Platform").kind(), "vmware");
        assert_eq!(product("VirtualBox").kind(), "virtualbox");
        assert_eq!(product("Virtual Machine").kind(), "hyperv");
        assert_eq!(product("KVM Virtual Machine").kind(), "kvm");
        assert_eq!(product("HVM domU").kind(), "xenhvm");
        assert_eq!(product("BHYVE").kind(), "bhyve");
        assert_eq!(product("Parallels ARM Virtual Machine").kind(), "parallels");

        let zone = Signs {
            kernel_version: Some("BrandZ virtual linux".to_string()),
            ..Signs::default()
        };
        assert_eq!(zone.kind(), "illumos-lx");
    }

    #[test]
    fn one_whose_name_says_nothing_is_known_by_its_devices() {
        let with = |devices: &[Device]| Signs {
            devices: devices.to_vec(),
            ..product("Standard PC (Q35 + ICH9, 2009)")
        };
        let bridge = device(0x8086, 0x29c0);
        assert_eq!(with(&[bridge, device(0x1af4, 0x1041)]).kind(), "kvm");
        assert_eq!(with(&[bridge, device(0x1af4, 0x1000)]).kind(), "kvm");
        assert_eq!(with(&[device(0x80ee, 0xcafe)]).kind(), "virtualbox");
        assert_eq!(with(&[device(0x5853, 0x0001)]).kind(), "xenhvm");
        assert_eq!(with(&[device(0x1414, 0x5353)]).kind(), "hyperv");
        assert_eq!(with(&[device(0x15ad, 0x0405)]).kind(), "vmware");
        assert_eq!(with(&[device(0x1ab8, 0x4005)]).kind(), "parallels");
        // The first on the bus that tells.
        let mixed = [bridge, device(0x15ad, 0x0405), device(0x80ee, 0xcafe)];
        assert_eq!(with(&mixed).kind(), "vmware");
        // Red Hat makes devices that aren't virtio, and Microsoft ones that
        // aren't Hyper-V's.
        assert_eq!(with(&[device(0x1af4, 0x1110)]).kind(), PHYSICAL);
        assert_eq!(with(&[device(0x1414, 0x0001)]).kind(), PHYSICAL);
    }

    #[test]
    fn containers_that_are_numbered_tell_the_host_by_its_number() {
        let numbered = |openvz: bool, status: &str| Signs {
            openvz,
            status: status.to_string(),
            ..Signs::default()
        };
        assert_eq!(numbered(true, "Name:\tcat\nenvID:\t0\n").kind(), "openvzhn");
        assert_eq!(
            numbered(true, "Name:\tcat\nenvID:\t101\n").kind(),
            "openvzve"
        );
        // Without its kernel, the number means nothing.
        assert_eq!(numbered(false, "envID:\t101\n").kind(), PHYSICAL);
        assert_eq!(numbered(true, "Name:\tcat\n").kind(), PHYSICAL);
        assert_eq!(numbered(false, "VxID:\t0\n").kind(), "vserver_host");
        assert_eq!(numbered(false, "s_context: 49152\n").kind(), "vserver");
    }

    #[test]
    fn xen_tells_its_first_domain_from_the_others() {
        let first = Signs {
            runs_xen: true,
            xen_guest: true,
            ..Signs::default()
        };
        assert_eq!(first.kind(), "xen0");
        let other = Signs {
            xen_guest: true,
            ..product("HVM domU")
        };
        assert_eq!(other.kind(), "xenu");
    }

    #[test]
    fn this_hosts_signs_can_be_read() {
        let signs = Signs::read(None);
        // Every process has a name, whatever else is said of it.
        assert!(signs.status.starts_with("Name:"), "{}", signs.status);
        assert!(signs.kernel_version.is_some());
        // Whatever kind it comes to, it's one with a name.
        assert!(!signs.kind().is_empty());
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
