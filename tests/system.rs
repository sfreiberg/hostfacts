//! Checks the facts against what the system's own tools say of this host.

use std::process::Command;

use hostfacts::{Facts, Fqdn};

fn facts() -> Facts {
    hostfacts::gather_with(Fqdn::Skip).unwrap()
}

/// What a command prints, without the space around it.
fn said(program: &str, arguments: &[&str]) -> String {
    let output = Command::new(program).args(arguments).output().unwrap();
    assert!(output.status.success(), "{program} {arguments:?} failed");
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[test]
fn every_fact_can_be_written_as_json() {
    let facts = serde_json::to_value(facts()).unwrap();
    assert!(facts["kernel"].is_string());
    assert!(facts["networking"]["addresses"].is_array());
}

#[test]
fn no_address_is_loopback_or_link_local() {
    for address in facts().networking.addresses {
        let address: std::net::IpAddr = address.parse().unwrap();
        assert!(!address.is_loopback(), "{address}");
        assert!(!address.to_string().starts_with("fe80:"), "{address}");
        assert!(!address.to_string().starts_with("169.254."), "{address}");
    }
}

#[cfg(unix)]
mod unix {
    use super::*;

    #[test]
    fn the_kernel_is_what_uname_says() {
        let facts = facts();
        assert_eq!(facts.kernel, said("uname", &["-s"]));
        assert_eq!(facts.kernelrelease.unwrap(), said("uname", &["-r"]));
    }

    #[test]
    fn the_hostname_is_the_systems_short_name() {
        let short = said("hostname", &[]).to_lowercase();
        let short = short.split('.').next().unwrap().to_string();
        assert_eq!(facts().networking.hostname.unwrap(), short);
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;

    /// One of the values `lscpu` prints, by its label.
    fn lscpu(label: &str) -> Option<usize> {
        let printed = said("lscpu", &[]);
        let line = printed.lines().find(|line| line.starts_with(label))?;
        line.split(':').nth(1)?.trim().parse().ok()
    }

    #[test]
    fn processors_are_made_up_as_lscpu_says() {
        let processors = facts().processors;
        assert_eq!(Some(processors.count), lscpu("CPU(s):"));
        assert_eq!(processors.physicalcount, lscpu("Socket(s):"));
        assert_eq!(processors.cores, lscpu("Core(s) per socket:"));
        assert_eq!(processors.threads, lscpu("Thread(s) per core:"));
    }

    #[test]
    fn the_distribution_is_what_os_release_says() {
        let described = std::fs::read_to_string("/etc/os-release").unwrap();
        let field = |name: &str| {
            let line = described.lines().find(|line| line.starts_with(name))?;
            Some(line.split_once('=')?.1.trim_matches('"').to_string())
        };
        let os = facts().os;
        let distro = os.distro.unwrap();
        assert_eq!(distro.description, field("PRETTY_NAME="));
        assert_eq!(os.release.map(|release| release.full), field("VERSION_ID="));
        // Whatever it is, it's named, and the name isn't the kernel's.
        let id = field("ID=").unwrap();
        assert!(
            os.name.to_lowercase().starts_with(&id[..3]),
            "{} for {id}",
            os.name
        );
    }

    #[test]
    fn no_address_is_a_temporary_one() {
        let listed = said("ip", &["-6", "-o", "addr", "show", "temporary"]);
        let temporary: Vec<&str> = listed
            .lines()
            .filter_map(|line| line.split_whitespace().nth(3)?.split('/').next())
            .collect();
        for address in facts().networking.addresses {
            assert!(!temporary.contains(&address.as_str()), "{address}");
        }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::*;

    fn sysctl(name: &str) -> usize {
        said("sysctl", &["-n", name]).parse().unwrap()
    }

    #[test]
    fn the_version_and_build_are_what_sw_vers_says() {
        let macosx = facts().os.macosx.unwrap();
        assert_eq!(
            macosx.version.unwrap().full,
            said("sw_vers", &["-productVersion"])
        );
        assert_eq!(macosx.build.unwrap(), said("sw_vers", &["-buildVersion"]));
    }

    #[test]
    fn processors_are_counted_as_the_kernel_says() {
        let processors = facts().processors;
        assert_eq!(processors.count, sysctl("hw.logicalcpu_max"));
        assert_eq!(processors.physicalcount, Some(sysctl("hw.physicalcpu_max")));
        assert_eq!(processors.cores, Some(sysctl("machdep.cpu.core_count")));
        assert_eq!(processors.models.len(), processors.count);
        assert_eq!(
            processors.models[0],
            said("sysctl", &["-n", "machdep.cpu.brand_string"])
        );
    }

    #[test]
    fn no_address_is_a_temporary_one() {
        let listed = said("ifconfig", &[]);
        let temporary: Vec<&str> = listed
            .lines()
            .filter(|line| line.contains("inet6") && line.contains("temporary"))
            .filter_map(|line| line.split_whitespace().nth(1))
            .collect();
        for address in facts().networking.addresses {
            assert!(!temporary.contains(&address.as_str()), "{address}");
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::*;

    #[test]
    fn the_kernel_release_is_in_what_ver_says() {
        // Such as `Microsoft Windows [Version 10.0.20348.2700]`.
        let release = facts().kernelrelease.unwrap();
        let ver = said("cmd", &["/c", "ver"]);
        assert!(ver.contains(&release), "{release} in {ver}");
    }

    #[test]
    fn a_servers_release_is_its_year() {
        let os = facts().os;
        let product = os.windows.unwrap().product_name.unwrap();
        let release = os.release.unwrap().full;
        if product.contains("Server") {
            assert!(product.contains(&release), "{release} in {product}");
        } else {
            assert!(release == "10" || release == "11", "{release}");
        }
    }

    #[test]
    fn processors_are_counted_as_windows_says() {
        let processors = facts().processors;
        let told: usize = std::env::var("NUMBER_OF_PROCESSORS")
            .unwrap()
            .parse()
            .unwrap();
        // A program is told of one group's, which is all of them up to 64.
        assert!(processors.count >= told);
        assert_eq!(processors.models.len(), processors.physicalcount.unwrap());
    }

    #[test]
    fn services_are_listed_without_the_copies_for_one_sign_in() {
        let services = facts().services.unwrap();
        let listed = |name: &str| {
            services
                .iter()
                .any(|service| service.eq_ignore_ascii_case(name))
        };
        assert!(listed("EventLog"));
        assert!(listed("Dnscache"));
        // Those copies end with an underscore and a few hex digits.
        let for_one_sign_in = |name: &&String| {
            let Some((_, end)) = name.rsplit_once('_') else {
                return false;
            };
            end.len() >= 4 && end.chars().all(|digit| digit.is_ascii_hexdigit())
        };
        let copies: Vec<&String> = services.iter().filter(for_one_sign_in).collect();
        assert!(copies.is_empty(), "{copies:?}");
    }

    #[test]
    fn the_architecture_is_the_processors_own() {
        let recorded = std::env::var("PROCESSOR_ARCHITEW6432")
            .or_else(|_| std::env::var("PROCESSOR_ARCHITECTURE"))
            .unwrap();
        let expected = if recorded.eq_ignore_ascii_case("ARM64") {
            "arm64"
        } else {
            "x86_64"
        };
        assert_eq!(facts().os.architecture.unwrap(), expected);
    }
}
