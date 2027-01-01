//! The facts laid out for a person to read: one to a line, each under its full
//! name, with the values lined up.
//!
//! ```text
//! kernel               Linux
//! os.name              Ubuntu
//! os.release.full      24.04
//! processors.models.0  Intel(R) Xeon(R) Platinum 8370C
//! ```
//!
//! A fact's name is the names of what it's part of, joined with dots, and for
//! one of a list, its place in the list counted from nought.

use serde_json::Value;

/// What's between the longest name and its value.
const GAP: &str = "  ";

/// Every fact, a line each, ending with a new line.
pub(crate) fn facts(facts: &Value) -> String {
    let mut named = Vec::new();
    collect("", facts, &mut named);
    let longest = named.iter().map(|(name, _)| name.chars().count());
    let width = longest.max().unwrap_or(0);
    let lines = named
        .iter()
        .map(|(name, value)| format!("{name:<width$}{GAP}{value}\n"));
    lines.collect()
}

/// Gathers each single value under `name` with the full name it goes by. A
/// group with nothing in it has no value to show, and so no line.
fn collect(name: &str, value: &Value, named: &mut Vec<(String, String)>) {
    match value {
        Value::Null => {}
        Value::Object(facts) => {
            for (part, value) in facts {
                collect(&joined(name, part), value, named);
            }
        }
        Value::Array(items) => {
            for (place, item) in items.iter().enumerate() {
                collect(&joined(name, &place.to_string()), item, named);
            }
        }
        single => named.push((name.to_string(), text(single))),
    }
}

/// The name of a part of a fact.
fn joined(name: &str, part: &str) -> String {
    if name.is_empty() {
        part.to_string()
    } else {
        format!("{name}.{part}")
    }
}

/// A single value as it's read, which for text is without the quotes.
fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn each_fact_is_on_a_line_under_its_full_name() {
        let printed = facts(&json!({
            "kernel": "Linux",
            "os": { "name": "Ubuntu", "release": { "full": "24.04", "major": "24" } },
            "processors": { "count": 2 },
        }));
        let expected = "\
kernel            Linux
os.name           Ubuntu
os.release.full   24.04
os.release.major  24
processors.count  2
";
        assert_eq!(printed, expected);
    }

    #[test]
    fn facts_stay_in_the_order_they_were_given() {
        let printed = facts(&json!({ "kernel": "Linux", "architecture": "x86_64" }));
        assert_eq!(printed, "kernel        Linux\narchitecture  x86_64\n");
    }

    #[test]
    fn each_of_a_list_is_named_by_its_place() {
        let printed = facts(&json!({
            "models": ["Xeon", "Xeon"],
            "bindings": [
                { "address": "10.0.0.5" },
                { "address": "10.0.0.6" },
            ],
            "groups": [["a", "b"], ["c"]],
        }));
        let expected = "\
models.0            Xeon
models.1            Xeon
bindings.0.address  10.0.0.5
bindings.1.address  10.0.0.6
groups.0.0          a
groups.0.1          b
groups.1.0          c
";
        assert_eq!(printed, expected);
    }

    #[test]
    fn what_a_host_does_not_say_has_no_line() {
        let printed = facts(&json!({
            "dmi": { "product": {}, "board": { "serial": null } },
            "services": [],
            "kernel": "Linux",
        }));
        assert_eq!(printed, "kernel  Linux\n");
        assert_eq!(facts(&json!({})), "");
    }

    #[test]
    fn values_are_written_plainly() {
        let printed = facts(&json!({ "count": 8, "virtual": false, "name": "web-1" }));
        assert_eq!(printed, "count    8\nvirtual  false\nname     web-1\n");
    }

    #[test]
    fn names_are_measured_in_letters_whatever_script_they_are_in() {
        // An interface can be named in any script. This name is five letters
        // and thirteen bytes.
        let printed = facts(&json!({ "接口": { "ip": "10.0.0.5" }, "kernel": "Linux" }));
        assert_eq!(printed, "接口.ip   10.0.0.5\nkernel  Linux\n");
    }
}
