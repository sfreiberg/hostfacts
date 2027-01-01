//! Picks facts out with a filter written in jq's language, which the jaq
//! library reads and runs.

use jaq_core::load::{Arena, File, Loader};
use jaq_core::{Compiler, Ctx, Vars, data, load, unwrap_valr};
use jaq_json::Val;
use serde::Serialize;
use serde_json::Value;

/// Why a filter gave no results.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Error {
    /// The filter isn't one that can be run, and why.
    Unreadable(String),
    /// The filter ran and failed on these facts, and why.
    Failed(String),
}

/// Runs a filter over the facts, and gives what it picks out, which can be
/// nothing, one thing or many.
pub(crate) fn run(filter: &str, facts: &impl Serialize) -> Result<Vec<Value>, Error> {
    let failed = |why: String| Error::Failed(why);
    // The facts go in as the JSON they'd be printed as, in the same order.
    let written = serde_json::to_vec(facts).map_err(|error| failed(error.to_string()))?;
    let facts =
        jaq_json::read::parse_single(&written).map_err(|error| failed(error.to_string()))?;

    // What a filter can call by name, such as `keys`, `select` and `map`.
    let definitions = jaq_core::defs()
        .chain(jaq_std::defs())
        .chain(jaq_json::defs());
    let functions = jaq_core::funs()
        .chain(jaq_std::funs())
        .chain(jaq_json::funs());

    let arena = Arena::default();
    let program = File {
        code: filter,
        path: (),
    };
    let parsed = Loader::new(definitions)
        .load(&arena, program)
        .map_err(|errors| Error::Unreadable(misread(&errors)))?;
    let compiled = Compiler::default()
        .with_funs(functions)
        .compile(parsed)
        .map_err(|errors| Error::Unreadable(undefined(&errors)))?;

    let context = Ctx::<data::JustLut<Val>>::new(&compiled.lut, Vars::new([]));
    let results = compiled.id.run((context, facts)).map(unwrap_valr);
    results
        .map(|result| {
            let result = result.map_err(|error| failed(error.to_string()))?;
            // What a filter makes of JSON is JSON, which is how it's written.
            serde_json::from_str(&result.to_string()).map_err(|error| failed(error.to_string()))
        })
        .collect()
}

/// What's wrong with a filter that can't be read.
fn misread(errors: &load::Errors<&str, ()>) -> String {
    let problems = errors.iter().flat_map(|(_, error)| match error {
        load::Error::Io(errors) => errors.iter().map(|(_, why)| why.clone()).collect(),
        load::Error::Lex(errors) => {
            let expected = |(expected, rest): &(load::lex::Expect<&str>, &str)| {
                format!("expected {} {}", expected.as_str(), at(rest))
            };
            errors.iter().map(expected).collect::<Vec<_>>()
        }
        load::Error::Parse(errors) => {
            let expected = |(expected, found): &(load::parse::Expect<&str>, &str)| {
                format!("expected {} {}", expected.as_str(), at(found))
            };
            errors.iter().map(expected).collect()
        }
    });
    problems.collect::<Vec<_>>().join(", and ")
}

/// Where in a filter something went wrong, by what's written there.
fn at(rest: &str) -> String {
    let start: String = rest.chars().take(20).collect();
    if start.is_empty() {
        "at the end".to_string()
    } else {
        format!("at `{start}`")
    }
}

/// What a filter names that there's nothing by the name of.
fn undefined(errors: &jaq_core::compile::Errors<&str, ()>) -> String {
    let names = errors.iter().flat_map(|(_, errors)| errors.iter());
    let problems =
        names.map(|(name, kind)| format!("there's no {} called `{name}`", kind.as_str()));
    problems.collect::<Vec<_>>().join(", and ")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn facts() -> Value {
        json!({
            "kernel": "Linux",
            "os": { "name": "Ubuntu", "release": { "full": "24.04", "major": "24" } },
            "processors": { "count": 4, "models": ["Xeon", "Xeon"] },
            "networking": {
                "interfaces": {
                    "eth0": { "ip": "10.0.0.5", "mtu": 1500 },
                    "eth0.100": { "ip": "10.0.100.5", "mtu": 1500 },
                    "lo": { "ip": "127.0.0.1", "mtu": 65536 },
                },
            },
        })
    }

    fn picked(filter: &str) -> Vec<Value> {
        run(filter, &facts()).unwrap()
    }

    #[test]
    fn a_fact_is_picked_out_by_its_path() {
        assert_eq!(picked(".kernel"), [json!("Linux")]);
        assert_eq!(picked(".os.release.major"), [json!("24")]);
        assert_eq!(picked(".processors.count"), [json!(4)]);
        assert_eq!(
            picked(".os.release"),
            [json!({ "full": "24.04", "major": "24" })]
        );
        // Everything, and a fact there isn't.
        assert_eq!(picked("."), [facts()]);
        assert_eq!(picked(".os.codename"), [json!(null)]);
    }

    #[test]
    fn a_name_with_a_dot_in_it_is_quoted() {
        let vlan = picked(r#".networking.interfaces."eth0.100".ip"#);
        assert_eq!(vlan, [json!("10.0.100.5")]);
    }

    #[test]
    fn a_filter_can_pick_out_many_things_or_none() {
        assert_eq!(
            picked(".processors.models[]"),
            [json!("Xeon"), json!("Xeon")]
        );
        assert_eq!(
            picked(".kernel, .processors.count"),
            [json!("Linux"), json!(4)]
        );
        assert_eq!(picked("empty"), [] as [Value; 0]);
    }

    #[test]
    fn what_jq_can_do_to_json_can_be_done_to_the_facts() {
        assert_eq!(
            picked(".networking.interfaces | keys"),
            [json!(["eth0", "eth0.100", "lo"])]
        );
        let jumbo =
            picked(".networking.interfaces | to_entries[] | select(.value.mtu > 1500) | .key");
        assert_eq!(jumbo, [json!("lo")]);
        assert_eq!(
            picked(r#""\(.os.name) \(.os.release.full)""#),
            [json!("Ubuntu 24.04")]
        );
        assert_eq!(picked(".processors.models | length"), [json!(2)]);
    }

    #[test]
    fn facts_stay_in_the_order_they_are_printed_in() {
        let names: Vec<String> = picked("keys_unsorted")[0]
            .as_array()
            .unwrap()
            .iter()
            .map(|name| name.as_str().unwrap().to_string())
            .collect();
        assert_eq!(names, ["kernel", "os", "processors", "networking"]);
    }

    #[test]
    fn a_filter_that_cannot_be_read_says_what_is_wrong_with_it() {
        let unreadable = |filter: &str| match run(filter, &facts()) {
            Err(Error::Unreadable(why)) => why,
            other => panic!("{filter}: {other:?}"),
        };
        let unclosed = unreadable(".os | (.name");
        assert!(unclosed.contains("closing parenthesis"), "{unclosed}");
        let unfinished = unreadable(".os |");
        assert!(unfinished.contains("at the end"), "{unfinished}");
        assert_eq!(
            unreadable("no_such_filter"),
            "there's no filter called `no_such_filter`"
        );
        assert_eq!(
            unreadable("$nothing"),
            "there's no variable called `$nothing`"
        );
    }

    #[test]
    fn a_filter_that_does_not_fit_the_facts_says_why() {
        let failed = |filter: &str| match run(filter, &facts()) {
            Err(Error::Failed(why)) => why,
            other => panic!("{filter}: {other:?}"),
        };
        // The kernel is a word, which has no names in it.
        assert!(!failed(".kernel | keys").is_empty());
        assert!(failed(r#"error("not today")"#).contains("not today"));
        // What was picked out before it failed isn't kept.
        assert!(!failed(r#".kernel, error("later")"#).is_empty());
    }

    #[test]
    fn this_hosts_facts_can_be_filtered() {
        let facts = hostfacts::gather_with(hostfacts::Fqdn::Skip).unwrap();
        let kernel = run(".kernel", &facts).unwrap();
        assert_eq!(kernel, [json!(facts.kernel)]);
        let count = run(".processors.count", &facts).unwrap();
        assert_eq!(count, [json!(facts.processors.count)]);
    }
}
