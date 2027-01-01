//! What this copy of the command is: its version, and what it was built from
//! and with.

use serde::Serialize;

/// What the build notes for something it couldn't find out, such as the commit
/// when the source was copied without its history.
const NOT_FOUND: &str = "VERGEN_IDEMPOTENT_OUTPUT";

/// The build of the command that's running.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct BuildInfo {
    pub(crate) version: &'static str,
    /// The commit it was built from, if the source had its history.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) commit: Option<&'static str>,
    /// The version of the Rust compiler that built it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) rustc: Option<&'static str>,
    /// When it was built.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) built: Option<String>,
}

impl BuildInfo {
    pub(crate) fn current() -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION"),
            commit: found(env!("VERGEN_GIT_SHA")),
            rustc: found(env!("VERGEN_RUSTC_SEMVER")),
            built: found(env!("VERGEN_BUILD_TIMESTAMP")).map(to_the_second),
        }
    }
}

/// What the build noted, unless it noted that it couldn't find it out.
fn found(noted: &'static str) -> Option<&'static str> {
    (noted != NOT_FOUND && !noted.is_empty()).then_some(noted)
}

/// A moment without its fraction of a second, which nobody wants of a build:
/// `2027-01-01T08:09:21Z` of `2027-01-01T08:09:21.871641000Z`.
fn to_the_second(moment: &str) -> String {
    match moment.split_once('.') {
        Some((whole, fraction)) if fraction.ends_with('Z') => format!("{whole}Z"),
        _ => moment.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_build_could_not_find_out_is_left_out() {
        assert_eq!(found("1.96.0"), Some("1.96.0"));
        assert_eq!(found(NOT_FOUND), None);
        assert_eq!(found(""), None);
    }

    #[test]
    fn when_it_was_built_is_said_to_the_second() {
        assert_eq!(
            to_the_second("2027-01-01T08:09:21.871641000Z"),
            "2027-01-01T08:09:21Z"
        );
        // One that has no fraction, or isn't written that way, is left alone.
        assert_eq!(
            to_the_second("2027-01-01T08:09:21Z"),
            "2027-01-01T08:09:21Z"
        );
        assert_eq!(
            to_the_second("2027-01-01T08:09:21.5+01:00"),
            "2027-01-01T08:09:21.5+01:00"
        );
    }

    #[test]
    fn this_build_says_what_it_is() {
        let build = BuildInfo::current();
        assert_eq!(build.version, env!("CARGO_PKG_VERSION"));
        // The compiler and the time are always known. The commit is only known
        // where the source has its history.
        let rustc = build.rustc.unwrap();
        assert!(rustc.split('.').count() >= 3, "{rustc}");
        // Such as `2027-01-01T08:09:21Z`.
        let built = build.built.unwrap();
        assert_eq!(built.len(), 20, "{built}");
        assert!(built.starts_with("20") && built.ends_with('Z'), "{built}");
        if let Some(commit) = build.commit {
            assert_eq!(commit.len(), 40, "{commit}");
            assert!(
                commit.chars().all(|digit| digit.is_ascii_hexdigit()),
                "{commit}"
            );
        }
    }
}
