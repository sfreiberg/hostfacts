//! Asks after paths without waiting for an answer that never comes.
//!
//! Some of what the kernel can be asked of a path it finds out from somewhere
//! else, such as a share's server, and it has no way to be told to stop
//! waiting for one that's gone. So the asking is done on another thread, which
//! is left to its waiting when it's been too long.

use std::collections::BTreeSet;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

/// The paths that were asked after and haven't been answered for, each with a
/// thread still waiting. They aren't asked after again until they are, so a
/// program that gathers the facts over and over has one thread waiting for a
/// server that's gone, and not one more each time.
static UNANSWERED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn unanswered() -> MutexGuard<'static, BTreeSet<String>> {
    // Whatever panicked while holding it left it a set of paths, as it was.
    UNANSWERED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Asks the same thing of one path after another, giving each answer so long
/// to come.
pub(crate) struct Asker<Answer> {
    ask: fn(&str) -> Answer,
    limit: Duration,
    /// The thread that does the asking, once there's been something to ask,
    /// and until it's been left waiting.
    worker: Option<Worker<Answer>>,
}

struct Worker<Answer> {
    paths: Sender<String>,
    answers: Receiver<Answer>,
}

impl<Answer: Send + 'static> Asker<Answer> {
    pub(crate) fn new(ask: fn(&str) -> Answer, limit: Duration) -> Self {
        Self {
            ask,
            limit,
            worker: None,
        }
    }

    /// The answer for a path, unless it doesn't come in time, or hasn't yet
    /// from being asked before.
    pub(crate) fn answer_for(&mut self, path: &str) -> Option<Answer> {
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

impl<Answer: Send + 'static> Worker<Answer> {
    /// Starts a thread that answers for each path it's sent, until there's
    /// nobody left to send one or to hear the answer.
    fn start(ask: fn(&str) -> Answer) -> Option<Self> {
        let (paths, asked) = channel::<String>();
        let (answered, answers) = channel();
        let work = move || {
            for path in asked {
                let answer = ask(&path);
                unanswered().remove(&path);
                if answered.send(answer).is_err() {
                    break;
                }
            }
        };
        let started = thread::Builder::new().name("asker".to_string()).spawn(work);
        started.ok().map(|_| Self { paths, answers })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Not long, as these wait it out for answers that never come.
    const SHORT: Duration = Duration::from_millis(20);
    /// Long enough for an answer that does come, however busy the host is.
    const LONG: Duration = Duration::from_secs(60);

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
        let mut asker = Asker::new(length, LONG);
        assert_eq!(asker.answer_for("/answers/again"), Some(14));
        assert_eq!(asker.answer_for("/answers/again"), Some(14));
        assert!(!unanswered().contains("/answers/again"));
    }

    #[test]
    fn one_that_never_answers_is_not_waited_for_and_the_next_is_still_asked() {
        let mut asker = Asker::new(length, SHORT);
        assert_eq!(asker.answer_for("/never/answers/one"), None);
        assert!(unanswered().contains("/never/answers/one"));
        // By another thread, which gets as long as it needs.
        asker.limit = LONG;
        assert_eq!(asker.answer_for("/answers/after"), Some(14));
        assert!(!unanswered().contains("/answers/after"));
    }

    #[test]
    fn one_still_waited_for_is_not_asked_again() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        fn counted(path: &str) -> usize {
            ASKED.fetch_add(1, Ordering::SeqCst);
            length(path)
        }

        let path = "/never/answers/twice";
        assert_eq!(Asker::new(counted, SHORT).answer_for(path), None);
        // Another gathering of the facts, by another asker.
        assert_eq!(Asker::new(counted, SHORT).answer_for(path), None);
        assert_eq!(ASKED.load(Ordering::SeqCst), 1);
    }
}
