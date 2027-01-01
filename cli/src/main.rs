//! Prints facts about the machine it runs on.

mod readable;

use std::error::Error;
use std::io::{ErrorKind, Write};
use std::process::ExitCode;

use clap::Parser;

/// Prints facts about this machine: its system, processors, memory, names,
/// addresses and hardware.
#[derive(Debug, Parser)]
#[command(name = "hostfacts", version, about)]
struct Arguments {
    /// Print the facts as JSON, for a program to read
    #[arg(long)]
    json: bool,
}

fn main() -> ExitCode {
    let arguments = Arguments::parse();
    match run(&arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("hostfacts: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(arguments: &Arguments) -> Result<(), Box<dyn Error>> {
    let facts = hostfacts::gather()?;
    // The facts that could be gathered are still printed.
    for error in &facts.errors {
        eprintln!("hostfacts: {error}");
    }
    let facts = serde_json::to_value(&facts)?;
    let printed = if arguments.json {
        serde_json::to_string_pretty(&facts)? + "\n"
    } else {
        readable::facts(&facts)
    };
    print(&printed)
}

/// Writes to standard output. Whatever was reading it may stop early, as
/// `head` does, which is no failure.
fn print(text: &str) -> Result<(), Box<dyn Error>> {
    match std::io::stdout().lock().write_all(text.as_bytes()) {
        Err(error) if error.kind() != ErrorKind::BrokenPipe => Err(error.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn the_arguments_are_declared_consistently() {
        Arguments::command().debug_assert();
    }
}
