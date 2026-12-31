use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Os {
    /// The distribution on Linux, such as `Ubuntu`, and the kernel elsewhere.
    pub name: String,
    /// The family of distributions on Linux, such as `Debian` or `RedHat`, and
    /// the kernel elsewhere.
    pub family: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release: Option<Release>,
    /// `x86_64` or `arm64`, whatever the system calls it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub architecture: Option<String>,
    /// On Linux.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distro: Option<Distro>,
    /// On a Mac, whose `release` is Darwin's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub macosx: Option<Macosx>,
    /// On Windows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub windows: Option<Windows>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Release {
    pub full: String,
    pub major: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minor: Option<String>,
}

impl Release {
    /// `14.1-RELEASE` is 14 and 1.
    pub(crate) fn of(full: &str) -> Option<Self> {
        let full = full.trim();
        let mut parts = full.split('.');
        let major = parts.next().filter(|major| !major.is_empty())?;
        let minor: Option<String> = parts.next().map(|minor| {
            let digits = minor.chars().take_while(char::is_ascii_digit);
            digits.collect()
        });
        Some(Self {
            full: full.to_string(),
            major: major.to_string(),
            minor: minor.filter(|minor| !minor.is_empty()),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Distro {
    /// The distribution, such as `Ubuntu`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Its version with each number apart, so Ubuntu's `24.04` is 24 and 04.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release: Option<Release>,
    /// What it calls itself in full, such as `Ubuntu 24.04.1 LTS`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codename: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Macosx {
    pub product: String,
    /// Such as `25G83`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<MacVersion>,
}

/// A version of macOS, such as 26.6.2.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MacVersion {
    pub full: String,
    pub major: String,
    pub minor: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Windows {
    /// Such as `Windows 11 Pro`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product_name: Option<String>,
    /// Such as `24H2`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_version: Option<String>,
}

/// The numbers a release starts with: `6.8.0` of `6.8.0-45-generic`.
pub(crate) fn kernel_version(release: &str) -> Option<String> {
    let numbers: String = release
        .chars()
        .take_while(|character| character.is_ascii_digit() || *character == '.')
        .collect();
    let numbers = numbers.trim_end_matches('.');
    (!numbers.is_empty()).then(|| numbers.to_string())
}

/// The first two numbers of a version.
pub(crate) fn major_version(version: &str) -> String {
    let parts: Vec<&str> = version.split('.').take(2).collect();
    parts.join(".")
}

/// One spelling for each architecture, as the systems have several.
pub(crate) fn architecture(reported: &str) -> String {
    match reported.to_lowercase().as_str() {
        "aarch64" | "arm64" => "arm64".to_string(),
        "x86_64" | "amd64" | "x64" => "x86_64".to_string(),
        other => other.to_string(),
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
    fn releases_are_split_into_their_numbers() {
        assert_eq!(Release::of("9.4"), release("9.4", "9", Some("4")));
        assert_eq!(Release::of("25.6.0"), release("25.6.0", "25", Some("6")));
        assert_eq!(
            Release::of("14.1-RELEASE"),
            release("14.1-RELEASE", "14", Some("1"))
        );
        assert_eq!(Release::of("12"), release("12", "12", None));
        assert_eq!(Release::of(""), None);
    }

    #[test]
    fn kernel_versions_are_the_numbers_a_release_starts_with() {
        assert_eq!(kernel_version("6.8.0-45-generic").as_deref(), Some("6.8.0"));
        assert_eq!(kernel_version("14.1-RELEASE").as_deref(), Some("14.1"));
        assert_eq!(kernel_version("25.6.0").as_deref(), Some("25.6.0"));
        assert_eq!(kernel_version("generic"), None);
        assert_eq!(major_version("6.8.0"), "6.8");
        assert_eq!(major_version("10.0.26100"), "10.0");
        assert_eq!(major_version("14"), "14");
    }

    #[test]
    fn architectures_are_spelled_one_way() {
        assert_eq!(architecture("aarch64"), "arm64");
        assert_eq!(architecture("ARM64"), "arm64");
        assert_eq!(architecture("AMD64"), "x86_64");
        assert_eq!(architecture("x86_64"), "x86_64");
        assert_eq!(architecture("x86"), "x86");
    }
}
