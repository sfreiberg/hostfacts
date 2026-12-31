//! Checks the facts against what the system's own tools say of this host. A test
//! whose tool isn't installed, as in a small container, has nothing to compare
//! with and passes.

use std::io::ErrorKind;
use std::process::Command;

use hostfacts::{Facts, Fqdn};

fn facts() -> Facts {
    hostfacts::gather_with(Fqdn::Skip).unwrap()
}

/// What a tool prints, in English and without the space around it, or nothing
/// if this host doesn't have the tool.
fn said(program: &str, arguments: &[&str]) -> Option<String> {
    let run = Command::new(program)
        .args(arguments)
        .env("LC_ALL", "C")
        .output();
    let output = match run {
        Ok(output) => output,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            eprintln!("no {program} here to compare with");
            return None;
        }
        Err(error) => panic!("{program} {arguments:?}: {error}"),
    };
    assert!(output.status.success(), "{program} {arguments:?} failed");
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn addresses() -> Vec<String> {
    facts().networking.addresses.unwrap()
}

#[test]
fn every_fact_can_be_written_as_json() {
    let facts = serde_json::to_value(facts()).unwrap();
    assert!(facts["kernel"].is_string());
    assert!(facts["networking"]["addresses"].is_array());
    // What went wrong isn't a fact.
    assert!(facts.get("errors").is_none());
}

#[test]
fn the_interfaces_were_listed() {
    let facts = facts();
    assert_eq!(facts.errors, []);
    assert!(facts.networking.interfaces.is_some());
}

#[test]
fn no_address_is_loopback_or_link_local() {
    for address in addresses() {
        let parsed: std::net::IpAddr = address.parse().unwrap();
        assert!(!parsed.is_loopback(), "{address}");
        assert!(!address.starts_with("fe80:"), "{address}");
        assert!(!address.starts_with("169.254."), "{address}");
    }
}

#[cfg(unix)]
mod unix {
    use super::*;

    #[test]
    fn the_kernel_is_what_uname_says() {
        let facts = facts();
        let (Some(kernel), Some(release)) = (said("uname", &["-s"]), said("uname", &["-r"])) else {
            return;
        };
        assert_eq!(facts.kernel, kernel);
        assert_eq!(facts.kernelrelease.unwrap(), release);
    }

    #[test]
    fn the_architecture_is_what_uname_says_spelled_one_way() {
        let Some(machine) = said("uname", &["-m"]) else {
            return;
        };
        let expected = match machine.as_str() {
            "aarch64" | "arm64" => "arm64",
            "amd64" | "x86_64" => "x86_64",
            other => other,
        };
        assert_eq!(facts().os.architecture.unwrap(), expected);
    }

    #[test]
    fn the_hostname_is_the_systems_short_name() {
        let Some(hostname) = said("hostname", &[]) else {
            return;
        };
        let short = hostname.to_lowercase();
        let short = short.split('.').next().unwrap().to_string();
        assert_eq!(facts().networking.hostname.unwrap(), short);
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;

    /// One of the values `lscpu` prints, by its label. It indents some of them.
    fn lscpu(printed: &str, label: &str) -> Option<usize> {
        let line = printed
            .lines()
            .find(|line| line.trim_start().starts_with(label))?;
        line.split(':').nth(1)?.trim().parse().ok()
    }

    #[test]
    fn processors_are_made_up_as_lscpu_says() {
        let Some(printed) = said("lscpu", &[]) else {
            return;
        };
        let processors = facts().processors;
        assert_eq!(Some(processors.count), lscpu(&printed, "CPU(s):"));
        assert_eq!(processors.physicalcount, lscpu(&printed, "Socket(s):"));
        assert_eq!(processors.cores, lscpu(&printed, "Core(s) per socket:"));
        assert_eq!(processors.threads, lscpu(&printed, "Thread(s) per core:"));
    }

    #[test]
    fn each_processor_the_kernel_names_has_a_model() {
        let described = std::fs::read_to_string("/proc/cpuinfo").unwrap();
        let named = described
            .lines()
            .filter(|line| line.starts_with("model name"))
            .count();
        // Some Arm kernels name none.
        if named > 0 {
            let processors = facts().processors;
            assert_eq!(processors.models.len(), named);
            assert_eq!(processors.count, named);
        }
    }

    #[test]
    fn the_distribution_is_what_os_release_says() {
        let files = ["/etc/os-release", "/usr/lib/os-release"];
        let Some(described) = files
            .iter()
            .find_map(|file| std::fs::read_to_string(file).ok())
        else {
            return;
        };
        let field = |name: &str| {
            let line = described.lines().find(|line| line.starts_with(name))?;
            Some(line.split_once('=')?.1.trim_matches('"').to_string())
        };
        let os = facts().os;
        let distro = os.distro.unwrap();
        assert_eq!(distro.description, field("PRETTY_NAME="));
        assert_eq!(distro.codename, field("VERSION_CODENAME="));
        assert_eq!(os.release.map(|release| release.full), field("VERSION_ID="));
        // One that says what it is has a name of its own, and is in a family.
        if field("NAME=").is_some() {
            assert!(!os.name.is_empty() && os.name != "Linux", "{}", os.name);
            assert!(
                !os.family.is_empty() && os.family != "Linux",
                "{}",
                os.family
            );
        }
    }

    #[test]
    fn no_address_is_a_privacy_address() {
        let Some(listed) = said("ip", &["-6", "-o", "addr", "show", "temporary"]) else {
            return;
        };
        let privacy: Vec<&str> = listed
            .lines()
            .filter_map(|line| line.split_whitespace().nth(3)?.split('/').next())
            .collect();
        for address in addresses() {
            assert!(!privacy.contains(&address.as_str()), "{address}");
        }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::*;

    fn sysctl(name: &str) -> usize {
        said("sysctl", &["-n", name]).unwrap().parse().unwrap()
    }

    #[test]
    fn the_version_and_build_are_what_sw_vers_says() {
        let macosx = facts().os.macosx.unwrap();
        assert_eq!(
            Some(macosx.version.unwrap().full),
            said("sw_vers", &["-productVersion"])
        );
        assert_eq!(macosx.build, said("sw_vers", &["-buildVersion"]));
    }

    #[test]
    fn the_release_is_darwins() {
        let release = facts().os.release.unwrap();
        assert_eq!(Some(release.full), said("uname", &["-r"]));
    }

    #[test]
    fn processors_are_counted_as_the_kernel_says() {
        let processors = facts().processors;
        assert_eq!(processors.count, sysctl("hw.logicalcpu_max"));
        assert_eq!(processors.physicalcount, Some(sysctl("hw.physicalcpu_max")));
        assert_eq!(processors.cores, Some(sysctl("machdep.cpu.core_count")));
        assert_eq!(processors.models.len(), processors.count);
        let brand = said("sysctl", &["-n", "machdep.cpu.brand_string"]);
        assert_eq!(processors.models.first().cloned(), brand);
    }

    #[test]
    fn no_address_is_a_privacy_address() {
        let listed = said("ifconfig", &[]).unwrap();
        let privacy: Vec<&str> = listed
            .lines()
            .filter(|line| line.contains("inet6") && line.contains("temporary"))
            .filter_map(|line| line.split_whitespace().nth(1))
            .collect();
        for address in addresses() {
            assert!(!privacy.contains(&address.as_str()), "{address}");
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::*;

    /// What a PowerShell command prints, a line for each thing.
    fn powershell(command: &str) -> Vec<String> {
        let printed = said("powershell", &["-NoProfile", "-Command", command]).unwrap();
        printed
            .lines()
            .map(|line| line.trim().to_lowercase())
            .collect()
    }

    #[test]
    fn the_kernel_release_is_in_what_ver_says() {
        // Such as `Microsoft Windows [Version 10.0.20348.2700]`.
        let release = facts().kernelrelease.unwrap();
        let ver = said("cmd", &["/c", "ver"]).unwrap();
        assert!(ver.contains(&release), "{release} in {ver}");
    }

    #[test]
    fn the_release_is_a_servers_year_or_a_version() {
        let os = facts().os;
        let product = os.windows.unwrap().product_name.unwrap();
        let release = os.release.unwrap().full;
        if product.contains("Server") {
            assert!(release.starts_with("20"), "{release} for {product}");
            // One that says its year says the same one.
            let says_its_year = product
                .split_whitespace()
                .any(|word| word.starts_with("20"));
            assert!(
                !says_its_year || product.contains(&release),
                "{release} for {product}"
            );
        } else {
            assert!(
                ["7", "8", "8.1", "10", "11"].contains(&release.as_str()),
                "{release}"
            );
            assert!(product.contains(&release), "{release} for {product}");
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
    fn services_are_the_ones_the_registry_has_that_stay() {
        // Services of their own or sharing a process, without the copies made for
        // whoever signs in.
        let mut expected = powershell(
            "Get-ChildItem HKLM:\\SYSTEM\\CurrentControlSet\\Services | \
             Where-Object { $kind = $_.GetValue('Type'); \
             ($kind -band 0x30) -ne 0 -and ($kind -band 0x80) -eq 0 } | \
             ForEach-Object { $_.PSChildName }",
        );
        expected.sort();
        let mut services: Vec<String> = facts().services.unwrap();
        services
            .iter_mut()
            .for_each(|service| *service = service.to_lowercase());
        services.sort();
        assert_eq!(services, expected);
        assert!(services.contains(&"eventlog".to_string()));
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
