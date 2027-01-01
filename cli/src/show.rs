//! Shows what's asked for: all of something, or what a filter picks out of it.

use std::io::{self, ErrorKind, Write};

use serde::Serialize;
use serde_json::Value;

use crate::output::{self, Format, Output, PickedWriter};
use crate::query::{self, Filter};
use crate::status::Status;

/// How to show something: in what format, and all of it or what a filter
/// picks out.
pub(crate) struct Showing {
    pub(crate) format: Format,
    pub(crate) picking: Option<Picking>,
}

/// How a filter picks out what's shown.
pub(crate) struct Picking {
    pub(crate) filter: Filter,
    /// Whether text it picks out is printed as it is.
    pub(crate) raw: bool,
    /// Whether the status says if the last thing it picked out was null or
    /// false, or there was nothing.
    pub(crate) exit_status: bool,
    /// How deep the lists and objects it picks out may be.
    pub(crate) max_depth: u16,
}

/// Prints something to `output`, or what a filter picks out of it, and gives
/// the status to exit with.
pub(crate) fn show(
    shown: &impl Serialize,
    showing: &Showing,
    output: Output<'_, impl Write>,
    complaints: &mut impl Write,
) -> Status {
    let Some(picking) = &showing.picking else {
        return status_of(output::write(shown, showing.format, output.to), complaints);
    };
    match picking.filter.run(shown, picking.max_depth) {
        Ok(results) => {
            let writer = PickedWriter::new(output, showing.format, picking.raw);
            show_picked(results, writer, picking.exit_status, complaints)
        }
        Err(failed) => {
            complain(complaints, &failed.to_string());
            failed.status()
        }
    }
}

/// Prints each thing a filter picked out as it's picked, so that a reader who
/// has enough can stop a filter that has no end.
fn show_picked(
    results: impl Iterator<Item = Result<Value, query::Error>>,
    mut writer: PickedWriter<'_, impl Write>,
    exit_status: bool,
    complaints: &mut impl Write,
) -> Status {
    // As `jq` has it, what counts is the last thing picked out.
    let mut last_was_truthy = false;
    let mut failure = None;
    for result in results {
        match result {
            Ok(value) => {
                if let Err(error) = writer.write(&value) {
                    return status_of(Err(error), complaints);
                }
                last_was_truthy = !matches!(value, Value::Null | Value::Bool(false));
            }
            // Nothing comes after a failure.
            Err(failed) => failure = Some(failed),
        }
    }
    // What was picked out before a failure stays printed, as with `jq`, and
    // is sent on before the failure is said.
    let sent = status_of(writer.finish(), complaints);
    let ended = match failure {
        Some(failed) => {
            complain(complaints, &failed.to_string());
            failed.status()
        }
        None if exit_status && !last_was_truthy => Status::NothingPicked,
        None => Status::Complete,
    };
    if sent == Status::Complete {
        ended
    } else {
        sent
    }
}

/// The status for how writing something out went.
fn status_of(written: io::Result<()>, complaints: &mut impl Write) -> Status {
    match written {
        Ok(()) => Status::Complete,
        // Whatever was reading has gone, as `head` does once it has enough.
        // That's nothing to complain of, but not everything was read.
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Status::ReaderLeft,
        Err(error) => {
            complain(complaints, &format!("writing it out: {error}"));
            Status::NotWritten
        }
    }
}

/// Says what went wrong. If nothing is listening, there's nobody to tell.
pub(crate) fn complain(complaints: &mut impl Write, problem: &str) {
    let _ = writeln!(complaints, "hostfacts: {problem}");
}
