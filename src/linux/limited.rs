//! Asks after paths without waiting for an answer that never comes.
//!
//! Some of what the kernel can be asked of a path it finds out from somewhere
//! else, such as a share's server, and it has no way to be told to stop
//! waiting for one that's gone. So the asking is done on another thread, which
//! is left to its waiting when it's been too long.
//!
//! What's being asked after is kept for the whole program. Whoever asks after
//! a path that's already being asked after waits for the same answer, and
//! once one has waited too long the rest aren't kept waiting at all. So a
//! program that gathers the facts over and over, or many times at once, has
//! one thread waiting for a server that's gone, and not one more each time.

use std::collections::BTreeMap;
use std::panic::{self, AssertUnwindSafe};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// What a lock guards, whatever happened to the last to hold it. Nothing here
/// is left half-changed by a thread that stops.
fn locked<T>(guarded: &Mutex<T>) -> MutexGuard<'_, T> {
    guarded.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The paths being asked after just now, by anyone in the program.
pub(crate) struct Asked<Answer> {
    paths: Mutex<BTreeMap<String, Arc<Asking<Answer>>>>,
}

/// One asking after a path, which everyone who wants its answer waits on.
struct Asking<Answer> {
    progress: Mutex<Progress<Answer>>,
    changed: Condvar,
}

struct Progress<Answer> {
    /// How it ended, once it has: with an answer, or with none to give.
    ended: Option<Option<Answer>>,
    /// Whether somebody has waited too long for it already.
    late: bool,
}

impl<Answer> Asked<Answer> {
    pub(crate) const fn new() -> Self {
        Self {
            paths: Mutex::new(BTreeMap::new()),
        }
    }

    /// The asking after a path that's under way, or a new one, and whether
    /// it's new and so still has to be started.
    fn asking(&self, path: &str) -> (Arc<Asking<Answer>>, bool) {
        let mut paths = locked(&self.paths);
        if let Some(under_way) = paths.get(path) {
            return (Arc::clone(under_way), false);
        }
        let new = Arc::new(Asking {
            progress: Mutex::new(Progress {
                ended: None,
                late: false,
            }),
            changed: Condvar::new(),
        });
        paths.insert(path.to_string(), Arc::clone(&new));
        (new, true)
    }

    /// Ends an asking. The path is forgotten first, so whoever asks after it
    /// from now on starts afresh, and then those waiting are told.
    fn end(&self, path: &str, asking: &Asking<Answer>, answer: Option<Answer>) {
        locked(&self.paths).remove(path);
        locked(&asking.progress).ended = Some(answer);
        asking.changed.notify_all();
    }
}

impl<Answer: Clone> Asking<Answer> {
    /// The answer, if it comes within the limit. If it doesn't, that's noted,
    /// and nobody else waits for it.
    fn answer_within(&self, limit: Duration) -> Option<Answer> {
        let gives_up = Instant::now() + limit;
        let mut progress = locked(&self.progress);
        loop {
            if let Some(ended) = &progress.ended {
                return ended.clone();
            }
            let left = gives_up.saturating_duration_since(Instant::now());
            if progress.late || left.is_zero() {
                progress.late = true;
                return None;
            }
            let waited = self.changed.wait_timeout(progress, left);
            progress = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

/// Asks the same thing of one path after another, giving each answer so long
/// to come.
pub(crate) struct Asker<Answer: 'static> {
    ask: fn(&str) -> Answer,
    limit: Duration,
    asked: &'static Asked<Answer>,
    /// The thread that does the asking, once there's been something to ask,
    /// and until it's been left waiting.
    worker: Option<Sender<Job<Answer>>>,
}

/// A path for a worker to ask after, and the asking to end with its answer.
type Job<Answer> = (String, Arc<Asking<Answer>>);

impl<Answer: Clone + Send + 'static> Asker<Answer> {
    pub(crate) fn new(
        ask: fn(&str) -> Answer,
        limit: Duration,
        asked: &'static Asked<Answer>,
    ) -> Self {
        Self {
            ask,
            limit,
            asked,
            worker: None,
        }
    }

    /// The answer for a path, unless it doesn't come in time, or somebody has
    /// waited too long for it already and it still hasn't.
    pub(crate) fn answer_for(&mut self, path: &str) -> Option<Answer> {
        let (asking, new) = self.asked.asking(path);
        if new && !self.started(path, &asking) {
            self.asked.end(path, &asking, None);
        }
        let answer = asking.answer_within(self.limit);
        if new && answer.is_none() {
            // The worker may still be waiting, so it's left to that, and the
            // next path is asked after by another.
            self.worker = None;
        }
        answer
    }

    /// Hands an asking to the worker, starting one if there's none. It fails
    /// only if the system won't start a thread.
    fn started(&mut self, path: &str, asking: &Arc<Asking<Answer>>) -> bool {
        if self.worker.is_none() {
            self.worker = worker(self.ask, self.asked);
        }
        let job = (path.to_string(), Arc::clone(asking));
        let handed = self.worker.as_ref().map(|jobs| jobs.send(job));
        matches!(handed, Some(Ok(())))
    }
}

/// Starts a thread that asks after each path it's sent and ends the asking
/// with the answer, until there's nobody left to send one.
fn worker<Answer: Send + 'static>(
    ask: fn(&str) -> Answer,
    asked: &'static Asked<Answer>,
) -> Option<Sender<Job<Answer>>> {
    let (jobs, sent) = channel::<Job<Answer>>();
    let work = move || {
        for (path, asking) in sent {
            // An asking that fails outright still ends, with no answer, or
            // the path could never be asked after again.
            let answer = panic::catch_unwind(AssertUnwindSafe(|| ask(&path))).ok();
            asked.end(&path, &asking, answer);
        }
    };
    let started = thread::Builder::new().name("asker".to_string()).spawn(work);
    started.ok().map(|_| jobs)
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::*;

    /// Not long, as these wait it out for answers that never come.
    const SHORT: Duration = Duration::from_millis(20);
    /// Long enough for an answer that does come, however busy the host is.
    const LONG: Duration = Duration::from_secs(60);

    /// What's being asked after in one test, apart from every other's.
    fn asked() -> &'static Asked<usize> {
        Box::leak(Box::new(Asked::new()))
    }

    /// Waits for something another thread is about to make so.
    fn wait_until(so: impl Fn() -> bool) {
        let gives_up = Instant::now() + LONG;
        while !so() {
            assert!(Instant::now() < gives_up, "it never came about");
            thread::yield_now();
        }
    }

    /// How long a path is, unless it says it never answers.
    fn length(path: &str) -> usize {
        if path.contains("never") {
            loop {
                thread::park();
            }
        }
        path.len()
    }

    #[test]
    fn a_path_that_answers_can_be_asked_after_again() {
        let mut asker = Asker::new(length, LONG, asked());
        assert_eq!(asker.answer_for("/answers/again"), Some(14));
        assert_eq!(asker.answer_for("/answers/again"), Some(14));
    }

    #[test]
    fn one_that_never_answers_is_not_waited_for_and_the_next_is_still_asked() {
        let mut asker = Asker::new(length, SHORT, asked());
        assert_eq!(asker.answer_for("/never/answers"), None);
        // By another thread, which gets as long as it needs.
        asker.limit = LONG;
        assert_eq!(asker.answer_for("/answers/after"), Some(14));
    }

    #[test]
    fn one_still_waited_for_is_not_asked_again_or_waited_for() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        static BEGUN: Barrier = Barrier::new(2);
        fn counted(path: &str) -> usize {
            ASKED.fetch_add(1, Ordering::SeqCst);
            BEGUN.wait();
            length(path)
        }

        let asked = asked();
        let path = "/never/answers";
        assert_eq!(Asker::new(counted, SHORT, asked).answer_for(path), None);
        // Another gathering of the facts, by another asker. If it asked again
        // or waited, it would be for a long time.
        assert_eq!(Asker::new(counted, LONG, asked).answer_for(path), None);
        // The first asking has begun by now, and is the only one.
        BEGUN.wait();
        assert_eq!(ASKED.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_path_asked_after_by_two_at_once_is_asked_once_and_answered_for_both() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        static ANSWERS: AtomicBool = AtomicBool::new(false);
        fn held_back(path: &str) -> usize {
            ASKED.fetch_add(1, Ordering::SeqCst);
            wait_until(|| ANSWERS.load(Ordering::SeqCst));
            path.len()
        }

        let asked = asked();
        let path = "/asked/at/once";
        let ask = move || Asker::new(held_back, LONG, asked).answer_for(path);
        let (one, other) = (thread::spawn(ask), thread::spawn(ask));
        // Both are waiting once each holds the asking, as the list of what's
        // asked after and the worker do too.
        wait_until(|| {
            let asking = locked(&asked.paths).get(path).map(Arc::strong_count);
            asking == Some(4)
        });
        ANSWERS.store(true, Ordering::SeqCst);
        assert_eq!(one.join().unwrap(), Some(14));
        assert_eq!(other.join().unwrap(), Some(14));
        assert_eq!(ASKED.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_path_whose_answer_came_late_is_asked_after_again() {
        static ANSWERS: AtomicBool = AtomicBool::new(false);
        fn slow(path: &str) -> usize {
            wait_until(|| ANSWERS.load(Ordering::SeqCst));
            path.len()
        }

        let asked = asked();
        let path = "/answers/late";
        let mut asker = Asker::new(slow, SHORT, asked);
        assert_eq!(asker.answer_for(path), None);
        // Nobody waits for it while it's late.
        asker.limit = LONG;
        assert_eq!(asker.answer_for(path), None);
        ANSWERS.store(true, Ordering::SeqCst);
        // Once the late answer has come, the path is forgotten, and asking
        // after it is answered.
        wait_until(|| !locked(&asked.paths).contains_key(path));
        assert_eq!(asker.answer_for(path), Some(13));
    }

    #[test]
    fn an_asking_that_fails_outright_has_no_answer_and_holds_nothing_up() {
        fn failing(path: &str) -> usize {
            assert!(!path.contains("fails"), "as this test means it to");
            path.len()
        }

        let asked = asked();
        let mut asker = Asker::new(failing, LONG, asked);
        // At once, and not after waiting as long as it might.
        assert_eq!(asker.answer_for("/fails"), None);
        assert!(!locked(&asked.paths).contains_key("/fails"));
        // The same worker carries on.
        assert_eq!(asker.answer_for("/answers"), Some(8));
    }
}
