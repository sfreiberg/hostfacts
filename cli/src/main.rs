//! Prints facts about the machine it runs on.

mod output;

use std::error::Error;
use std::io::{self, ErrorKind, Write};
use std::process::ExitCode;

use clap::Parser;
use hostfacts::Facts;

use crate::output::Format;

/// The exit status when some facts couldn't be gathered and the rest were
/// printed. Nothing at all is 1, and arguments that make no sense are 2.
const SOME_FACTS_MISSING: u8 = 3;

/// Prints facts about this machine: its system, processors, memory, names,
/// addresses and hardware.
#[derive(Debug, Parser)]
#[command(
    name = "hostfacts",
    version,
    after_help = "Exit status:\n  0  every fact was gathered\n  1  no facts could be gathered\n  3  some facts couldn't be gathered, and the rest were printed"
)]
struct Arguments {
    /// Print the facts as YAML, which is what's printed if nothing is asked for
    #[arg(long, conflicts_with = "json")]
    yaml: bool,
    /// Print the facts as JSON
    #[arg(long)]
    json: bool,
}

impl Arguments {
    fn format(&self) -> Format {
        if self.json {
            Format::Json
        } else {
            Format::Yaml
        }
    }
}

fn main() -> ExitCode {
    let arguments = Arguments::parse();
    match run(&arguments) {
        Ok(status) => ExitCode::from(status),
        Err(error) => {
            complain(&error.to_string());
            ExitCode::FAILURE
        }
    }
}

/// Gathers the facts and prints them, and gives the status to exit with.
fn run(arguments: &Arguments) -> Result<u8, Box<dyn Error>> {
    let facts = hostfacts::gather()?;
    // The facts that could be gathered are still printed.
    for error in &facts.errors {
        complain(&error.to_string());
    }
    let printed = output::write(&facts, arguments.format(), &mut io::stdout().lock());
    // Whatever was reading may stop early, as `head` does, which is no failure.
    match printed {
        Err(error) if error.kind() != ErrorKind::BrokenPipe => return Err(error.into()),
        _ => {}
    }
    Ok(status(&facts))
}

/// The status to exit with once the facts are printed, so a script can tell a
/// host that says less from one that couldn't be asked.
fn status(facts: &Facts) -> u8 {
    if facts.errors.is_empty() {
        0
    } else {
        SOME_FACTS_MISSING
    }
}

/// Says what went wrong. If nothing is listening, there's nobody to tell.
fn complain(problem: &str) {
    let _ = writeln!(io::stderr().lock(), "hostfacts: {problem}");
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn the_arguments_are_declared_consistently() {
        Arguments::command().debug_assert();
    }

    #[test]
    fn yaml_is_printed_unless_json_is_asked_for() {
        let format = |arguments: &[&str]| Arguments::parse_from(arguments).format();
        assert_eq!(format(&["hostfacts"]), Format::Yaml);
        assert_eq!(format(&["hostfacts", "--yaml"]), Format::Yaml);
        assert_eq!(format(&["hostfacts", "--json"]), Format::Json);
        // Asking for both is asking for neither.
        assert!(Arguments::try_parse_from(["hostfacts", "--yaml", "--json"]).is_err());
    }

    #[test]
    fn the_status_says_whether_every_fact_was_gathered() {
        let mut facts = hostfacts::gather_with(hostfacts::Fqdn::Skip).unwrap();
        facts.errors.clear();
        assert_eq!(status(&facts), 0);

        facts
            .errors
            .push(hostfacts::Error::Interfaces("not today".to_string()));
        assert_eq!(status(&facts), SOME_FACTS_MISSING);
        // Not the status of a failure, nor of arguments that make no sense.
        assert!(![0, 1, 2].contains(&SOME_FACTS_MISSING));
    }
}
