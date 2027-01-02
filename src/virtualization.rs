//! What kind of machine the host is: a physical one, or a virtual machine or
//! a container, and whose.

use std::fmt;

use serde::{Serialize, Serializer};

use crate::Hypervisors;

/// What a system tells of the machine it's on: its kind, and what it runs
/// inside, on the systems that have a way to tell.
pub(crate) struct Machine {
    pub(crate) kind: Virtualization,
    pub(crate) inside: Option<Hypervisors>,
}

/// What kind of machine a host is. Each is written as facter names it, which
/// [`Virtualization::as_str`] gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Virtualization {
    /// A machine that's nothing but itself.
    Physical,
    /// A virtual machine or container whose kind nothing says. It's
    /// FreeBSD's word for such a machine, which facter passes on.
    Generic,
    Ahv,
    Bhyve,
    Bochs,
    Crio,
    Docker,
    /// One of Google's machines.
    Gce,
    HyperV,
    /// A zone of illumos that passes for Linux.
    IllumosLx,
    /// A FreeBSD jail.
    Jail,
    Kvm,
    Lxc,
    /// What `virt-what` tells an LXC container it's in.
    LxcVirtWhat,
    Nvmm,
    OpenStack,
    /// A container of OpenVZ's.
    OpenVzContainer,
    /// The host OpenVZ's containers are on, which is a machine of its own.
    OpenVzHost,
    Ovirt,
    Parallels,
    Podman,
    /// A machine of QEMU's that KVM isn't known to be behind.
    Qemu,
    Rhev,
    SystemdNspawn,
    VirtualBox,
    /// OpenBSD's hypervisor.
    Vmm,
    Vmware,
    /// A container of Linux-VServer's.
    Vserver,
    /// The host Linux-VServer's containers are on, which is a machine of its
    /// own.
    VserverHost,
    /// Windows's own Linux, which facter has no name for. This is systemd's.
    Wsl,
    /// A Xen domain, where nothing more is known of it.
    Xen,
    /// A Xen domain whose kernel knows it's Xen's.
    XenGuest,
    /// Xen's first domain, which controls the others and is a machine of its
    /// own.
    XenHost,
    /// A Xen domain on hardware Xen makes up for it.
    XenHvm,
}

impl Virtualization {
    /// Its name, as facter has it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Physical => "physical",
            Self::Generic => "generic",
            Self::Ahv => "ahv",
            Self::Bhyve => "bhyve",
            Self::Bochs => "bochs",
            Self::Crio => "crio",
            Self::Docker => "docker",
            Self::Gce => "gce",
            Self::HyperV => "hyperv",
            Self::IllumosLx => "illumos-lx",
            Self::Jail => "jail",
            Self::Kvm => "kvm",
            Self::Lxc => "lxc",
            Self::LxcVirtWhat => "lxc-virtwhat",
            Self::Nvmm => "nvmm",
            Self::OpenStack => "openstack",
            Self::OpenVzContainer => "openvzve",
            Self::OpenVzHost => "openvzhn",
            Self::Ovirt => "ovirt",
            Self::Parallels => "parallels",
            Self::Podman => "podman",
            Self::Qemu => "qemu",
            Self::Rhev => "rhev",
            Self::SystemdNspawn => "systemd_nspawn",
            Self::VirtualBox => "virtualbox",
            Self::Vmm => "vmm",
            Self::Vmware => "vmware",
            Self::Vserver => "vserver",
            Self::VserverHost => "vserver_host",
            Self::Wsl => "wsl",
            Self::Xen => "xen",
            Self::XenGuest => "xenu",
            Self::XenHost => "xen0",
            Self::XenHvm => "xenhvm",
        }
    }

    /// Whether it's a machine that runs inside another. A host that keeps
    /// others on it is a machine of its own, and isn't.
    pub fn is_virtual(self) -> bool {
        !matches!(
            self,
            Self::Physical | Self::XenHost | Self::OpenVzHost | Self::VserverHost
        )
    }
}

impl fmt::Display for Virtualization {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl Serialize for Virtualization {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::Virtualization::*;

    #[test]
    fn a_machine_is_virtual_unless_it_runs_on_itself() {
        for kind in [Kvm, Docker, XenGuest, OpenVzContainer, Vserver, Generic] {
            assert!(kind.is_virtual(), "{kind}");
        }
        for kind in [Physical, XenHost, OpenVzHost, VserverHost] {
            assert!(!kind.is_virtual(), "{kind}");
        }
    }

    #[test]
    fn a_kind_is_written_as_facter_names_it() {
        assert_eq!(serde_json::to_value(Kvm).unwrap(), "kvm");
        assert_eq!(
            serde_json::to_value(SystemdNspawn).unwrap(),
            "systemd_nspawn"
        );
        assert_eq!(XenHost.to_string(), "xen0");
        assert_eq!(IllumosLx.as_str(), "illumos-lx");
    }
}
