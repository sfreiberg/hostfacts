//! How the command says it went, to whatever ran it.

use std::process::ExitCode;

/// What the command exits with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status {
    Complete,
    NothingGathered,
    /// What clap exits with for arguments it can't make sense of, and what a
    /// filter that can't be read is refused with.
    BadArguments,
    SomeFactsMissing,
    NotWritten,
    /// What `jq` exits with when a filter fails on what it's given.
    FilterFailed,
    /// Only with `--exit-status`, which asks for it.
    NothingPicked,
    /// A shell reports 141 for a program stopped because its reader went
    /// away, which is what this amounts to.
    ReaderLeft,
}

impl Status {
    const ALL: [Self; 8] = [
        Self::Complete,
        Self::NothingGathered,
        Self::BadArguments,
        Self::SomeFactsMissing,
        Self::NotWritten,
        Self::FilterFailed,
        Self::NothingPicked,
        Self::ReaderLeft,
    ];

    pub(crate) fn code(self) -> u8 {
        match self {
            Self::Complete => 0,
            Self::NothingGathered => 1,
            Self::BadArguments => 2,
            Self::SomeFactsMissing => 3,
            Self::NotWritten => 4,
            Self::FilterFailed => 5,
            Self::NothingPicked => 6,
            Self::ReaderLeft => 141,
        }
    }

    fn meaning(self) -> &'static str {
        match self {
            Self::Complete => "everything asked for was printed",
            Self::NothingGathered => "no facts could be gathered",
            Self::BadArguments => "the arguments or the filter made no sense",
            Self::SomeFactsMissing => "some facts couldn't be gathered, and the rest were printed",
            Self::NotWritten => "what was asked for couldn't be written out",
            Self::FilterFailed => "the filter failed on these facts",
            Self::NothingPicked => {
                "with --exit-status, the filter picked out nothing, or null or false last"
            }
            Self::ReaderLeft => "whatever was reading stopped before the end",
        }
    }

    /// Every status with what it means, for the end of the help.
    pub(crate) fn table() -> String {
        let rows = Self::ALL.map(|status| format!("  {:>3}  {}", status.code(), status.meaning()));
        format!("Exit status:\n{}", rows.join("\n"))
    }
}

impl From<Status> for ExitCode {
    fn from(status: Status) -> Self {
        Self::from(status.code())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_status_has_a_code_of_its_own() {
        let mut codes = Status::ALL.map(Status::code).to_vec();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), Status::ALL.len());
        // What clap exits with for arguments it can't make sense of.
        assert_eq!(Status::BadArguments.code(), 2);
        assert_eq!(Status::Complete.code(), 0);
    }

    #[test]
    fn the_table_lists_every_status() {
        let table = Status::table();
        for status in Status::ALL {
            let row = format!("{:>3}  {}", status.code(), status.meaning());
            assert!(table.contains(&row), "{row} in {table}");
        }
    }
}
