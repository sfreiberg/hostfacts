//! Picks facts out with a filter written in jq's language, which the jaq
//! library reads and runs.
//!
//! A filter can do to the facts what jq does to JSON, but can't reach beyond
//! them: it has no `env` to read whoever's environment it runs in, and no
//! `input` to read anything more.

use std::fmt;

use jaq_core::load::{Arena, File, Loader};
use jaq_core::{Compiler, Ctx, Native, Vars, compile, data, load};
use jaq_json::{Num, Val};
use serde::Serialize;
use serde_json::{Number, Value};

use crate::status::Status;

/// What a filter works on: JSON values, and nothing kept between them.
type Data = data::JustLut<Val>;

/// What a filter may not call, though jq has it. The environment isn't a fact
/// about the host, and can hold what shouldn't be printed.
const WITHHELD: [&str; 1] = ["env"];

/// The filter that picks out everything, which is what no filter means.
const EVERYTHING: &str = ".";

/// Why a filter gave no more results.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Error {
    /// The filter isn't one that can be run, and why.
    Unreadable(String),
    /// The facts couldn't be handed to the filter, which is no fault of the
    /// filter's.
    Unprepared(String),
    /// The filter ran and failed on these facts, and why.
    Failed(String),
}

impl Error {
    /// What the command exits with for it.
    pub(crate) fn status(&self) -> Status {
        match self {
            Self::Unreadable(_) => Status::BadArguments,
            Self::Unprepared(_) => Status::NotWritten,
            Self::Failed(_) => Status::FilterFailed,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(why) => write!(formatter, "the filter can't be read: {why}"),
            Self::Unprepared(why) => write!(formatter, "the facts couldn't be filtered: {why}"),
            Self::Failed(why) => write!(formatter, "the filter failed: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// A filter that's been read and is ready to run.
pub(crate) struct Filter {
    compiled: compile::Filter<Native<Data>>,
}

impl Filter {
    /// Reads a filter, which takes no facts, so one that makes no sense is
    /// found out before any are gathered.
    pub(crate) fn compile(code: &str) -> Result<Self, Error> {
        let code = if code.trim().is_empty() {
            EVERYTHING
        } else {
            code
        };
        // What a filter can call by name, such as `keys`, `select` and `map`.
        let definitions = jaq_core::defs()
            .chain(jaq_std::defs())
            .chain(jaq_json::defs());
        let functions = jaq_core::funs()
            .chain(jaq_std::funs())
            .chain(jaq_json::funs())
            .filter(|(name, ..)| !WITHHELD.contains(name));

        let arena = Arena::default();
        let parsed = Loader::new(definitions)
            .load(&arena, File { code, path: () })
            .map_err(|errors| Error::Unreadable(misread(&errors)))?;
        let compiled = Compiler::default()
            .with_funs(functions)
            .compile(parsed)
            .map_err(|errors| Error::Unreadable(undefined(&errors)))?;
        Ok(Self { compiled })
    }

    /// Runs the filter over the facts, and gives each thing it picks out as
    /// it's picked, which can be nothing, one thing or no end of them. After a
    /// failure there's nothing more.
    pub(crate) fn run(
        &self,
        facts: &impl Serialize,
    ) -> Result<impl Iterator<Item = Result<Value, Error>> + '_, Error> {
        let unprepared = |why: String| Error::Unprepared(why);
        // The facts go in as the JSON they'd be printed as, in the same order.
        let written = serde_json::to_vec(facts).map_err(|error| unprepared(error.to_string()))?;
        let input = jaq_json::read::parse_single(&written)
            .map_err(|error| unprepared(error.to_string()))?;

        let context = Ctx::<Data>::new(&self.compiled.lut, Vars::new([]));
        let results = self.compiled.id.run((context, input));
        let picked = results.map_while(|result| match result {
            Ok(picked) => Some(Ok(json(&picked))),
            Err(stopped) => match stopped.get_err() {
                Ok(error) => Some(Err(Error::Failed(said(&error.into_val())))),
                // The filter called `halt`, which ends it there.
                Err(halted) => match halted.get_halt() {
                    Ok(0) | Err(_) => None,
                    Ok(code) => Some(Err(Error::Failed(format!("it halted with {code}")))),
                },
            },
        });
        // The library would carry on past a failure. jq doesn't, and nor does
        // this: the failure is the last thing given.
        Ok(picked.scan(false, |failed, picked| {
            let carry_on = !*failed;
            *failed = picked.is_err();
            carry_on.then_some(picked)
        }))
    }
}

/// What an error says, which for text is the text itself.
fn said(error: &Val) -> String {
    match error {
        Val::TStr(text) | Val::BStr(text) => String::from_utf8_lossy(text).into_owned(),
        other => other.to_string(),
    }
}

/// What a filter picked out, as JSON. A filter's values are nearly JSON's, and
/// what isn't is turned into what jq prints for it.
fn json(picked: &Val) -> Value {
    match picked {
        Val::Null => Value::Null,
        Val::Bool(truth) => Value::Bool(*truth),
        Val::Num(number) => json_number(number),
        Val::TStr(text) | Val::BStr(text) => {
            Value::String(String::from_utf8_lossy(text).into_owned())
        }
        Val::Arr(items) => Value::Array(items.iter().map(json).collect()),
        // JSON names things with text, so a name that's anything else is
        // written out as text.
        Val::Obj(parts) => {
            let named = parts.iter().map(|(name, part)| (said(name), json(part)));
            Value::Object(named.collect())
        }
    }
}

fn json_number(number: &Num) -> Value {
    match number {
        Num::Int(whole) => Value::from(*whole as i64),
        Num::Float(float) => json_float(*float),
        // Whole numbers of any size, and decimals as they were written.
        Num::BigInt(big) => json_digits(&big.to_string()),
        Num::Dec(decimal) => json_digits(decimal),
    }
}

/// A number from its digits: exactly if it's a whole number that fits, and as
/// near as a float comes if not.
fn json_digits(digits: &str) -> Value {
    let whole = digits.parse::<i64>().map(Value::from);
    let larger = || digits.parse::<u64>().map(Value::from);
    let float = || digits.parse::<f64>().map_or(Value::Null, json_float);
    whole.or_else(|_| larger()).unwrap_or_else(|_| float())
}

/// A float as jq prints one. JSON has no way to write what isn't a number or
/// has no end, so the first is nothing and the second is the largest there is.
/// A whole number is written without a decimal point, as `4 / 2` is 2.
fn json_float(float: f64) -> Value {
    /// Past this a float has no digits to spare for a fraction, and holds
    /// whole numbers an `i64` can't.
    const WHOLE_NUMBERS: f64 = 9_007_199_254_740_992.0;

    if float.is_nan() {
        return Value::Null;
    }
    let finite = float.clamp(f64::MIN, f64::MAX);
    if finite.fract() == 0.0 && finite.abs() < WHOLE_NUMBERS {
        return Value::from(finite as i64);
    }
    Number::from_f64(finite).map_or(Value::Null, Value::Number)
}

/// What's wrong with a filter that can't be read.
fn misread(errors: &load::Errors<&str, ()>) -> String {
    let problems = errors.iter().flat_map(|(_, error)| match error {
        load::Error::Io(errors) => errors.iter().map(|(_, why)| why.clone()).collect(),
        load::Error::Lex(errors) => {
            let each = errors.iter();
            each.map(|(wanted, rest)| expected(wanted.as_str(), rest))
                .collect::<Vec<_>>()
        }
        load::Error::Parse(errors) => {
            let each = errors.iter();
            each.map(|(wanted, found)| expected(wanted.as_str(), found))
                .collect()
        }
    });
    problems.collect::<Vec<_>>().join(", and ")
}

/// What a filter should have had at some point, by what's written there.
fn expected(wanted: &str, found: &str) -> String {
    let start: String = found.chars().take(20).collect();
    if start.is_empty() {
        format!("expected {wanted} at the end")
    } else {
        format!("expected {wanted} at `{start}`")
    }
}

/// What a filter names that there's nothing by the name of.
fn undefined(errors: &compile::Errors<&str, ()>) -> String {
    let names = errors.iter().flat_map(|(_, errors)| errors.iter());
    let problems = names.map(|(name, kind)| match kind {
        // One that's called with the wrong number of things isn't found
        // either, which `map/0` says as jq does.
        compile::Undefined::Filter(taking) => format!("there's no filter `{name}/{taking}`"),
        other => format!("there's no {} called `{name}`", other.as_str()),
    });
    problems.collect::<Vec<_>>().join(", and ")
}

/// Lets a filter's `debug` and `stderr` be heard, which the library says
/// through a logger and nothing hears otherwise.
pub(crate) fn hear_filters() {
    struct ToStandardError;

    impl log::Log for ToStandardError {
        fn enabled(&self, _: &log::Metadata<'_>) -> bool {
            true
        }

        fn log(&self, said: &log::Record<'_>) {
            eprintln!("{}", said.args());
        }

        fn flush(&self) {}
    }

    static LISTENER: ToStandardError = ToStandardError;
    // It can only be set once, and once is all it's asked.
    if log::set_logger(&LISTENER).is_ok() {
        log::set_max_level(log::LevelFilter::Debug);
    }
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
            "memory": { "system": { "total_bytes": 8_589_934_592_u64 } },
            "networking": {
                "interfaces": {
                    "eth0": { "ip": "10.0.0.5", "mtu": 1500 },
                    "eth0.100": { "ip": "10.0.100.5", "mtu": 1500 },
                    "lo": { "ip": "127.0.0.1", "mtu": 65536 },
                },
            },
        })
    }

    /// Everything a filter picks out of the facts, or why it stopped.
    fn run(filter: &str) -> Result<Vec<Value>, Error> {
        Filter::compile(filter)?.run(&facts())?.collect()
    }

    fn picked(filter: &str) -> Vec<Value> {
        run(filter).unwrap()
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
        // A fact there isn't.
        assert_eq!(picked(".os.codename"), [json!(null)]);
    }

    #[test]
    fn no_filter_at_all_picks_out_everything() {
        assert_eq!(picked("."), [facts()]);
        assert_eq!(picked(""), [facts()]);
        assert_eq!(picked("  "), [facts()]);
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
        assert_eq!(
            picked(r#".networking.interfaces | keys[] | select(test("^eth"))"#),
            [json!("eth0"), json!("eth0.100")]
        );
    }

    #[test]
    fn facts_stay_in_the_order_they_are_printed_in() {
        let names = &picked("keys_unsorted")[0];
        assert_eq!(
            *names,
            json!(["kernel", "os", "processors", "memory", "networking"])
        );
        let written = serde_json::to_string(&picked(".os")[0]).unwrap();
        assert!(written.find("name").unwrap() < written.find("release").unwrap());
    }

    #[test]
    fn results_come_one_at_a_time_so_a_filter_with_no_end_can_be_left() {
        let filter = Filter::compile("repeat(.kernel)").unwrap();
        let first: Vec<Value> = filter
            .run(&facts())
            .unwrap()
            .take(3)
            .map(Result::unwrap)
            .collect();
        assert_eq!(first, [json!("Linux"), json!("Linux"), json!("Linux")]);
    }

    #[test]
    fn numbers_are_written_as_jq_writes_them() {
        // A whole number has no decimal point, however it was worked out.
        assert_eq!(picked("4 / 2"), [json!(2)]);
        assert_eq!(
            picked(".memory.system.total_bytes / 1073741824"),
            [json!(8)]
        );
        assert_eq!(picked("1 / 4"), [json!(0.25)]);
        assert_eq!(picked("-3.0"), [json!(-3)]);
        // One too large for a machine's word is still every digit of itself.
        assert_eq!(
            picked("18446744073709551615"),
            [json!(18_446_744_073_709_551_615_u64)]
        );
        assert_eq!(
            picked(".memory.system.total_bytes"),
            [json!(8_589_934_592_u64)]
        );
        // What JSON can't write: not a number, and no end.
        assert_eq!(picked("nan"), [json!(null)]);
        assert_eq!(picked("infinite"), [json!(f64::MAX)]);
        assert_eq!(picked("-infinite"), [json!(f64::MIN)]);
    }

    #[test]
    fn a_name_that_is_not_text_is_written_as_text() {
        assert_eq!(picked("{(1): 2}"), [json!({ "1": 2 })]);
    }

    #[test]
    fn halting_ends_a_filter_and_keeps_what_it_picked_out() {
        let filter = Filter::compile(".kernel, halt, .os").unwrap();
        let results: Vec<_> = filter.run(&facts()).unwrap().collect();
        assert_eq!(results, [Ok(json!("Linux"))]);

        let filter = Filter::compile(".kernel, halt(3)").unwrap();
        let results: Vec<_> = filter.run(&facts()).unwrap().collect();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0], Ok(json!("Linux")));
        assert_eq!(
            results[1],
            Err(Error::Failed("it halted with 3".to_string()))
        );
    }

    #[test]
    fn the_environment_is_kept_from_filters() {
        for filter in ["env", "env.HOME", "$ENV", "input"] {
            assert!(matches!(run(filter), Err(Error::Unreadable(_))), "{filter}");
        }
    }

    #[test]
    fn a_filter_that_cannot_be_read_says_what_is_wrong_with_it() {
        let unreadable = |filter: &str| match Filter::compile(filter) {
            Err(Error::Unreadable(why)) => why,
            Err(other) => panic!("{filter}: {other}"),
            Ok(_) => panic!("{filter} was read"),
        };
        let unclosed = unreadable(".os | (.name");
        assert!(unclosed.contains("closing parenthesis"), "{unclosed}");
        let unfinished = unreadable(".os |");
        assert!(unfinished.contains("at the end"), "{unfinished}");
        assert_eq!(
            unreadable("no_such_filter"),
            "there's no filter `no_such_filter/0`"
        );
        assert_eq!(
            unreadable("$nothing"),
            "there's no variable called `$nothing`"
        );
        // `map` is there, but takes something to do to each.
        assert_eq!(unreadable("map"), "there's no filter `map/0`");
    }

    #[test]
    fn a_filter_that_does_not_fit_the_facts_says_why() {
        let failed = |filter: &str| match run(filter) {
            Err(Error::Failed(why)) => why,
            other => panic!("{filter}: {other:?}"),
        };
        // The kernel is a word, which has no names in it.
        assert!(!failed(".kernel | keys").is_empty());
        // What a filter says of its own failure is said as it is.
        assert_eq!(failed(r#"error("not today")"#), "not today");
        assert_eq!(failed(r#"error({"code": 7})"#), r#"{"code":7}"#);
    }

    #[test]
    fn what_was_picked_out_before_a_failure_is_kept() {
        let filter = Filter::compile(r#".kernel, error("later"), .os"#).unwrap();
        let results: Vec<_> = filter.run(&facts()).unwrap().collect();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0], Ok(json!("Linux")));
        assert_eq!(results[1], Err(Error::Failed("later".to_string())));
    }

    #[test]
    fn each_error_has_its_own_status_and_says_whose_fault_it_is() {
        let unreadable = Error::Unreadable("why".to_string());
        assert_eq!(unreadable.status(), Status::BadArguments);
        assert_eq!(unreadable.to_string(), "the filter can't be read: why");
        let unprepared = Error::Unprepared("why".to_string());
        assert_eq!(unprepared.status(), Status::NotWritten);
        assert_eq!(
            unprepared.to_string(),
            "the facts couldn't be filtered: why"
        );
        let failed = Error::Failed("why".to_string());
        assert_eq!(failed.status(), Status::FilterFailed);
        assert_eq!(failed.to_string(), "the filter failed: why");
    }

    #[test]
    fn this_hosts_facts_can_be_filtered() {
        let facts = hostfacts::gather_with(hostfacts::Fqdn::Skip).unwrap();
        let kernel: Vec<_> = Filter::compile(".kernel")
            .unwrap()
            .run(&facts)
            .unwrap()
            .collect();
        assert_eq!(kernel, [Ok(json!(facts.kernel))]);
        let count: Vec<_> = Filter::compile(".processors.count")
            .unwrap()
            .run(&facts)
            .unwrap()
            .collect();
        assert_eq!(count, [Ok(json!(facts.processors.count))]);
    }
}
