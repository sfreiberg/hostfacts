//! Prints facts about the machine it runs on.

mod output;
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
}

fn main() -> ExitCode {
    let arguments = Arguments::parse();
    let status = match hostfacts::gather() {
        Ok(facts) => report(
            &facts,
            arguments.output,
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

/// Prints the facts to `output`, says what went wrong to `complaints`, and
/// gives the status to exit with.
fn report(
    facts: &Facts,
    format: Format,
    output: &mut impl Write,
    complaints: &mut impl Write,
) -> Status {
    // The facts that could be gathered are still printed.
    for error in &facts.errors {
        complain(complaints, &error.to_string());
    }
    match output::write(facts, format, output) {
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
    fn every_fact_gathered_is_printed_with_nothing_to_complain_of() {
        let (mut output, mut complaints) = (Vec::new(), Vec::new());
        let status = report(&facts(), Format::Yaml, &mut output, &mut complaints);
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
        let status = report(&facts, Format::Json, &mut output, &mut complaints);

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
        let status = report(&facts(), Format::Yaml, &mut gone, &mut complaints);
        assert_eq!(status, Status::ReaderLeft);
        assert!(complaints.is_empty());
    }

    #[test]
    fn facts_that_cannot_be_written_are_not_facts_that_could_not_be_gathered() {
        let mut complaints = Vec::new();
        let mut full = Broken(ErrorKind::StorageFull);
        let status = report(&facts(), Format::Yaml, &mut full, &mut complaints);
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
        let status = report(&facts, Format::Yaml, &mut output, &mut deaf);
        assert_eq!(status, Status::SomeFactsMissing);
        assert!(!output.is_empty());
    }
}
