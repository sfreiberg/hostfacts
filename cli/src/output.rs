//! Writes the facts out, as YAML or as JSON.

use std::io::{self, Write};

use clap::ValueEnum;
use serde::Serialize;
use serde_json::Value;

/// How the facts are written. Each is named on the command line as it is here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Format {
    Yaml,
    Json,
}

/// Writes the facts in a format, all at once, ending with a new line.
pub(crate) fn write(
    facts: &impl Serialize,
    format: Format,
    output: &mut impl Write,
) -> io::Result<()> {
    let text = match format {
        // It ends what it writes with a new line.
        Format::Yaml => serde_saphyr::to_string(facts).map_err(io::Error::other)?,
        Format::Json => serde_json::to_string_pretty(facts)? + "\n",
    };
    output.write_all(text.as_bytes())?;
    output.flush()
}

/// Writes what a filter picked out, each thing after the last as `jq` does.
/// In YAML, a line of dashes comes between them, which is how YAML tells one
/// from the next. With `raw`, text is written as it is, for a shell to take,
/// and not as the format would write it.
pub(crate) fn write_each(
    results: &[Value],
    format: Format,
    raw: bool,
    output: &mut impl Write,
) -> io::Result<()> {
    for (place, result) in results.iter().enumerate() {
        match result {
            Value::String(text) if raw => writeln!(output, "{text}")?,
            result => {
                if format == Format::Yaml && place > 0 {
                    writeln!(output, "---")?;
                }
                write(result, format, output)?;
            }
        }
    }
    output.flush()
}

#[cfg(test)]
mod tests {
    use hostfacts::{Fqdn, Interface, Release};
    use serde_json::json;

    use super::*;

    fn written(facts: &impl Serialize, format: Format) -> String {
        let mut output = Vec::new();
        write(facts, format, &mut output).unwrap();
        String::from_utf8(output).unwrap()
    }

    /// What's read back from YAML, to compare with what was written.
    fn read_yaml(yaml: &str) -> Value {
        serde_saphyr::from_str(yaml).unwrap()
    }

    #[test]
    fn this_hosts_facts_read_back_the_same_from_either_format() {
        let facts = hostfacts::gather_with(Fqdn::Skip).unwrap();
        let expected = serde_json::to_value(&facts).unwrap();

        let yaml = written(&facts, Format::Yaml);
        assert_eq!(read_yaml(&yaml), expected, "{yaml}");
        let json = written(&facts, Format::Json);
        assert_eq!(serde_json::from_str::<Value>(&json).unwrap(), expected);
    }

    #[test]
    fn text_that_looks_like_a_number_stays_text() {
        let mut facts = hostfacts::gather_with(Fqdn::Skip).unwrap();
        facts.os.release = Some(Release {
            full: "24.04".to_string(),
            major: "24".to_string(),
            minor: Some("04".to_string()),
        });

        let read = read_yaml(&written(&facts, Format::Yaml));
        assert_eq!(read["os"]["release"]["full"], json!("24.04"));
        assert_eq!(read["os"]["release"]["major"], json!("24"));
        // Not the number four.
        assert_eq!(read["os"]["release"]["minor"], json!("04"));
        // And a number stays a number.
        assert!(read["processors"]["count"].is_u64());
    }

    #[test]
    fn an_interface_keeps_its_name_whatever_is_in_it() {
        let mut facts = hostfacts::gather_with(Fqdn::Skip).unwrap();
        let names = [
            "eth0.100",
            "vEthernet (Default Switch)",
            "以太网",
            "yes",
            "a: b",
            "10",
        ];
        let interfaces = names.map(|name| (name.to_string(), Interface::default()));
        facts.networking.interfaces = Some(interfaces.into());

        let read = read_yaml(&written(&facts, Format::Yaml));
        let mut read_names: Vec<&String> = read["networking"]["interfaces"]
            .as_object()
            .unwrap()
            .keys()
            .collect();
        read_names.sort();
        let mut expected = names.to_vec();
        expected.sort_unstable();
        assert_eq!(read_names, expected);
    }

    #[test]
    fn a_value_with_a_new_line_in_it_is_still_one_value() {
        let facts = json!({ "name": "first\nkernel: other", "blank": "", "spaced": " padded " });
        let read = read_yaml(&written(&facts, Format::Yaml));
        assert_eq!(read, facts);
    }

    #[test]
    fn facts_are_written_in_the_order_the_library_has_them() {
        let facts = hostfacts::gather_with(Fqdn::Skip).unwrap();
        let order = ["kernel", "os", "processors", "memory", "networking", "dmi"];

        // Each is the whole of a name at the start of a line, not part of one.
        let yaml = written(&facts, Format::Yaml);
        let in_yaml = order.map(|name| {
            yaml.find(&format!("\n{name}:"))
                .or(yaml.find(&format!("{name}:")))
        });
        assert!(
            in_yaml.is_sorted() && in_yaml.iter().all(Option::is_some),
            "{yaml}"
        );

        let json = written(&facts, Format::Json);
        let in_json = order.map(|name| json.find(&format!("\n  \"{name}\":")));
        assert!(
            in_json.is_sorted() && in_json.iter().all(Option::is_some),
            "{json}"
        );
    }

    #[test]
    fn what_is_written_ends_with_one_new_line() {
        // Whatever there is to write, down to nothing.
        for facts in [json!({ "kernel": "Linux" }), json!({}), json!(null)] {
            for format in [Format::Yaml, Format::Json] {
                let written = written(&facts, format);
                assert!(
                    written.ends_with('\n') && !written.ends_with("\n\n"),
                    "{written:?}"
                );
            }
        }
        let facts = json!({ "kernel": "Linux" });
        assert_eq!(written(&facts, Format::Yaml), "kernel: Linux\n");
    }

    fn each(results: &[Value], format: Format, raw: bool) -> String {
        let mut output = Vec::new();
        write_each(results, format, raw, &mut output).unwrap();
        String::from_utf8(output).unwrap()
    }

    #[test]
    fn each_thing_picked_out_is_written_after_the_last() {
        let results = [json!("Linux"), json!(4), json!({ "full": "24.04" })];
        assert_eq!(
            each(&results, Format::Yaml, false),
            "Linux\n---\n4\n---\nfull: \"24.04\"\n"
        );
        assert_eq!(
            each(&results, Format::Json, false),
            "\"Linux\"\n4\n{\n  \"full\": \"24.04\"\n}\n"
        );
        // One thing has nothing to be told from, and nothing is nothing.
        assert_eq!(each(&results[..1], Format::Yaml, false), "Linux\n");
        assert_eq!(each(&[], Format::Yaml, false), "");
    }

    #[test]
    fn text_is_written_as_it_is_when_asked() {
        let results = [json!("24"), json!(24), json!(["24"])];
        // Only text that was picked out by itself. The rest is as the format has it.
        assert_eq!(
            each(&results, Format::Json, true),
            "24\n24\n[\n  \"24\"\n]\n"
        );
        assert_eq!(each(&results[..1], Format::Yaml, true), "24\n");
        assert_eq!(each(&results[..1], Format::Yaml, false), "\"24\"\n");
    }

    #[test]
    fn it_goes_out_in_one_piece() {
        /// Counts how many times it's written to.
        struct Counted(usize);
        impl Write for Counted {
            fn write(&mut self, piece: &[u8]) -> io::Result<usize> {
                self.0 += 1;
                Ok(piece.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let facts = hostfacts::gather_with(Fqdn::Skip).unwrap();
        for format in [Format::Yaml, Format::Json] {
            let mut output = Counted(0);
            write(&facts, format, &mut output).unwrap();
            assert_eq!(output.0, 1, "{format:?}");
        }
    }
}
