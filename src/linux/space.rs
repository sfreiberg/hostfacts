//! How full Linux's filesystems are, which each is asked.

use std::ffi::CString;
use std::mem::MaybeUninit;
use std::time::Duration;

use crate::Space;
use crate::linux::limited::{Asked, Asker};
use crate::mount_rules::how_full;
use crate::unix::unsigned;

/// How long a filesystem gets to say how full it is. A share's answer comes
/// from its server, and one for a mount beneath a share by way of it, and a
/// server that's gone never answers.
pub(crate) const LIMIT: Duration = Duration::from_secs(1);

/// The filesystems being asked just now, by anyone in the program.
static ASKED: Asked<Space> = Asked::new();

/// Asks how full the filesystem mounted at each path is.
pub(crate) struct Spaces {
    asker: Asker<Space>,
}

impl Spaces {
    /// Gives each filesystem so long to say.
    pub(crate) fn within(limit: Duration) -> Self {
        Self {
            asker: Asker::new(space_at, limit, &ASKED),
        }
    }

    /// How full the filesystem mounted at a path is. One that doesn't say in
    /// time is given as holding nothing, as facter gives one that won't say.
    pub(crate) fn at(&mut self, path: &str) -> Space {
        let answer = self.asker.answer_for(path);
        answer.unwrap_or_else(|| how_full(0, 0, 0))
    }
}

/// How much the filesystem mounted at a path holds and how full it is, as the
/// kernel says, however long it takes to. One that won't say holds nothing.
fn space_at(path: &str) -> Space {
    let Some(described) = described(path) else {
        return how_full(0, 0, 0);
    };
    let block = unsigned(described.f_frsize);
    let bytes = |blocks: u64| blocks.saturating_mul(block);
    how_full(
        bytes(unsigned(described.f_blocks)),
        bytes(unsigned(described.f_bfree)),
        bytes(unsigned(described.f_bavail)),
    )
}

/// What the filesystem mounted at a path says of itself. It's asked in the way
/// that has room for the largest there are, whatever the size of this
/// system's numbers.
fn described(path: &str) -> Option<libc::statvfs64> {
    let path = CString::new(path).ok()?;
    let mut described = MaybeUninit::<libc::statvfs64>::uninit();
    // SAFETY: the path ends with a NUL, and there's room for all it fills in.
    let asked = unsafe { libc::statvfs64(path.as_ptr(), described.as_mut_ptr()) };
    // SAFETY: it said it filled it in.
    (asked == 0).then(|| unsafe { described.assume_init() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Long enough for a filesystem on this host to say, however busy it is.
    const LONG: Duration = Duration::from_secs(60);

    #[test]
    fn the_root_says_how_full_it_is() {
        let space = Spaces::within(LONG).at("/");
        assert!(space.size_bytes > 0);
        assert!(space.used_bytes <= space.size_bytes);
        assert!(space.available_bytes <= space.size_bytes);
        assert!(space.capacity.ends_with('%'), "{}", space.capacity);
    }

    #[test]
    fn a_path_with_nothing_mounted_at_it_holds_nothing() {
        let space = Spaces::within(LONG).at("/nowhere/at/all");
        assert_eq!(space.size_bytes, 0);
        assert_eq!(space.size, "0 bytes");
        assert_eq!(space.capacity, "100%");
    }
}
