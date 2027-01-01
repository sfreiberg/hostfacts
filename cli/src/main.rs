//! Prints facts about the machine it runs on.

mod output;
mod query;
mod status;

use std::io::{self, ErrorKind, Write};
use std::process::ExitCode;

use clap::Parser;
use hostfacts::Facts;

use crate::output::Format;
use crate::status::Status;

/// Prints facts about this machine: its system, processors, memory, names,
/// addresses and hardware.
#[derive(Debug, Parser)]
#[command(name = "hostfacts", version, after_help = Status::table())]
struct Arguments {
    /// The format to print the facts in. If it's given more than once, the
    /// last one counts
    #[arg(
        short,
        long,
        value_enum,
        value_name = "FORMAT",
        default_value_t = Format::Yaml,
        overrides_with = "output"
    )]
    output: Format,
    /// Print text a filter picks out as it is, without quotes, for a shell to
    /// take
    #[arg(short, long, requires = "filter")]
    raw_output: bool,
    /// A filter in jq's language that picks facts out, such as `.os.name`
    filter: Option<String>,
}

/// What to print of the facts, and how.
#[derive(Debug, Clone, Copy)]
struct Printing<'a> {
    filter: Option<&'a str>,
    format: Format,
    raw: bool,
}

impl Arguments {
    fn printing(&self) -> Printing<'_> {
        Printing {
            filter: self.filter.as_deref(),
            format: self.output,
            raw: self.raw_output,
        }
    }
}

fn main() -> ExitCode {
    let arguments = Arguments::parse();
    let status = match hostfacts::gather() {
        Ok(facts) => report(
            &facts,
            arguments.printing(),
            &mut io::stdout().lock(),
            &mut io::stderr().lock(),
        ),
        Err(error) => {
            complain(&mut io::stderr().lock(), &error.to_string());
            Status::NothingGathered
        }
    };
    status.into()
}

/// Prints the facts to `output`, or what a filter picks out of them, says what
/// went wrong to `complaints`, and gives the status to exit with.
fn report(
    facts: &Facts,
    printing: Printing<'_>,
    output: &mut impl Write,
    complaints: &mut impl Write,
) -> Status {
    // The facts that could be gathered are still printed.
    for error in &facts.errors {
        complain(complaints, &error.to_string());
    }
    let written = match printing.filter {
        None => output::write(facts, printing.format, output),
        Some(filter) => match query::run(filter, facts) {
            Ok(picked) => output::write_each(&picked, printing.format, printing.raw, output),
            Err(query::Error::Unreadable(why)) => {
                complain(complaints, &format!("the filter can't be read: {why}"));
                return Status::BadArguments;
            }
            Err(query::Error::Failed(why)) => {
                complain(complaints, &format!("the filter failed: {why}"));
                return Status::FilterFailed;
            }
        },
    };
    match written {
        Ok(()) if facts.errors.is_empty() => Status::Complete,
        Ok(()) => Status::SomeFactsMissing,
        // Whatever was reading has gone, as `head` does once it has enough.
        // That's nothing to complain of, but not everything was read.
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Status::ReaderLeft,
        Err(error) => {
            complain(complaints, &format!("writing the facts: {error}"));
            Status::NotWritten
        }
    }
}

/// Says what went wrong. If nothing is listening, there's nobody to tell.
fn complain(complaints: &mut impl Write, problem: &str) {
    let _ = writeln!(complaints, "hostfacts: {problem}");
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;
    use hostfacts::{Error, Fqdn};

    use super::*;

    /// Something that can't be written to, for one reason or another.
    struct Broken(ErrorKind);

    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(self.0.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn facts() -> Facts {
        let mut facts = hostfacts::gather_with(Fqdn::Skip).unwrap();
        facts.errors.clear();
        facts
    }

    /// Every fact, in a format.
    fn everything(format: Format) -> Printing<'static> {
        Printing {
            filter: None,
            format,
            raw: false,
        }
    }

    /// What a filter picks out, as YAML.
    fn picking(filter: &str, raw: bool) -> Printing<'_> {
        Printing {
            filter: Some(filter),
            format: Format::Yaml,
            raw,
        }
    }

    fn text(written: Vec<u8>) -> String {
        String::from_utf8(written).unwrap()
    }

    #[test]
    fn the_arguments_are_declared_consistently() {
        Arguments::command().debug_assert();
    }

    #[test]
    fn the_format_is_yaml_unless_another_is_asked_for() {
        let format = |arguments: &[&str]| Arguments::parse_from(arguments).output;
        assert_eq!(format(&["hostfacts"]), Format::Yaml);
        assert_eq!(format(&["hostfacts", "-o", "yaml"]), Format::Yaml);
        assert_eq!(format(&["hostfacts", "-o", "json"]), Format::Json);
        assert_eq!(format(&["hostfacts", "--output", "json"]), Format::Json);
        assert_eq!(format(&["hostfacts", "--output=json"]), Format::Json);
        assert_eq!(format(&["hostfacts", "-ojson"]), Format::Json);
    }

    #[test]
    fn the_format_asked_for_last_is_the_one_printed() {
        // As when one is set in an alias and another is typed after it.
        let format = |arguments: &[&str]| Arguments::parse_from(arguments).output;
        assert_eq!(
            format(&["hostfacts", "-o", "json", "-o", "yaml"]),
            Format::Yaml
        );
        assert_eq!(
            format(&["hostfacts", "-o", "yaml", "--output", "json"]),
            Format::Json
        );
    }

    #[test]
    fn a_format_it_does_not_have_is_refused() {
        assert!(Arguments::try_parse_from(["hostfacts", "-o", "toml"]).is_err());
        assert!(Arguments::try_parse_from(["hostfacts", "-o"]).is_err());
        // The flags there were before this one.
        assert!(Arguments::try_parse_from(["hostfacts", "--json"]).is_err());
    }

    #[test]
    fn a_filter_is_given_after_the_options_or_before_them() {
        let parsed = |arguments: &[&str]| {
            let arguments = Arguments::parse_from(arguments);
            (arguments.filter, arguments.output, arguments.raw_output)
        };
        assert_eq!(parsed(&["hostfacts"]), (None, Format::Yaml, false));
        let name = Some(".os.name".to_string());
        assert_eq!(
            parsed(&["hostfacts", ".os.name"]),
            (name.clone(), Format::Yaml, false)
        );
        assert_eq!(
            parsed(&["hostfacts", "-o", "json", "-r", ".os.name"]),
            (name.clone(), Format::Json, true)
        );
        assert_eq!(
            parsed(&["hostfacts", ".os.name", "--raw-output"]),
            (name, Format::Yaml, true)
        );
        // Text is only printed as it is when a filter picks it out.
        assert!(Arguments::try_parse_from(["hostfacts", "-r"]).is_err());
        assert!(Arguments::try_parse_from(["hostfacts", ".os", ".kernel"]).is_err());
    }

    #[test]
    fn what_a_filter_picks_out_is_printed_in_place_of_every_fact() {
        let facts = facts();
        let (mut output, mut complaints) = (Vec::new(), Vec::new());
        let status = report(
            &facts,
            picking(".kernel", false),
            &mut output,
            &mut complaints,
        );
        assert_eq!(status, Status::Complete);
        assert_eq!(text(output), format!("{}\n", facts.kernel));
        assert!(complaints.is_empty());

        // Text that YAML would quote is as it is when that's asked for.
        let count = facts.processors.count;
        let (mut quoted, mut raw) = (Vec::new(), Vec::new());
        let filter = ".processors.count | tostring";
        report(&facts, picking(filter, false), &mut quoted, &mut complaints);
        report(&facts, picking(filter, true), &mut raw, &mut complaints);
        assert_eq!(text(quoted), format!("\"{count}\"\n"));
        assert_eq!(text(raw), format!("{count}\n"));
    }

    #[test]
    fn a_filter_that_cannot_be_read_or_fails_prints_nothing_and_says_why() {
        let (mut output, mut complaints) = (Vec::new(), Vec::new());
        let status = report(
            &facts(),
            picking(".os |", false),
            &mut output,
            &mut complaints,
        );
        assert_eq!(status, Status::BadArguments);
        assert!(output.is_empty());
        let complaint = text(std::mem::take(&mut complaints));
        assert!(
            complaint.starts_with("hostfacts: the filter can't be read: "),
            "{complaint}"
        );

        let status = report(
            &facts(),
            picking(".kernel | keys", false),
            &mut output,
            &mut complaints,
        );
        assert_eq!(status, Status::FilterFailed);
        assert!(output.is_empty());
        let complaint = text(complaints);
        assert!(
            complaint.starts_with("hostfacts: the filter failed: "),
            "{complaint}"
        );
    }

    #[test]
    fn facts_that_could_not_be_gathered_are_said_when_filtering_too() {
        let mut facts = facts();
        facts
            .errors
            .push(Error::Interfaces("not today".to_string()));
        let (mut output, mut complaints) = (Vec::new(), Vec::new());
        let status = report(
            &facts,
            picking(".kernel", false),
            &mut output,
            &mut complaints,
        );
        assert_eq!(status, Status::SomeFactsMissing);
        assert!(!output.is_empty() && !complaints.is_empty());
    }

    #[test]
    fn every_fact_gathered_is_printed_with_nothing_to_complain_of() {
        let (mut output, mut complaints) = (Vec::new(), Vec::new());
        let status = report(
            &facts(),
            everything(Format::Yaml),
            &mut output,
            &mut complaints,
        );
        assert_eq!(status, Status::Complete);
        assert!(text(output).starts_with("kernel: "));
        assert!(complaints.is_empty());
    }

    #[test]
    fn facts_that_could_not_be_gathered_are_said_and_the_rest_are_printed() {
        let mut facts = facts();
        facts
            .errors
            .push(Error::Interfaces("not today".to_string()));
        let (mut output, mut complaints) = (Vec::new(), Vec::new());
        let status = report(
            &facts,
            everything(Format::Json),
            &mut output,
            &mut complaints,
        );

        assert_eq!(status, Status::SomeFactsMissing);
        assert_eq!(
            text(complaints),
            "hostfacts: listing the interfaces: not today\n"
        );
        // What's printed is only the facts.
        let printed: serde_json::Value = serde_json::from_str(&text(output)).unwrap();
        assert!(printed["kernel"].is_string());
    }

    #[test]
    fn a_reader_that_has_gone_is_not_complained_of_but_is_not_success() {
        let mut complaints = Vec::new();
        let mut gone = Broken(ErrorKind::BrokenPipe);
        let status = report(
            &facts(),
            everything(Format::Yaml),
            &mut gone,
            &mut complaints,
        );
        assert_eq!(status, Status::ReaderLeft);
        assert!(complaints.is_empty());
    }

    #[test]
    fn facts_that_cannot_be_written_are_not_facts_that_could_not_be_gathered() {
        let mut complaints = Vec::new();
        let mut full = Broken(ErrorKind::StorageFull);
        let status = report(
            &facts(),
            everything(Format::Yaml),
            &mut full,
            &mut complaints,
        );
        assert_eq!(status, Status::NotWritten);
        let complaint = text(complaints);
        assert!(
            complaint.starts_with("hostfacts: writing the facts: "),
            "{complaint}"
        );
    }

    #[test]
    fn a_complaint_nobody_can_hear_does_not_stop_the_facts() {
        let mut facts = facts();
        facts
            .errors
            .push(Error::Interfaces("not today".to_string()));
        let mut output = Vec::new();
        let mut deaf = Broken(ErrorKind::BrokenPipe);
        let status = report(&facts, everything(Format::Yaml), &mut output, &mut deaf);
        assert_eq!(status, Status::SomeFactsMissing);
        assert!(!output.is_empty());
    }
}
