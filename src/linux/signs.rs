//! What a Linux host shows of where it runs, read from `/proc`, `/sys`,
//! `/run` and `/dev`. What it comes to is worked out from these elsewhere.

use std::fs;
use std::path::Path;

use crate::said;

/// One of the devices on the PCI bus, by the numbers of its maker and itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Device {
    pub(super) vendor: u16,
    pub(super) device: u16,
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
}

/// What takes longer to read, and is only read when nothing else tells.
pub(super) trait Slower {
    /// The PCI devices, in the order of their places on the bus.
    fn devices(&self) -> Vec<Device>;
    /// Whether the processor says it's one a hypervisor provides.
    fn processor_is_provided(&self) -> bool;
}

/// This host's own.
pub(super) struct Kernel;

impl Slower for Kernel {
    fn devices(&self) -> Vec<Device> {
        devices(Path::new("/sys/bus/pci/devices"))
    }

    fn processor_is_provided(&self) -> bool {
        fs::read_to_string("/proc/cpuinfo").is_ok_and(|processors| flagged(&processors))
    }
}

impl Signs {
    pub(super) fn read() -> Self {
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
        }
    }

    /// What the kernel says of this process under one of these names.
    pub(super) fn status_of(&self, names: &[&str]) -> Option<&str> {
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
pub(super) fn group(line: &str) -> Option<&str> {
    line.splitn(3, ':').nth(2)
}

/// Whether a path goes on past something that's in it.
pub(super) fn within(path: &str, part: &str) -> bool {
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

    fn device(vendor: u16, device: u16) -> Device {
        Device { vendor, device }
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
    fn this_hosts_signs_can_be_read() {
        let signs = Signs::read();
        // Every process has a name, whatever else is said of it.
        assert!(signs.status.starts_with("Name:"), "{}", signs.status);
        assert!(signs.kernel_version.is_some());
        assert_eq!(signs.status_of(&["Name:"]).map(str::is_empty), Some(false));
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
