//! Asks Linux's filesystems how full they are, without waiting for one that
//! never answers.
//!
//! The kernel's answer for a share comes from its server, and for a mount
//! beneath a share it's found by way of the share. A server that's gone never
//! answers, and the kernel has no way to be told to stop waiting. So the
//! asking is done on another thread, which is left to its waiting when it's
//! been too long.

use std::collections::BTreeSet;
use std::ffi::CString;
use std::mem::MaybeUninit;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use crate::unix::wide;
use crate::{Space, mounts};

/// How long a filesystem gets to say how full it is.
const LIMIT: Duration = Duration::from_secs(1);

/// The paths that were asked after and haven't been answered for, each with a
/// thread still waiting. They aren't asked after again until they are, so a
/// program that gathers the facts over and over has one thread waiting for a
/// server that's gone, and not one more each time.
static UNANSWERED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn unanswered() -> MutexGuard<'static, BTreeSet<String>> {
    // Whatever panicked while holding it left it a set of paths, as it was.
    UNANSWERED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Asks how full the filesystem mounted at each path is, one after another.
pub(crate) struct Asker {
    ask: fn(&str) -> Space,
    limit: Duration,
    /// The thread that does the asking, once there's been something to ask,
    /// and until it's been left waiting.
    worker: Option<Worker>,
}

struct Worker {
    paths: Sender<String>,
    answers: Receiver<Space>,
}

impl Asker {
    pub(crate) fn new() -> Self {
        Self::asking(space_at, LIMIT)
    }

    fn asking(ask: fn(&str) -> Space, limit: Duration) -> Self {
        Self {
            ask,
            limit,
            worker: None,
        }
    }

    /// How full the filesystem mounted at a path is. One that doesn't say in
    /// time, or hasn't yet from being asked before, is given as holding
    /// nothing, as facter gives one that won't say.
    pub(crate) fn space_of(&mut self, path: &str) -> Space {
        self.answer_for(path).unwrap_or_else(nothing)
    }

    fn answer_for(&mut self, path: &str) -> Option<Space> {
        if !unanswered().insert(path.to_string()) {
            return None;
        }
        if self.worker.is_none() {
            self.worker = Worker::start(self.ask);
        }
        let worker = self.worker.as_ref()?;
        worker.paths.send(path.to_string()).ok()?;
        let answer = worker.answers.recv_timeout(self.limit).ok();
        if answer.is_none() {
            // It's left to its waiting, and the next is asked by another.
            self.worker = None;
        }
        answer
    }
}

impl Worker {
    /// Starts a thread that answers for each path it's sent, until there's
    /// nobody left to send one or to hear the answer.
    fn start(ask: fn(&str) -> Space) -> Option<Self> {
        let (paths, asked) = channel::<String>();
        let (answered, answers) = channel();
        let work = move || {
            for path in asked {
                let space = ask(&path);
                unanswered().remove(&path);
                if answered.send(space).is_err() {
                    break;
                }
            }
        };
        let started = thread::Builder::new()
            .name("mounts".to_string())
            .spawn(work);
        started.ok().map(|_| Self { paths, answers })
    }
}

/// A filesystem that holds nothing.
fn nothing() -> Space {
    mounts::space(0, 0, 0, 0)
}

/// How much the filesystem mounted at a path holds and how full it is, as the
/// kernel says, however long it takes to.
fn space_at(path: &str) -> Space {
    let Some(described) = described(path) else {
        return nothing();
    };
    let block = wide(described.f_frsize);
    let bytes = |blocks: u64| blocks.saturating_mul(block);
    let size = bytes(wide(described.f_blocks));
    let available = bytes(wide(described.f_bavail));
    let used = size.saturating_sub(bytes(wide(described.f_bfree)));
    // How full it is to whoever isn't root, who can't use what's kept back.
    mounts::space(size, available, used, used.saturating_add(available))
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
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Not long, as these wait it out for filesystems that never answer.
    const SHORT: Duration = Duration::from_millis(20);

    /// Answers for any path but one that says it never will.
    fn answers_some(path: &str) -> Space {
        if path.contains("never") {
            loop {
                thread::park();
            }
        }
        mounts::space(4096, 1024, 3072, 4096)
    }

    #[test]
    fn the_root_says_how_full_it_is() {
        let space = Asker::new().space_of("/");
        assert!(space.size_bytes > 0);
        assert!(space.used_bytes <= space.size_bytes);
        assert!(space.available_bytes <= space.size_bytes);
        assert!(space.capacity.ends_with('%'), "{}", space.capacity);
    }

    #[test]
    fn a_path_with_nothing_mounted_at_it_holds_nothing() {
        let space = Asker::new().space_of("/nowhere/at/all");
        assert_eq!(space, nothing());
        assert_eq!(space.size, "0 bytes");
        assert_eq!(space.capacity, "100%");
        // It answered, so it can be asked again.
        assert!(!unanswered().contains("/nowhere/at/all"));
    }

    #[test]
    fn one_that_never_answers_is_not_waited_for_and_the_next_is_still_asked() {
        let mut asker = Asker::asking(answers_some, SHORT);
        assert_eq!(asker.space_of("/answers/first").size_bytes, 4096);
        assert_eq!(asker.space_of("/never/answers/one"), nothing());
        assert_eq!(asker.space_of("/answers/after").size_bytes, 4096);
        assert!(unanswered().contains("/never/answers/one"));
        assert!(!unanswered().contains("/answers/after"));
    }

    #[test]
    fn one_still_waited_for_is_not_asked_again() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        fn counts(path: &str) -> Space {
            ASKED.fetch_add(1, Ordering::SeqCst);
            answers_some(path)
        }

        let path = "/never/answers/twice";
        assert_eq!(Asker::asking(counts, SHORT).space_of(path), nothing());
        // Another gathering of the facts, by another asker.
        assert_eq!(Asker::asking(counts, SHORT).space_of(path), nothing());
        assert_eq!(ASKED.load(Ordering::SeqCst), 1);
    }
}
