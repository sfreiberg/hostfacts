//! Writes the facts out, as YAML for a person or JSON for a program.

use std::io::{self, Write};

use serde::Serialize;

/// How the facts are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Yaml,
    Json,
}

/// Writes the facts in a format, ending with a new line.
pub(crate) fn write(
    facts: &impl Serialize,
    format: Format,
    output: &mut impl Write,
) -> io::Result<()> {
    match format {
        Format::Yaml => {
            let yaml = serde_saphyr::to_string(facts).map_err(io::Error::other)?;
            output.write_all(yaml.as_bytes())?;
            // It ends what it writes with a new line already, unless there's
            // nothing to write.
            if !yaml.ends_with('\n') {
                writeln!(output)?;
            }
            Ok(())
        }
        Format::Json => {
            serde_json::to_writer_pretty(&mut *output, facts)?;
            writeln!(output)
        }
    }
}

#[cfg(test)]
mod tests {
    use hostfacts::{Fqdn, Interface, Release};
    use serde_json::{Value, json};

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
        for format in [Format::Yaml, Format::Json] {
            let written = written(&facts, format);
            let place = |name: &str| {
                written
                    .find(name)
                    .unwrap_or_else(|| panic!("{name} in {written}"))
            };
            assert!(place("kernel") < place("os"), "{written}");
            assert!(place("processors") < place("networking"), "{written}");
        }
    }

    #[test]
    fn what_is_written_ends_with_one_new_line() {
        let facts = json!({ "kernel": "Linux" });
        for format in [Format::Yaml, Format::Json] {
            let written = written(&facts, format);
            assert!(
                written.ends_with('\n') && !written.ends_with("\n\n"),
                "{written:?}"
            );
        }
        assert_eq!(written(&facts, Format::Yaml), "kernel: Linux\n");
    }
}
