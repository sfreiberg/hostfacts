//! The facts laid out for a person to read: each on a line of its own, under
//! the fact it's part of.
//!
//! ```text
//! kernel: Linux
//! os
//!   name: Ubuntu
//!   release
//!     full: 24.04
//! processors
//!   models
//!     - Intel(R) Xeon(R) Platinum 8370C
//! ```

use serde_json::Value;

/// How far a fact is set in from the one it's part of.
const INDENT: &str = "  ";

/// Every fact, a line each, ending with a new line.
pub(crate) fn facts(facts: &Value) -> String {
    let mut text = lines(facts).join("\n");
    text.push('\n');
    text
}

/// The lines a value takes, starting at the margin.
fn lines(value: &Value) -> Vec<String> {
    match value {
        Value::Object(facts) => {
            let said = facts.iter().filter(|(_, value)| !is_empty(value));
            said.flat_map(|(name, value)| named(name, value)).collect()
        }
        Value::Array(items) => items.iter().flat_map(listed).collect(),
        single => vec![text(single)],
    }
}

/// A fact by name: beside its name if it's a single value, and set in under
/// it if it has parts.
fn named(name: &str, value: &Value) -> Vec<String> {
    if has_parts(value) {
        let parts = lines(value)
            .into_iter()
            .map(|line| format!("{INDENT}{line}"));
        std::iter::once(name.to_string()).chain(parts).collect()
    } else {
        vec![format!("{name}: {}", text(value))]
    }
}

/// One of a list, marked with a dash. What it has beyond its first line is
/// lined up under that.
fn listed(item: &Value) -> Vec<String> {
    let lines = lines(item).into_iter().enumerate();
    let marked = lines.map(|(index, line)| {
        let mark = if index == 0 { "- " } else { INDENT };
        format!("{mark}{line}")
    });
    marked.collect()
}

fn has_parts(value: &Value) -> bool {
    matches!(value, Value::Object(_) | Value::Array(_))
}

/// Whether a fact has nothing in it to show, as a group of facts does on a
/// host that says none of them.
fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Object(facts) => facts.values().all(is_empty),
        Value::Array(items) => items.is_empty(),
        _ => false,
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
    fn a_fact_is_beside_its_name_and_its_parts_are_under_it() {
        let printed = facts(&json!({
            "kernel": "Linux",
            "os": { "name": "Ubuntu", "release": { "full": "24.04", "major": "24" } },
            "processors": { "count": 2 },
        }));
        let expected = "\
kernel: Linux
os
  name: Ubuntu
  release
    full: 24.04
    major: 24
processors
  count: 2
";
        assert_eq!(printed, expected);
    }

    #[test]
    fn facts_stay_in_the_order_they_were_given() {
        let printed = facts(&json!({ "kernel": "Linux", "architecture": "x86_64" }));
        assert_eq!(printed, "kernel: Linux\narchitecture: x86_64\n");
    }

    #[test]
    fn each_of_a_list_is_marked_with_a_dash() {
        let printed = facts(&json!({
            "models": ["Xeon", "Xeon"],
            "bindings": [
                { "address": "10.0.0.5", "netmask": "255.255.255.0" },
                { "address": "10.0.0.6", "netmask": "255.255.255.0" },
            ],
        }));
        let expected = "\
models
  - Xeon
  - Xeon
bindings
  - address: 10.0.0.5
    netmask: 255.255.255.0
  - address: 10.0.0.6
    netmask: 255.255.255.0
";
        assert_eq!(printed, expected);
    }

    #[test]
    fn a_list_within_a_list_is_set_in_again() {
        let printed = facts(&json!({ "groups": [["a", "b"], ["c"]] }));
        assert_eq!(printed, "groups\n  - - a\n    - b\n  - - c\n");
    }

    #[test]
    fn what_a_host_does_not_say_is_left_out() {
        let printed = facts(&json!({
            "dmi": { "product": {}, "board": { "serial": null } },
            "services": [],
            "kernel": "Linux",
        }));
        assert_eq!(printed, "kernel: Linux\n");
    }

    #[test]
    fn values_are_written_plainly() {
        let printed = facts(&json!({ "count": 8, "virtual": false, "name": "web-1", "blank": "" }));
        assert_eq!(printed, "count: 8\nvirtual: false\nname: web-1\nblank: \n");
    }
}
