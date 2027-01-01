//! Prints facts about the machine it runs on.

mod output;
mod query;
mod status;
mod version;

use std::io::{self, BufWriter, ErrorKind, IsTerminal, Write};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use hostfacts::Facts;
use serde::Serialize;
use serde_json::Value;

use crate::output::Format;
use crate::query::Filter;
use crate::status::Status;
use crate::version::BuildInfo;

/// Prints facts about this machine: its system, processors, memory, names,
/// addresses and hardware.
#[derive(Debug, Parser)]
#[command(
    name = "hostfacts",
    version,
    propagate_version = true,
    after_help = Status::table()
)]
struct Arguments {
    /// The format to print in. If it's given more than once, the last one
    /// counts
    #[arg(
        short,
        long,
        global = true,
        value_enum,
        value_name = "FORMAT",
        default_value_t = Format::Yaml,
        overrides_with = "output"
    )]
    output: Format,
    /// A filter in jq's language that picks out part of what's printed, such
    /// as `.os.name`. If it's given more than once, the last one counts
    #[arg(
        short,
        long,
        global = true,
        value_name = "FILTER",
        allow_hyphen_values = true,
        overrides_with = "query"
    )]
    query: Option<String>,
    /// Print text a filter picks out as it is, without quotes, a line each,
    /// for a shell to take
    #[arg(short, long, global = true, overrides_with = "raw_output")]
    raw_output: bool,
    /// Exit with a status that says so if the last thing a filter picks out
    /// is null or false, or it picks out nothing, for a shell to test
    #[arg(short, long, global = true, overrides_with = "exit_status")]
    exit_status: bool,
    /// How deep the lists and objects a filter picks out may be, one in
    /// another
    #[arg(
        long,
        global = true,
        value_name = "DEPTH",
        default_value_t = query::USUAL_DEPTH,
        value_parser = clap::value_parser!(u16).range(..=i64::from(query::MOST_DEPTH)),
        overrides_with = "max_depth"
    )]
    max_depth: u16,
    /// What to print, which is the facts unless something else is asked for.
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Subcommand)]
enum Command {
    /// Print the version, the commit it was built from, the Rust compiler that
    /// built it, and when
    #[command(after_help = Status::table())]
    Version,
}

fn main() -> ExitCode {
    let arguments = Arguments::parse();
    query::hear_filters();
    let output = Output {
        watched: io::stdout().is_terminal(),
        to: &mut io::stdout(),
    };
    run(&arguments, hostfacts::gather, output, &mut io::stderr()).into()
}

/// Where what's asked for is printed.
struct Output<'a, W> {
    to: &'a mut W,
    /// Whether somebody is watching it, at a terminal, and so sees each thing
    /// a filter picks out as it's picked.
    watched: bool,
}

/// Does what the arguments ask, printing to `output` and saying what went
/// wrong to `complaints`, and gives the status to exit with. `gather` is how
/// the facts are come by.
fn run(
    arguments: &Arguments,
    gather: impl FnOnce() -> Result<Facts, hostfacts::Error>,
    output: Output<'_, impl Write>,
    complaints: &mut impl Write,
) -> Status {
    // These are checked here and not as the arguments are read, where one
    // given before `version` and the other after it would be taken apart.
    if arguments.query.is_none() && (arguments.raw_output || arguments.exit_status) {
        let problem = "`--raw-output` and `--exit-status` are about what a filter picks out, \
                       and need one given with `--query`";
        complain(complaints, problem);
        return Status::BadArguments;
    }
    // A filter that can't be read is refused before anything else is done, as
    // any other argument would be.
    let filter = match arguments.query.as_deref().map(Filter::compile).transpose() {
        Ok(filter) => filter,
        Err(unreadable) => {
            complain(complaints, &unreadable.to_string());
            return unreadable.status();
        }
    };
    let showing = Showing {
        filter: filter.as_ref(),
        format: arguments.output,
        raw: arguments.raw_output,
        judged: arguments.exit_status,
        depth: arguments.max_depth,
    };
    if arguments.command == Some(Command::Version) {
        return show(&BuildInfo::current(), showing, output, complaints);
    }
    let facts = match gather() {
        Ok(facts) => facts,
        Err(error) => {
            complain(complaints, &error.to_string());
            return Status::NothingGathered;
        }
    };
    // The facts that could be gathered are still shown.
    for error in &facts.errors {
        complain(complaints, &error.to_string());
    }
    match show(&facts, showing, output, complaints) {
        Status::Complete if !facts.errors.is_empty() => Status::SomeFactsMissing,
        status => status,
    }
}

/// How to show something: all of it or what a filter picks out, and in what
/// format.
#[derive(Clone, Copy)]
struct Showing<'a> {
    filter: Option<&'a Filter>,
    format: Format,
    /// Whether text a filter picks out is printed as it is.
    raw: bool,
    /// Whether the status says if a filter picked out nothing to speak of.
    judged: bool,
    /// How deep the lists and objects a filter picks out may be.
    depth: u16,
}

/// Prints something to `output`, or what a filter picks out of it, and gives
/// the status to exit with.
fn show(
    shown: &impl Serialize,
    showing: Showing<'_>,
    output: Output<'_, impl Write>,
    complaints: &mut impl Write,
) -> Status {
    match showing.filter {
        Some(filter) => {
            let results = filter.run(shown, showing.depth);
            show_picked(results, showing, output, complaints)
        }
        None => status_of(output::write(shown, showing.format, output.to), complaints),
    }
}

/// Prints each thing a filter picked out as it's picked, so that a reader who
/// has enough can stop a filter that has no end.
fn show_picked(
    results: impl Iterator<Item = Result<Value, query::Error>>,
    showing: Showing<'_>,
    output: Output<'_, impl Write>,
    complaints: &mut impl Write,
) -> Status {
    // Somebody watching sees each at once. Otherwise they're gathered up and
    // sent on when there's enough of them, and not in a piece for each.
    let mut buffered = BufWriter::new(output.to);
    // Whether the last thing picked out was something, as `jq` has it.
    let mut something = false;
    for (place, result) in results.enumerate() {
        let value = match result {
            Ok(value) => value,
            Err(failed) => {
                // What was picked out before the failure stays printed, as
                // with `jq`, and is sent on before the failure is said.
                let sent = status_of(buffered.flush(), complaints);
                complain(complaints, &failed.to_string());
                return if sent == Status::Complete {
                    failed.status()
                } else {
                    sent
                };
            }
        };
        let mut written =
            output::write_picked(&value, place, showing.format, showing.raw, &mut buffered);
        if output.watched {
            written = written.and_then(|()| buffered.flush());
        }
        if written.is_err() {
            return status_of(written, complaints);
        }
        something = !matches!(value, Value::Null | Value::Bool(false));
    }
    match status_of(buffered.flush(), complaints) {
        Status::Complete if showing.judged && !something => Status::NothingPicked,
        status => status,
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

    /// This host's facts, all gathered.
    fn facts() -> Facts {
        let mut facts = hostfacts::gather_with(Fqdn::Skip).unwrap();
        facts.errors.clear();
        facts
    }

    /// This host's facts, with one thing that couldn't be gathered.
    fn facts_in_part() -> Facts {
        let mut facts = facts();
        facts
            .errors
            .push(Error::Interfaces("not today".to_string()));
        facts
    }

    /// Somewhere to print that nobody is watching, as when it's piped on.
    fn unwatched<W>(to: &mut W) -> Output<'_, W> {
        Output { to, watched: false }
    }

    fn text(written: Vec<u8>) -> String {
        String::from_utf8(written).unwrap()
    }

    /// How the command goes with these arguments and these facts: its status,
    /// what it prints and what it complains of.
    fn ran(arguments: &[&str], facts: Facts) -> (Status, String, String) {
        let arguments = Arguments::parse_from([&["hostfacts"], arguments].concat());
        let (mut output, mut complaints) = (Vec::new(), Vec::new());
        let status = run(
            &arguments,
            || Ok(facts),
            unwatched(&mut output),
            &mut complaints,
        );
        (status, text(output), text(complaints))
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
    fn an_option_given_again_counts_the_last_time() {
        // As when one is set in an alias and another is typed after it.
        let parsed = |arguments: &[&str]| {
            let arguments = Arguments::parse_from(arguments);
            (arguments.output, arguments.raw_output)
        };
        assert_eq!(
            parsed(&["hostfacts", "-o", "json", "-o", "yaml"]).0,
            Format::Yaml
        );
        assert_eq!(
            parsed(&["hostfacts", "-o", "yaml", "--output", "json"]).0,
            Format::Json
        );
        assert!(parsed(&["hostfacts", "-q", ".", "-r", "-r"]).1);
        let twice = Arguments::parse_from(["hostfacts", "-q", ".os", "-q", ".kernel"]);
        assert_eq!(twice.query.as_deref(), Some(".kernel"));
    }

    #[test]
    fn a_format_it_does_not_have_is_refused() {
        assert!(Arguments::try_parse_from(["hostfacts", "-o", "toml"]).is_err());
        assert!(Arguments::try_parse_from(["hostfacts", "-o"]).is_err());
        // The flags there were before this one.
        assert!(Arguments::try_parse_from(["hostfacts", "--json"]).is_err());
    }

    #[test]
    fn the_version_is_asked_for_by_name_in_either_format() {
        let parsed = |arguments: &[&str]| {
            let arguments = Arguments::parse_from(arguments);
            (arguments.command, arguments.output)
        };
        assert_eq!(parsed(&["hostfacts"]), (None, Format::Yaml));
        assert_eq!(
            parsed(&["hostfacts", "version"]),
            (Some(Command::Version), Format::Yaml)
        );
        // The format can be given before it or after.
        let json = (Some(Command::Version), Format::Json);
        assert_eq!(parsed(&["hostfacts", "version", "-o", "json"]), json);
        assert_eq!(parsed(&["hostfacts", "-o", "json", "version"]), json);
        // A word that isn't a subcommand is refused, and so is a filter that
        // isn't given as one.
        assert!(Arguments::try_parse_from(["hostfacts", "no-such-command"]).is_err());
        assert!(Arguments::try_parse_from(["hostfacts", ".os.name"]).is_err());
    }

    #[test]
    fn the_subcommand_says_the_version_and_the_statuses_too() {
        use clap::error::ErrorKind::{DisplayHelp, DisplayVersion};

        let asked = |arguments: &[&str]| Arguments::try_parse_from(arguments).unwrap_err();
        assert_eq!(
            asked(&["hostfacts", "version", "--version"]).kind(),
            DisplayVersion
        );
        assert_eq!(
            asked(&["hostfacts", "version", "-V"]).kind(),
            DisplayVersion
        );
        let help = asked(&["hostfacts", "version", "--help"]);
        assert_eq!(help.kind(), DisplayHelp);
        assert!(help.to_string().contains("Exit status:"), "{help}");
    }

    #[test]
    fn a_filter_is_given_with_its_own_option() {
        let parsed = |arguments: &[&str]| {
            let arguments = Arguments::parse_from(arguments);
            (arguments.query, arguments.output, arguments.raw_output)
        };
        assert_eq!(parsed(&["hostfacts"]), (None, Format::Yaml, false));
        let name = Some(".os.name".to_string());
        assert_eq!(
            parsed(&["hostfacts", "-q", ".os.name"]),
            (name.clone(), Format::Yaml, false)
        );
        assert_eq!(
            parsed(&["hostfacts", "--query=.os.name", "-o", "json", "-r"]),
            (name.clone(), Format::Json, true)
        );
        assert_eq!(
            parsed(&["hostfacts", "--raw-output", "--query", ".os.name"]),
            (name, Format::Yaml, true)
        );
        assert!(Arguments::try_parse_from(["hostfacts", "-q"]).is_err());
        // One that starts with a dash is still the filter.
        let negative = Arguments::parse_from(["hostfacts", "-q", "-(.processors.count)"]);
        assert_eq!(negative.query.as_deref(), Some("-(.processors.count)"));
        assert_eq!(
            Arguments::parse_from(["hostfacts", "-q", "-1"])
                .query
                .as_deref(),
            Some("-1")
        );
    }

    #[test]
    fn every_fact_gathered_is_printed_with_nothing_to_complain_of() {
        let (status, printed, complaints) = ran(&[], facts());
        assert_eq!(status, Status::Complete);
        assert!(printed.starts_with("kernel: "), "{printed}");
        assert_eq!(complaints, "");
    }

    #[test]
    fn facts_that_could_not_be_gathered_are_said_and_the_rest_are_printed() {
        let (status, printed, complaints) = ran(&["-o", "json"], facts_in_part());
        assert_eq!(status, Status::SomeFactsMissing);
        assert_eq!(complaints, "hostfacts: listing the interfaces: not today\n");
        // What's printed is only the facts.
        let printed: serde_json::Value = serde_json::from_str(&printed).unwrap();
        assert!(printed["kernel"].is_string());

        // The same when a filter picks from them.
        let (status, printed, complaints) = ran(&["-q", ".kernel"], facts_in_part());
        assert_eq!(status, Status::SomeFactsMissing);
        assert!(!printed.is_empty() && !complaints.is_empty());
    }

    #[test]
    fn no_facts_at_all_is_said_and_nothing_is_printed() {
        let arguments = Arguments::parse_from(["hostfacts"]);
        let nothing = || Err(Error::System("not today".to_string()));
        let (mut output, mut complaints) = (Vec::new(), Vec::new());
        let status = run(&arguments, nothing, unwatched(&mut output), &mut complaints);
        assert_eq!(status, Status::NothingGathered);
        assert!(output.is_empty());
        assert_eq!(text(complaints), "hostfacts: gathering facts: not today\n");
    }

    #[test]
    fn what_a_filter_picks_out_is_printed_in_place_of_every_fact() {
        let facts = facts();
        let kernel = facts.kernel;
        let count = facts.processors.count;

        let (status, printed, complaints) = ran(&["-q", ".kernel"], facts.clone());
        assert_eq!(status, Status::Complete);
        assert_eq!(printed, format!("{kernel}\n"));
        assert_eq!(complaints, "");

        // Text that YAML would quote is as it is when that's asked for.
        let filter = ".processors.count | tostring";
        let quoted = ran(&["-q", filter], facts.clone()).1;
        let raw = ran(&["-q", filter, "-r"], facts.clone()).1;
        assert_eq!(quoted, format!("\"{count}\"\n"));
        assert_eq!(raw, format!("{count}\n"));

        // Many things come one after another.
        let several = ran(&["-q", ".kernel, .processors.count", "-o", "json"], facts).1;
        assert_eq!(several, format!("\"{kernel}\"\n{count}\n"));
    }

    #[test]
    fn a_filter_that_cannot_be_read_is_refused_before_any_facts_are_gathered() {
        let arguments = Arguments::parse_from(["hostfacts", "-q", ".os |"]);
        let (mut output, mut complaints) = (Vec::new(), Vec::new());
        let never = || -> Result<Facts, Error> { panic!("the facts were gathered") };
        let status = run(&arguments, never, unwatched(&mut output), &mut complaints);

        assert_eq!(status, Status::BadArguments);
        assert!(output.is_empty());
        let complaint = text(complaints);
        assert!(
            complaint.starts_with("hostfacts: the filter can't be read: "),
            "{complaint}"
        );
    }

    #[test]
    fn a_filter_that_fails_keeps_what_it_printed_and_says_why() {
        let facts = facts();
        let kernel = facts.kernel;
        let (status, printed, complaints) =
            ran(&["-q", r#".kernel, error("not today"), .os"#], facts);
        assert_eq!(status, Status::FilterFailed);
        assert_eq!(printed, format!("{kernel}\n"));
        assert_eq!(complaints, "hostfacts: the filter failed: not today\n");

        let (status, printed, _) = ran(&["-q", ".kernel | keys"], self::facts());
        assert_eq!(status, Status::FilterFailed);
        assert_eq!(printed, "");
    }

    #[test]
    fn what_is_about_a_filter_is_refused_without_one() {
        for arguments in [&["-r"][..], &["-e"], &["version", "--raw-output"]] {
            let (status, printed, complaints) = ran(arguments, facts());
            assert_eq!(status, Status::BadArguments, "{arguments:?}");
            assert_eq!(printed, "");
            assert!(
                complaints.contains("need one given with `--query`"),
                "{complaints}"
            );
        }
    }

    #[test]
    fn the_status_can_say_whether_a_filter_picked_out_anything() {
        let status = |arguments: &[&str]| ran(arguments, facts()).0;
        assert_eq!(status(&["-e", "-q", ".kernel"]), Status::Complete);
        assert_eq!(status(&["-e", "-q", ".os.codename"]), Status::NothingPicked);
        assert_eq!(
            status(&["--exit-status", "-q", "false"]),
            Status::NothingPicked
        );
        assert_eq!(status(&["-e", "-q", "empty"]), Status::NothingPicked);
        // The last thing is the one that counts.
        assert_eq!(status(&["-e", "-q", "null, 1"]), Status::Complete);
        assert_eq!(status(&["-e", "-q", "1, null"]), Status::NothingPicked);
        assert_eq!(
            status(&["version", "-q", ".nothing", "-e"]),
            Status::NothingPicked
        );
        // It's only said when it's asked.
        assert_eq!(status(&["-q", ".os.codename"]), Status::Complete);
        // A filter that fails has failed, whatever it picked out.
        assert_eq!(
            status(&["-e", "-q", "null, error(1)"]),
            Status::FilterFailed
        );
    }

    #[test]
    fn how_deep_a_filter_may_pick_out_can_be_asked_for() {
        let nested = "reduce range(25) as $i (1; [.]) | tojson | length";
        let deep = "reduce range(25) as $i (1; [.])";
        assert_eq!(ran(&["-q", nested], facts()).0, Status::Complete);
        let (status, printed, complaints) = ran(&["-q", deep], facts());
        assert_eq!(status, Status::FilterFailed);
        assert_eq!(printed, "");
        assert!(complaints.contains("`--max-depth`"), "{complaints}");
        assert_eq!(
            ran(&["--max-depth", "25", "-q", deep], facts()).0,
            Status::Complete
        );
        assert_eq!(
            ran(&["-q", deep, "--max-depth=24"], facts()).0,
            Status::FilterFailed
        );
        // Only so deep can be asked for.
        assert!(Arguments::try_parse_from(["hostfacts", "--max-depth", "100"]).is_ok());
        assert!(Arguments::try_parse_from(["hostfacts", "--max-depth", "101"]).is_err());
        assert!(Arguments::try_parse_from(["hostfacts", "--max-depth", "-1"]).is_err());
    }

    #[test]
    fn somebody_watching_sees_each_thing_as_it_is_picked_out() {
        /// Counts how often what's written is sent on.
        #[derive(Default)]
        struct Counting {
            written: Vec<u8>,
            sent: usize,
        }

        impl Write for Counting {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.written.write(bytes)
            }

            fn flush(&mut self) -> io::Result<()> {
                self.sent += 1;
                Ok(())
            }
        }

        let sent = |watched: bool| {
            let arguments = Arguments::parse_from(["hostfacts", "-q", "1, 2, 3"]);
            let mut counting = Counting::default();
            let output = Output {
                to: &mut counting,
                watched,
            };
            let status = run(&arguments, || Ok(facts()), output, &mut Vec::new());
            assert_eq!(status, Status::Complete);
            assert_eq!(text(counting.written), "1\n---\n2\n---\n3\n");
            counting.sent
        };
        assert_eq!(sent(false), 1);
        // Once for each, and once at the end.
        assert_eq!(sent(true), 4);
    }

    #[test]
    fn a_filter_picks_from_the_version_as_it_does_from_the_facts() {
        let version = env!("CARGO_PKG_VERSION");
        // Before the subcommand, after it, or some of each.
        for arguments in [
            ["version", "-q", ".version", "-r"],
            ["-r", "-q", ".version", "version"],
            ["-q", ".version", "version", "-r"],
            ["-r", "version", "-q", ".version"],
        ] {
            let (status, printed, complaints) = ran(&arguments, facts());
            assert_eq!(status, Status::Complete);
            assert_eq!(printed, format!("{version}\n"));
            assert_eq!(complaints, "");
        }
        // One that can't be read is refused there too.
        let (status, printed, _) = ran(&["-q", ".version |", "version"], facts());
        assert_eq!(status, Status::BadArguments);
        assert_eq!(printed, "");
    }

    #[test]
    fn a_filter_with_no_end_stops_when_its_reader_has_gone() {
        // It would end, but not soon, so a filter that isn't stopped is noticed.
        let arguments =
            Arguments::parse_from(["hostfacts", "-q", "limit(100000000; repeat(.kernel))"]);
        let mut complaints = Vec::new();
        let mut gone = Broken(ErrorKind::BrokenPipe);
        let status = run(
            &arguments,
            || Ok(facts()),
            unwatched(&mut gone),
            &mut complaints,
        );
        assert_eq!(status, Status::ReaderLeft);
        assert!(complaints.is_empty());
    }

    #[test]
    fn the_version_is_printed_as_the_facts_are() {
        let build = BuildInfo::current();
        let arguments = Arguments::parse_from(["hostfacts", "version", "-o", "json"]);
        let (mut output, mut complaints) = (Vec::new(), Vec::new());
        let never = || -> Result<Facts, Error> { panic!("the facts were gathered") };
        let status = run(&arguments, never, unwatched(&mut output), &mut complaints);

        assert_eq!(status, Status::Complete);
        let printed: serde_json::Value = serde_json::from_str(&text(output)).unwrap();
        assert_eq!(printed["version"], build.version);
        assert_eq!(printed["rustc"].as_str(), build.rustc);
        assert!(complaints.is_empty());
    }

    #[test]
    fn a_reader_that_has_gone_is_not_complained_of_but_is_not_success() {
        let arguments = Arguments::parse_from(["hostfacts"]);
        let mut complaints = Vec::new();
        let mut gone = Broken(ErrorKind::BrokenPipe);
        let status = run(
            &arguments,
            || Ok(facts()),
            unwatched(&mut gone),
            &mut complaints,
        );
        assert_eq!(status, Status::ReaderLeft);
        assert!(complaints.is_empty());
    }

    #[test]
    fn facts_that_cannot_be_written_are_not_facts_that_could_not_be_gathered() {
        for arguments in [&["hostfacts"][..], &["hostfacts", "-q", ".kernel"]] {
            let arguments = Arguments::parse_from(arguments);
            let mut complaints = Vec::new();
            let mut full = Broken(ErrorKind::StorageFull);
            let status = run(
                &arguments,
                || Ok(facts()),
                unwatched(&mut full),
                &mut complaints,
            );
            assert_eq!(status, Status::NotWritten);
            let complaint = text(complaints);
            assert!(
                complaint.starts_with("hostfacts: writing it out: "),
                "{complaint}"
            );
        }
    }

    #[test]
    fn a_complaint_nobody_can_hear_does_not_stop_the_facts() {
        let arguments = Arguments::parse_from(["hostfacts"]);
        let mut output = Vec::new();
        let mut deaf = Broken(ErrorKind::BrokenPipe);
        let status = run(
            &arguments,
            || Ok(facts_in_part()),
            unwatched(&mut output),
            &mut deaf,
        );
        assert_eq!(status, Status::SomeFactsMissing);
        assert!(!output.is_empty());
    }
}
