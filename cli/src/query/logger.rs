//! Prints what a filter says with `debug` and `stderr`, as jq does. The
//! library says them through a logger, and nothing prints them otherwise.
//!
//! They go straight to standard error as they're said. A logger is the whole
//! program's, and a filter with no end can say them without end, so they
//! aren't kept to be handed on.

use std::io::Write;

use log::{Level, LevelFilter, Log, Metadata, Record};

/// Where the library's own messages come from. Nothing else that logs is
/// printed, or it would be among the complaints.
const FROM_FILTERS: &str = "jaq";

struct ToStandardError;

impl Log for ToStandardError {
    fn enabled(&self, about: &Metadata<'_>) -> bool {
        about.target().starts_with(FROM_FILTERS)
    }

    fn log(&self, message: &Record<'_>) {
        if !self.enabled(message.metadata()) {
            return;
        }
        let said = message.args();
        let mut errors = std::io::stderr();
        // `debug` is said at one level, marked as jq marks it, and `stderr`
        // at another, as it is. If nothing is listening, there's nobody to
        // tell.
        let _ = match message.level() {
            Level::Debug => writeln!(errors, r#"["DEBUG:",{said}]"#),
            _ => write!(errors, "{said}"),
        };
    }

    fn flush(&self) {}
}

/// Starts printing what filters say, for as long as the program runs.
pub(crate) fn install() {
    static LOGGER: ToStandardError = ToStandardError;
    // It can only be set once, and once is all it's asked.
    if log::set_logger(&LOGGER).is_ok() {
        log::set_max_level(LevelFilter::Debug);
    }
}
