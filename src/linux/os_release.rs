//! The distribution, from what its `os-release` file says.

use crate::os::{Distro, Os, Release};

/// Ubuntu's `24.04` is one number, as facter has it.
fn whole(full: &str) -> Release {
    Release {
        full: full.to_string(),
        major: full.to_string(),
        minor: None,
    }
}

/// A Linux system from what its `os-release` file says.
pub(super) fn from_os_release(os_release: &str, architecture: Option<String>) -> Os {
    let field = |wanted: &str| {
        os_release.lines().find_map(|line| {
            let (name, value) = line.trim().split_once('=')?;
            let value = value.trim().trim_matches(['"', '\'']);
            (name == wanted && !value.is_empty()).then(|| value.to_string())
        })
    };
    let id = field("ID");
    let name = field("NAME").map(|name| distribution_name(&name));
    let like = field("ID_LIKE").or_else(|| id.clone());
    let family = like.and_then(|like| family_of(&like)).or_else(|| {
        // One that's in no family is its own.
        id.as_deref().map(capitalized)
    });
    let ubuntu = id.as_deref() == Some("ubuntu");
    let version = field("VERSION_ID");
    let release = version.clone().and_then(|version| {
        if ubuntu {
            Some(whole(&version))
        } else {
            crate::unix::release(&version)
        }
    });
    let distro = Distro {
        id: name.clone(),
        release: version.as_deref().and_then(crate::unix::release),
        description: field("PRETTY_NAME"),
        codename: field("VERSION_CODENAME"),
    };
    Os {
        name: name.unwrap_or_else(|| "Linux".to_string()),
        family: family.unwrap_or_else(|| "Linux".to_string()),
        release,
        architecture,
        distro: Some(distro),
        macosx: None,
        windows: None,
    }
}

/// A distribution's name as facter shortens it: `Debian` of `Debian GNU/Linux`,
/// and `RedHat` of `Red Hat Enterprise Linux`.
fn distribution_name(name: &str) -> String {
    let lower = name.to_lowercase();
    let words: Vec<&str> = name.split_whitespace().collect();
    let first = |count: usize| words.iter().take(count).copied().collect::<String>();
    if lower.starts_with("sles") {
        "SLES".to_string()
    } else if lower.starts_with("arch")
        || lower.starts_with("manjaro")
        || lower.starts_with("linux ")
    {
        // `Linuxmint` of `Linux Mint`, as the first word alone says nothing.
        capitalized(&first(2))
    } else if lower.starts_with("red") || lower.starts_with("oracle") {
        first(2)
    } else if lower.ends_with("azure linux") {
        words.iter().skip(1).take(2).copied().collect()
    } else if lower.ends_with("mariner") {
        words.last().copied().unwrap_or(name).to_string()
    } else if lower.starts_with("virtuozzo") {
        format!("{}Linux", first(1))
    } else {
        first(1)
    }
}

/// The families facter knows, and the distributions in each. The first that's
/// named anywhere in what a system says it's like is its family.
const FAMILIES: [(&str, &[&str]); 6] = [
    (
        "RedHat",
        &[
            "redhat",
            "rhel",
            "fedora",
            "centos",
            "scientific",
            "ascendos",
            "cloudlinux",
            "psbm",
            "oraclelinux",
            "ovs",
            "oel",
            "amazon",
            "xenserver",
            "xcp-ng",
            "virtuozzo",
            "photon",
            "mariner",
            "azurelinux",
        ],
    ),
    (
        "Debian",
        &["debian", "ubuntu", "huaweios", "linuxmint", "devuan", "kde"],
    ),
    ("Suse", &["sles", "sled", "suse"]),
    ("Gentoo", &["gentoo"]),
    ("Archlinux", &["arch", "manjaro"]),
    ("Mandrake", &["mandrake", "mandriva", "mageia"]),
];

fn family_of(like: &str) -> Option<String> {
    let like = like.to_lowercase();
    FAMILIES
        .iter()
        .find(|(_, members)| members.iter().any(|member| like.contains(member)))
        .map(|(family, _)| (*family).to_string())
}

fn capitalized(word: &str) -> String {
    let mut letters = word.chars();
    match letters.next() {
        Some(first) => first
            .to_uppercase()
            .chain(letters.flat_map(char::to_lowercase))
            .collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(full: &str, major: &str, minor: Option<&str>) -> Option<Release> {
        Some(Release {
            full: full.to_string(),
            major: major.to_string(),
            minor: minor.map(String::from),
        })
    }

    #[test]
    fn ubuntu_is_in_debians_family() {
        let os = from_os_release(
            "PRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\nNAME=\"Ubuntu\"\nVERSION_ID=\"24.04\"\n\
             VERSION_CODENAME=noble\nID=ubuntu\nID_LIKE=debian\n",
            Some("x86_64".to_string()),
        );

        assert_eq!(os.name, "Ubuntu");
        assert_eq!(os.family, "Debian");
        assert_eq!(os.release, release("24.04", "24.04", None));
        let distro = os.distro.unwrap();
        assert_eq!(distro.description.as_deref(), Some("Ubuntu 24.04.1 LTS"));
        assert_eq!(distro.codename.as_deref(), Some("noble"));
        assert_eq!(distro.id.as_deref(), Some("Ubuntu"));
        assert_eq!(distro.release, release("24.04", "24", Some("04")));
    }

    #[test]
    fn a_name_that_starts_with_linux_keeps_its_second_word() {
        let mint = from_os_release(
            "NAME=\"Linux Mint\"\nID=linuxmint\nID_LIKE=\"ubuntu debian\"\nVERSION_ID=\"22\"\n",
            None,
        );
        assert_eq!(
            (mint.name.as_str(), mint.family.as_str()),
            ("Linuxmint", "Debian")
        );
    }

    #[test]
    fn each_distribution_is_named_and_put_in_its_family() {
        let of = |text: &str| {
            let os = from_os_release(text, None);
            (os.name, os.family, os.release.map(|release| release.major))
        };
        let all = |name: &str, family: &str, major: &str| {
            (
                name.to_string(),
                family.to_string(),
                Some(major.to_string()),
            )
        };

        assert_eq!(
            of("NAME=\"Debian GNU/Linux\"\nVERSION_ID=\"12\"\nID=debian\n"),
            all("Debian", "Debian", "12")
        );
        assert_eq!(
            of(
                "NAME=\"Red Hat Enterprise Linux\"\nVERSION_ID=\"9.4\"\nID=\"rhel\"\nID_LIKE=\"fedora\"\n"
            ),
            all("RedHat", "RedHat", "9")
        );
        assert_eq!(
            of(
                "NAME=\"Rocky Linux\"\nVERSION_ID=\"9.4\"\nID=\"rocky\"\nID_LIKE=\"rhel centos fedora\"\n"
            ),
            all("Rocky", "RedHat", "9")
        );
        assert_eq!(
            of(
                "NAME=\"openSUSE Leap\"\nVERSION_ID=\"15.6\"\nID=\"opensuse-leap\"\nID_LIKE=\"suse opensuse\"\n"
            ),
            all("openSUSE", "Suse", "15")
        );
        // In no family facter knows, so its own.
        assert_eq!(
            of("NAME=\"Alpine Linux\"\nID=alpine\nVERSION_ID=3.20.3\n"),
            all("Alpine", "Alpine", "3")
        );
        // Arch has no version at all.
        let arch = from_os_release("NAME=\"Arch Linux\"\nID=arch\n", None);
        assert_eq!(
            (arch.name.as_str(), arch.family.as_str()),
            ("Archlinux", "Archlinux")
        );
        assert_eq!(arch.release, None);
    }

    #[test]
    fn a_system_that_does_not_say_is_only_linux() {
        let os = from_os_release("", None);
        assert_eq!((os.name.as_str(), os.family.as_str()), ("Linux", "Linux"));
        assert_eq!(os.release, None);
    }
}
