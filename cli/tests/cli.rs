//! Runs the program as someone at a shell would.

use std::process::{Command, Output};

fn hostfacts(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hostfacts"))
        .args(arguments)
        .output()
        .unwrap()
}

fn printed(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

#[test]
fn the_facts_are_printed_as_yaml_unless_something_else_is_asked_for() {
    for arguments in [&[][..], &["-o", "yaml"], &["--output", "yaml"]] {
        let output = hostfacts(arguments);
        assert!(output.status.success());
        let printed = printed(&output);
        // The kernel comes first, as it does among the facts.
        let first = printed.lines().next().unwrap();
        assert!(first.starts_with("kernel: "), "{first}");
        assert!(printed.lines().any(|line| line == "os:"), "{printed}");
        assert!(printed.ends_with('\n'));
    }
}

#[test]
fn the_facts_are_printed_as_json_when_asked() {
    let output = hostfacts(&["-o", "json"]);
    assert!(output.status.success());
    let facts: serde_json::Value = serde_json::from_str(&printed(&output)).unwrap();
    assert!(facts["kernel"].is_string());
    assert!(facts["processors"]["count"].is_u64());
    assert!(facts["networking"].is_object());
}

/// This host's kernel, as the facts have it.
fn kernel() -> String {
    let facts: serde_json::Value =
        serde_json::from_str(&printed(&hostfacts(&["-o", "json"]))).unwrap();
    facts["kernel"].as_str().unwrap().to_string()
}

#[test]
fn both_formats_say_the_same_kernel() {
    let yaml = printed(&hostfacts(&[]));
    assert_eq!(
        yaml.lines().next(),
        Some(format!("kernel: {}", kernel()).as_str())
    );
}

#[test]
fn the_format_asked_for_last_is_the_one_printed() {
    let json = printed(&hostfacts(&["-o", "yaml", "--output", "json"]));
    assert!(json.starts_with('{'), "{json}");
    let yaml = printed(&hostfacts(&["-o", "json", "-o", "yaml"]));
    assert!(yaml.starts_with("kernel: "), "{yaml}");
}

#[test]
fn a_format_it_does_not_have_is_refused_with_the_ones_it_has() {
    let output = hostfacts(&["-o", "toml"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let complaint = String::from_utf8_lossy(&output.stderr);
    assert!(
        complaint.contains("yaml") && complaint.contains("json"),
        "{complaint}"
    );
}

#[test]
fn a_reader_that_stops_early_is_no_complaint_but_is_not_success() {
    use std::io::Read;
    use std::process::Stdio;

    // A pipe whose reading end is closed before the program starts, so there's
    // never a moment when it could write.
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let mut running = Command::new(env!("CARGO_BIN_EXE_hostfacts"))
        .stdout(writer)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let status = running.wait().unwrap();
    let mut complaints = String::new();
    let mut said = running.stderr.take().unwrap();
    said.read_to_string(&mut complaints).unwrap();

    assert_eq!(status.code(), Some(141));
    assert_eq!(complaints, "");
}

#[test]
fn a_filter_picks_facts_out() {
    let kernel = kernel();
    let output = hostfacts(&["-q", ".kernel"]);
    assert!(output.status.success());
    assert_eq!(printed(&output), format!("{kernel}\n"));

    // More than one thing, in the other format, with text as it is. Giving
    // `-r` twice is no more than giving it once.
    let several = printed(&hostfacts(&[
        "--query",
        ".kernel, (.processors.count > 0)",
        "-o",
        "json",
        "-r",
        "-r",
    ]));
    assert_eq!(several, format!("{kernel}\ntrue\n"));
}

#[test]
fn a_filter_with_no_end_stops_when_its_reader_does() {
    // A pipe whose reading end is closed before the program starts, as
    // `head` closes its own once it has what it wants.
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let status = Command::new(env!("CARGO_BIN_EXE_hostfacts"))
        // It would end, but not soon, so a filter that isn't stopped is noticed.
        .args(["-q", "limit(100000000; repeat(.kernel))"])
        .stdout(writer)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(141));
}

#[test]
fn a_filter_cannot_read_the_environment_it_runs_in() {
    for filter in ["env", "env.HOME", "$ENV.HOME", "now", "halt"] {
        let output = Command::new(env!("CARGO_BIN_EXE_hostfacts"))
            .args(["-q", filter])
            .env("HOSTFACTS_TEST_SECRET", "not-to-be-printed")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{filter}");
        assert!(output.stdout.is_empty(), "{filter}");
        let complaint = String::from_utf8_lossy(&output.stderr);
        assert!(!complaint.contains("not-to-be-printed"), "{complaint}");
    }
}

#[test]
fn a_filter_picks_from_the_version_too() {
    // With the filter before the subcommand, and how to print it after.
    let output = hostfacts(&["-q", ".version", "version", "-r"]);
    assert!(output.status.success());
    assert_eq!(printed(&output), format!("{}\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn the_status_says_a_fact_is_not_there_when_asked_to() {
    let missing = hostfacts(&["version", "-e", "-r", "-q", ".nothing"]);
    assert_eq!(missing.status.code(), Some(6));
    assert_eq!(printed(&missing), "null\n");
    assert!(
        hostfacts(&["version", "-e", "-q", ".version"])
            .status
            .success()
    );
    // It's about a filter, and refused without one.
    assert_eq!(hostfacts(&["-e"]).status.code(), Some(2));
}

#[test]
fn what_a_filter_says_while_it_runs_is_heard() {
    let output = hostfacts(&["-q", ".kernel | debug | length"]);
    assert!(output.status.success());
    // The kernel's name goes to whoever's watching, marked as jq marks it,
    // and its length is printed.
    let heard = String::from_utf8_lossy(&output.stderr);
    assert_eq!(heard, format!("[\"DEBUG:\",\"{}\"]\n", kernel()));
    assert_eq!(printed(&output), format!("{}\n", kernel().len()));
}

#[test]
fn a_filter_that_makes_no_sense_is_refused_and_one_that_fails_says_so() {
    let unreadable = hostfacts(&["-q", ".os |"]);
    assert_eq!(unreadable.status.code(), Some(2));
    assert!(unreadable.stdout.is_empty());
    let complaint = String::from_utf8_lossy(&unreadable.stderr);
    assert!(
        complaint.contains("the filter can't be read"),
        "{complaint}"
    );

    let failed = hostfacts(&["-q", ".kernel | keys"]);
    assert_eq!(failed.status.code(), Some(5));
    assert!(failed.stdout.is_empty());
    let complaint = String::from_utf8_lossy(&failed.stderr);
    assert!(complaint.contains("the filter failed"), "{complaint}");
}

#[test]
fn it_says_how_it_is_used() {
    let output = hostfacts(&["--help"]);
    assert!(output.status.success());
    let help = printed(&output);
    assert!(help.contains("-o, --output <FORMAT>"), "{help}");
    assert!(help.contains("[default: yaml]"), "{help}");
    assert!(help.contains("[possible values: yaml, json]"), "{help}");
    // What it's for, and what its exit status means.
    assert!(help.contains("Prints facts about this machine"), "{help}");
    for status in [
        "  0  everything asked",
        "  2  the arguments or the filter",
        "  5  the filter failed",
        "  6  with --exit-status",
        "  3  some facts",
        "141  whatever",
    ] {
        assert!(help.contains(status), "{status} in {help}");
    }
    assert!(help.contains("Usage: hostfacts"), "{help}");
    assert!(
        help.contains("-q, --query <FILTER>")
            && help.contains("-r, --raw-output")
            && help.contains("-e, --exit-status"),
        "{help}"
    );
    // And what else it can be asked for.
    assert!(help.contains("version  Print the version"), "{help}");
}

#[test]
fn it_says_what_build_it_is() {
    let output = hostfacts(&["version"]);
    assert!(output.status.success());
    let yaml = printed(&output);
    let first = yaml.lines().next().unwrap();
    assert!(first.starts_with("version: "), "{first}");
    assert!(first.contains(env!("CARGO_PKG_VERSION")), "{first}");

    // In the other format, before the command or after it.
    for arguments in [["version", "-o", "json"], ["-o", "json", "version"]] {
        let build: serde_json::Value =
            serde_json::from_str(&printed(&hostfacts(&arguments))).unwrap();
        assert_eq!(build["version"], env!("CARGO_PKG_VERSION"));
        // Whatever else the build knew of itself is said in words.
        let said = build.as_object().unwrap();
        assert!(said.values().all(serde_json::Value::is_string), "{build}");
        let known = ["version", "commit", "rustc", "built"];
        assert!(
            said.keys().all(|name| known.contains(&name.as_str())),
            "{build}"
        );
        // The facts aren't printed with it.
        assert!(build.get("kernel").is_none());
    }
}

#[test]
fn a_command_it_does_not_have_is_refused() {
    // Nor is a filter taken without the option that says it's one.
    for word in ["nosuchcommand", ".os.name"] {
        let output = hostfacts(&[word]);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        let complaint = String::from_utf8_lossy(&output.stderr);
        assert!(complaint.contains(word), "{complaint}");
    }
}

#[test]
fn it_says_its_version() {
    let output = hostfacts(&["--version"]);
    assert!(output.status.success());
    assert_eq!(
        printed(&output).trim(),
        format!("hostfacts {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn an_argument_it_does_not_know_is_refused() {
    let output = hostfacts(&["--no-such-argument"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let complaint = String::from_utf8_lossy(&output.stderr);
    assert!(complaint.contains("--no-such-argument"), "{complaint}");
}
