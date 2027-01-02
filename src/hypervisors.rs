//! What the host runs inside, each with what's known of it. They're named as
//! facter names them, and a host can be in more than one: a container on a
//! virtual machine has both.
//!
//! [`Hypervisors`] is the fact. The rest are what it has for each, and share
//! their names with the kinds of machine in [`crate::Virtualization`].

use serde::Serialize;

/// Each hypervisor or container the host runs inside. The ones it isn't in
/// are left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Hypervisors {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub docker: Option<Docker>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hyperv: Option<HyperV>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kvm: Option<Kvm>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lxc: Option<Lxc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub openvz: Option<OpenVz>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub systemd_nspawn: Option<SystemdNspawn>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub virtualbox: Option<VirtualBox>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vmware: Option<Vmware>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub xen: Option<Xen>,
}

impl Hypervisors {
    /// Whether the host is in none of them.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Docker {
    /// The container's own, where its control groups say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// Nothing more is known of a Hyper-V guest than that it is one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct HyperV {}

/// Whose KVM it is, where that's one of these.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Kvm {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub google: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub openstack: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub amazon: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Lxc {
    /// The container's, where its control groups say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct OpenVz {
    /// The container's number, which is 0 on the host they run on. Left
    /// out if the kernel gives it as something other than a number.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    /// Whether this is that host.
    pub host: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SystemdNspawn {
    /// The container's machine ID.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// Nothing more is read of a VirtualBox guest yet.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct VirtualBox {}

/// Nothing more is read of a VMware guest yet.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Vmware {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Xen {
    pub context: XenContext,
    /// Whether this domain may control the others, where the system says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub privileged: Option<bool>,
}

/// How a Xen domain is run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum XenContext {
    /// Paravirtualised, with a kernel that knows it's Xen's.
    Pv,
    /// On hardware Xen makes up for it.
    Hvm,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_host_in_none_has_none() {
        assert!(Hypervisors::default().is_empty());
        let some = Hypervisors {
            hyperv: Some(HyperV {}),
            ..Hypervisors::default()
        };
        assert!(!some.is_empty());
    }

    #[test]
    fn each_is_written_as_facter_writes_it() {
        let several = Hypervisors {
            docker: Some(Docker {
                id: Some("0a1b2c".to_string()),
            }),
            hyperv: Some(HyperV {}),
            kvm: Some(Kvm {
                amazon: true,
                ..Kvm::default()
            }),
            openvz: Some(OpenVz {
                id: Some(101),
                host: false,
            }),
            xen: Some(Xen {
                context: XenContext::Hvm,
                privileged: Some(false),
            }),
            ..Hypervisors::default()
        };
        assert_eq!(
            serde_json::to_value(several).unwrap(),
            json!({
                "docker": { "id": "0a1b2c" },
                "hyperv": {},
                "kvm": { "amazon": true },
                "openvz": { "id": 101, "host": false },
                "xen": { "context": "hvm", "privileged": false },
            })
        );
        // What isn't known of one is left out, and it's still there.
        let bare = Hypervisors {
            kvm: Some(Kvm::default()),
            lxc: Some(Lxc::default()),
            ..Hypervisors::default()
        };
        assert_eq!(
            serde_json::to_value(bare).unwrap(),
            json!({ "kvm": {}, "lxc": {} })
        );
    }
}
