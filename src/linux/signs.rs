//! What a Linux host shows of where it runs, read from `/proc`, `/sys`,
//! `/run` and `/dev`. What it comes to is worked out from these elsewhere.

use std::fs;
use std::path::Path;

use crate::{Virtualization, said};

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
    /// What `uname -r` prints.
    pub(super) kernel_release: Option<String>,
    /// What `uname -v` prints.
    pub(super) kernel_version: Option<String>,
    /// Whether OpenVZ's kernel is running, and not CloudLinux's, which has
    /// the same folder.
    pub(super) openvz: bool,
    /// What the kernel says of this process.
    pub(super) status: String,
    /// Whether the kernel has what it only has in a Xen domain.
    pub(super) in_xen: bool,
    /// What Xen lets this domain do, where that can be read.
    pub(super) xen_rights: Option<String>,
    /// Whether a disk is one Xen gives a guest.
    pub(super) xen_disk: bool,
    /// What the firmware's description of the hardware says it's a guest
    /// of, on the machines that are described that way.
    pub(super) described_guest_of: Option<String>,
    /// What systemd knows this system by, which a container of its own has
    /// one of too.
    pub(super) machine_id: Option<String>,
}

/// What the hardware itself says, which is asked when nothing quicker tells.
pub(super) trait Hardware {
    /// What the processor says provides it, if it's of a kind that says.
    fn processor(&self) -> Option<Virtualization>;
    /// The PCI devices, in the order of their places on the bus, each read
    /// as it's come to.
    fn devices(&self) -> Box<dyn Iterator<Item = Device> + '_>;
}

/// This host's own.
pub(super) struct ThisHost;

impl Hardware for ThisHost {
    fn processor(&self) -> Option<Virtualization> {
        crate::processor::hypervisor()
    }

    fn devices(&self) -> Box<dyn Iterator<Item = Device> + '_> {
        Box::new(devices(Path::new("/sys/bus/pci/devices")))
    }
}

impl Signs {
    pub(super) fn read() -> Self {
        let read = |path: &str| fs::read_to_string(path).ok();
        let exists = |path: &str| Path::new(path).exists();
        let told = fs::read("/proc/1/environ")
            .ok()
            .and_then(|environment| variable(&environment, "container"));
        let described = fs::read("/sys/firmware/devicetree/base/hypervisor/compatible").ok();
        Self {
            cgroups: read("/proc/1/cgroup").unwrap_or_default(),
            docker_file: exists("/.dockerenv"),
            podman_file: exists("/run/.containerenv"),
            container: said(told).or_else(|| said(read("/run/systemd/container"))),
            bios_vendor: said(read("/sys/class/dmi/id/bios_vendor")),
            maker: said(read("/sys/class/dmi/id/sys_vendor")),
            product: said(read("/sys/class/dmi/id/product_name")),
            kernel_release: crate::unix::kernel_release(),
            kernel_version: crate::unix::named(|name| &name.version),
            openvz: fs::read_dir("/proc/vz").is_ok_and(|mut kept| kept.next().is_some())
                && !Path::new("/proc/lve/list").is_file(),
            status: read("/proc/self/status").unwrap_or_default(),
            in_xen: exists("/proc/xen"),
            xen_rights: read("/proc/xen/capabilities"),
            // One that's only a link was made by hand, for a guest of another kind.
            xen_disk: fs::symlink_metadata("/dev/xvda1").is_ok_and(|disk| !disk.is_symlink()),
            described_guest_of: described.as_deref().and_then(first_text),
            machine_id: said(read("/etc/machine-id")),
        }
    }

    /// What Docker knows the container by, which its control groups are
    /// kept under.
    pub(super) fn docker_id(&self) -> Option<&str> {
        let mut groups = self.cgroups.lines().filter_map(group);
        // Only as far as the next part of the path, which is a group the
        // container made for itself.
        groups.find_map(|group| after(group, "docker/")?.split('/').next())
    }

    /// What LXC calls the container, which its control groups are kept
    /// under.
    pub(super) fn lxc_name(&self) -> Option<&str> {
        let mut groups = self.cgroups.lines().filter_map(group);
        groups.find_map(|group| {
            let name = group.strip_prefix("/lxc/")?.split('/').next()?;
            (!name.is_empty()).then_some(name)
        })
    }

    /// Who made the machine, or nothing if that isn't said.
    pub(super) fn maker(&self) -> &str {
        self.maker.as_deref().unwrap_or_default()
    }

    /// What OpenVZ knows this container by, which is 0 for the host they're
    /// on. Only its own kernel says.
    pub(super) fn openvz_id(&self) -> Option<&str> {
        if !self.openvz {
            return None;
        }
        self.status_of(&["envID:"])
    }

    /// What Linux-VServer knows this container by, under either of the
    /// names it has gone by, which is 0 for the host they're on.
    pub(super) fn vserver_id(&self) -> Option<&str> {
        self.status_of(&["s_context:", "VxID:"])
    }

    /// Whether Xen lets this domain control the others, where it says.
    pub(super) fn controls_xen(&self) -> Option<bool> {
        let rights = self.xen_rights.as_deref()?;
        Some(rights.contains("control_d"))
    }

    /// What the kernel says of this process under one of these names.
    fn status_of(&self, names: &[&str]) -> Option<&str> {
        self.status.lines().find_map(|line| {
            let (name, value) = line.split_once(char::is_whitespace)?;
            names.contains(&name).then(|| value.trim())
        })
    }
}

/// The first of the pieces of text in something, each of which ends in a NUL.
fn first_text(texts: &[u8]) -> Option<String> {
    let first = texts.split(|byte| *byte == 0).next()?;
    said(Some(String::from_utf8_lossy(first).into_owned()))
}

/// The path of a control group, which comes after its number and what it
/// controls, as in `12:devices:/docker/0a1b2c`.
fn group(line: &str) -> Option<&str> {
    line.splitn(3, ':').nth(2)
}

/// What a path goes on to say past something that's in it, if anything.
fn after<'a>(path: &'a str, part: &str) -> Option<&'a str> {
    let (_, rest) = path.split_once(part)?;
    (!rest.is_empty()).then_some(rest)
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
/// the order `lspci` lists them in. Each is read as it's come to, so that
/// one that tells is the last one read. A host without the bus has none.
fn devices(bus: &Path) -> impl Iterator<Item = Device> {
    let places = fs::read_dir(bus).into_iter().flatten().flatten();
    let mut places: Vec<_> = places.map(|place| place.path()).collect();
    places.sort();
    let number = |place: &Path, of: &str| {
        let written = fs::read_to_string(place.join(of)).ok()?;
        u16::from_str_radix(written.trim().trim_start_matches("0x"), 16).ok()
    };
    places.into_iter().filter_map(move |place| {
        Some(Device {
            vendor: number(&place, "vendor")?,
            device: number(&place, "device")?,
        })
    })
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
    fn the_first_of_several_pieces_of_text_is_taken() {
        assert_eq!(first_text(b"linux,kvm\0"), Some("linux,kvm".to_string()));
        assert_eq!(
            first_text(b"xen,xen-4.17\0xen,xen\0"),
            Some("xen,xen-4.17".to_string())
        );
        assert_eq!(first_text(b""), None);
        assert_eq!(first_text(b"\0"), None);
    }

    #[test]
    fn the_processor_and_the_kernel_agree_on_whether_it_is_provided() {
        // The kernel lists the same flag the processor is asked for, on the
        // kinds of processor that have it.
        let listed = fs::read_to_string("/proc/cpuinfo").unwrap();
        let flags = listed.lines().find(|line| line.starts_with("flags"));
        let flagged =
            flags.is_some_and(|flags| flags.split_whitespace().any(|flag| flag == "hypervisor"));
        // One that can't say either way has nothing to compare.
        if let Some(kind) = ThisHost.processor() {
            assert_eq!(kind != Virtualization::Physical, flagged, "{kind}");
        }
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

        let read: Vec<Device> = devices(&bus).collect();
        fs::remove_dir_all(&bus).unwrap();
        assert_eq!(read, [device(0x8086, 0x1237), device(0x1af4, 0x1000)]);
        assert_eq!(devices(&bus).count(), 0);
    }
}
