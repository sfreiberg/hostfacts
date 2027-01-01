//! What this copy of the command is: its version, and what it was built from
//! and with.

use serde::Serialize;

/// What the build notes in place of something it couldn't find out, such as
/// the commit when the source was copied without its history. It has one for
/// a build that's asked to come out the same every time, and one for the rest.
const NOT_FOUND: [&str; 2] = ["VERGEN_IDEMPOTENT_OUTPUT", "VERGEN_UNAVAILABLE"];

/// The build of the command that's running.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct BuildInfo {
    pub(crate) version: &'static str,
    /// The commit it was built from, ending in `-dirty` if there were changes
    /// that weren't committed. Left out if the source had no history.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) commit: Option<String>,
    /// The version of the Rust compiler that built it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) rustc: Option<&'static str>,
    /// When it was built.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) built: Option<String>,
}

impl BuildInfo {
    /// The build script notes every one of these, so a name that's wrong here
    /// doesn't compile.
    pub(crate) fn current() -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION"),
            commit: commit(env!("VERGEN_GIT_SHA"), env!("VERGEN_GIT_DIRTY")),
            rustc: found(env!("VERGEN_RUSTC_SEMVER")),
            built: found(env!("VERGEN_BUILD_TIMESTAMP")).map(to_the_second),
        }
    }
}

/// What the build noted, unless it noted that it couldn't find it out.
fn found(noted: &'static str) -> Option<&'static str> {
    (!noted.is_empty() && !NOT_FOUND.contains(&noted)).then_some(noted)
}

/// The commit, marked if the source had changes that weren't in it, as the
/// command then isn't what that commit builds.
fn commit(sha: &'static str, dirty: &'static str) -> Option<String> {
    let changed = if dirty == "true" { "-dirty" } else { "" };
    found(sha).map(|sha| format!("{sha}{changed}"))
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
        assert_eq!(found("VERGEN_IDEMPOTENT_OUTPUT"), None);
        assert_eq!(found("VERGEN_UNAVAILABLE"), None);
        assert_eq!(found(""), None);
    }

    #[test]
    fn a_commit_is_marked_when_the_source_had_changes() {
        assert_eq!(commit("60ddac6", "false").as_deref(), Some("60ddac6"));
        assert_eq!(commit("60ddac6", "true").as_deref(), Some("60ddac6-dirty"));
        // Nothing is said of changes to a commit that isn't known.
        assert_eq!(commit("VERGEN_UNAVAILABLE", "true"), None);
        assert_eq!(commit("VERGEN_UNAVAILABLE", "VERGEN_UNAVAILABLE"), None);
        assert_eq!(
            commit("60ddac6", "VERGEN_UNAVAILABLE").as_deref(),
            Some("60ddac6")
        );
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
        // Each of the rest is known to most builds and not to all: a copy of
        // the source with no history has no commit, and a build that's asked
        // to come out the same every time doesn't say when it was.
        if let Some(rustc) = build.rustc {
            assert!(rustc.split('.').count() >= 3, "{rustc}");
        }
        if let Some(built) = build.built {
            // Such as `2027-01-01T08:09:21Z`, in whatever year it's said to be.
            assert_eq!(built.len(), 20, "{built}");
            assert!(built.ends_with('Z') && built.contains('T'), "{built}");
        }
        if let Some(commit) = build.commit {
            let sha = commit.strip_suffix("-dirty").unwrap_or(&commit);
            assert!(sha.len() >= 7, "{commit}");
            assert!(
                sha.chars().all(|digit| digit.is_ascii_hexdigit()),
                "{commit}"
            );
        }
    }
}
