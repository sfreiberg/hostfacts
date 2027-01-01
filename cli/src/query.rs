//! Picks facts out with a filter written in jq's language, which the jaq
//! library reads and runs.
//!
//! A filter can do to the facts what jq does to JSON, and nothing else: it
//! can't read the environment it runs in, the clock or the timezone, and it
//! can't end the program. What it gives depends on the facts alone.

use std::fmt;
use std::io::Write;

use jaq_core::load::{Arena, File, Loader};
use jaq_core::{Compiler, Ctx, Native, ValX, Vars, compile, data, load};
use jaq_json::{Num, Val};
use serde::{Deserialize, Serialize};
use serde_json::{Number, Value};

use crate::status::Status;

/// What a filter works on: JSON values, and nothing kept between them.
type Data = data::JustLut<Val>;

/// What jq has that a filter here may not call, as each reaches past the
/// facts: to the environment, to the clock and the timezone, or to the program
/// itself, whose exit status is the command's to give.
const WITHHELD: [&str; 6] = [
    "env",
    "halt",
    "halt_error",
    "localtime",
    "now",
    "strflocaltime",
];

/// The filter that picks out everything, which is what no filter means.
const EVERYTHING: &str = ".";

/// The most of an error that's shown. The library quotes whatever a filter
/// couldn't use, which can be every fact there is.
const MOST_SAID: usize = 200;

/// Why a filter gave no more results.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Error {
    /// The filter isn't one that can be run, and why.
    Unreadable(String),
    /// What's to be filtered couldn't be handed to the filter, which is no
    /// fault of the filter's.
    Unprepared(String),
    /// The filter ran and failed on what it was given, and why.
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
            Self::Unprepared(why) => write!(formatter, "it couldn't be filtered: {why}"),
            Self::Failed(why) => write!(formatter, "the filter failed: {why}"),
        }
    }
}

/// A filter that's been read and is ready to run.
pub(crate) struct Filter {
    compiled: compile::Filter<Native<Data>>,
}

impl Filter {
    /// Reads a filter, which takes no facts, so one that makes no sense is
    /// found out before any are gathered.
    pub(crate) fn compile(code: &str) -> Result<Self, Error> {
        let code = if says_nothing(code) { EVERYTHING } else { code };
        // What a filter can call by name, such as `keys`, `select` and `map`:
        // some written in jq's own language, and some built in.
        let definitions = jaq_core::defs()
            .chain(jaq_std::defs())
            .chain(jaq_json::defs())
            .filter(|definition| !WITHHELD.contains(&definition.name));
        let built_in = jaq_core::funs()
            .chain(jaq_std::funs())
            .chain(jaq_json::funs())
            .filter(|(name, ..)| !WITHHELD.contains(name));

        let arena = Arena::default();
        let parsed = Loader::new(definitions)
            .load(&arena, File { code, path: () })
            .map_err(|errors| Error::Unreadable(misread(&errors)))?;
        let compiled = Compiler::default()
            .with_funs(built_in)
            .compile(parsed)
            .map_err(|errors| Error::Unreadable(undefined(&errors)))?;
        Ok(Self { compiled })
    }

    /// Runs the filter over something, and gives each thing it picks out as
    /// it's picked, which can be nothing, one thing or no end of them. A
    /// failure is the last thing given, as jq stops at one.
    pub(crate) fn run(
        &self,
        filtered: &impl Serialize,
    ) -> Result<impl Iterator<Item = Result<Value, Error>> + '_, Error> {
        // It goes in as the JSON it would be printed as, in the same order.
        let input = serde_json::to_value(filtered)
            .and_then(Val::deserialize)
            .map_err(|error| Error::Unprepared(error.to_string()))?;

        let context = Ctx::<Data>::new(&self.compiled.lut, Vars::new([]));
        let mut results = self.compiled.id.run((context, input));
        let mut failed = false;
        Ok(std::iter::from_fn(move || {
            if failed {
                return None;
            }
            let outcome = outcome(results.next()?);
            failed = outcome.is_err();
            Some(outcome)
        }))
    }
}

/// Whether a filter is nothing but space and comments, which jq takes to mean
/// everything.
fn says_nothing(code: &str) -> bool {
    let lines = code.lines().map(str::trim_start);
    lines
        .into_iter()
        .all(|line| line.is_empty() || line.starts_with('#'))
}

/// What came of one step of a filter, as what's printed or why it stopped.
fn outcome(result: ValX<'_, Val>) -> Result<Value, Error> {
    let stopped = match result {
        Ok(picked) => return json(&picked).map_err(Error::Failed),
        Err(stopped) => stopped,
    };
    match stopped.get_err() {
        Ok(error) => Err(Error::Failed(shortened(&text_of(&error.into_val())))),
        // The only other way to stop is one the library keeps to itself, so
        // this is a fault in it. Carrying on would print less than was asked
        // for and call it everything.
        Err(_) => Err(Error::Failed("it stopped without saying why".to_string())),
    }
}

/// A value as words, which for text is the text itself.
fn text_of(value: &Val) -> String {
    match value {
        Val::TStr(text) | Val::BStr(text) => String::from_utf8_lossy(text).into_owned(),
        other => other.to_string(),
    }
}

/// The start of something long, and that there was more.
fn shortened(text: &str) -> String {
    match text.char_indices().nth(MOST_SAID) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

/// What a filter picked out, as JSON, or why it can't be. A filter's values
/// are nearly JSON's, and a number that isn't is turned into what jq prints
/// for it.
fn json(picked: &Val) -> Result<Value, String> {
    Ok(match picked {
        Val::Null => Value::Null,
        Val::Bool(truth) => Value::Bool(*truth),
        Val::Num(number) => json_number(number),
        Val::TStr(text) | Val::BStr(text) => {
            Value::String(String::from_utf8_lossy(text).into_owned())
        }
        Val::Arr(items) => Value::Array(items.iter().map(json).collect::<Result<_, _>>()?),
        Val::Obj(parts) => {
            let named = parts
                .iter()
                .map(|(name, part)| Ok((json_name(name)?, json(part)?)));
            Value::Object(named.collect::<Result<_, String>>()?)
        }
    })
}

/// JSON names things with text. jq refuses a name that's anything else, and
/// so does this, as two names could otherwise come out the same.
fn json_name(name: &Val) -> Result<String, String> {
    match name {
        Val::TStr(text) => Ok(String::from_utf8_lossy(text).into_owned()),
        other => Err(format!("`{other}` is used as a name, and only text can be")),
    }
}

fn json_number(number: &Num) -> Value {
    match number {
        Num::Int(whole) => Value::from(*whole),
        Num::Float(float) => json_float(*float),
        // A whole number of any size, and a decimal, both as their digits.
        Num::BigInt(big) => json_digits(&big.to_string()),
        Num::Dec(decimal) => json_digits(decimal),
    }
}

/// A number from its digits: exactly, if it's a whole number of up to 64 bits,
/// and otherwise as near as a float comes.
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

/// Lets a filter's `debug` and `stderr` be heard. The library says them
/// through a logger, and nothing hears them otherwise.
pub(crate) fn hear_filters() {
    /// Where the library's own messages come from. Nothing else that logs is
    /// listened to, or it would be printed among the complaints.
    const FROM_FILTERS: &str = "jaq";

    struct ToStandardError;

    impl log::Log for ToStandardError {
        fn enabled(&self, about: &log::Metadata<'_>) -> bool {
            about.target().starts_with(FROM_FILTERS)
        }

        fn log(&self, message: &log::Record<'_>) {
            if self.enabled(message.metadata()) {
                // If nothing is listening, there's nobody to tell.
                let _ = writeln!(std::io::stderr(), "{}", message.args());
            }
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
        // Nor does one that's only a note to whoever reads it.
        assert_eq!(picked("# everything\n"), [facts()]);
        assert_eq!(picked("# the name\n.os.name"), [json!("Ubuntu")]);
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
        // Far more than is taken, so a filter that ran to its end would be noticed.
        let filter = Filter::compile("limit(100000000; repeat(.kernel))").unwrap();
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
    fn a_name_that_is_not_text_is_refused_as_jq_refuses_it() {
        let failed = run(r#"{(1): "a", "1": "b"}"#).unwrap_err();
        assert_eq!(
            failed,
            Error::Failed("`1` is used as a name, and only text can be".to_string())
        );
        // Wherever in what's picked out it is.
        assert!(matches!(run("[{(true): 1}]"), Err(Error::Failed(_))));
    }

    #[test]
    fn a_filter_cannot_reach_past_the_facts() {
        // The environment, the clock and the timezone, the program's own
        // exit, and anything more to read.
        let withheld = [
            "env",
            "env.HOME",
            "$ENV",
            "now",
            "localtime",
            r#"strflocaltime("%H")"#,
            "halt",
            "halt(7)",
            "halt_error",
            "halt_error(7)",
            "input",
            "inputs",
        ];
        for filter in withheld {
            assert!(
                matches!(Filter::compile(filter), Err(Error::Unreadable(_))),
                "{filter}"
            );
        }
        // Working dates out from numbers reaches nowhere, and is there.
        assert_eq!(picked("0 | todate"), [json!("1970-01-01T00:00:00Z")]);
    }

    /// Every filter the library builds in, by name and how many things it
    /// takes. One that's new in a later version of the library fails this
    /// until it's looked at: if it reaches past the facts it belongs in
    /// `WITHHELD`, and either way it's added here.
    const BUILT_IN: &str = "\
        acos/0 acosh/0 ascii_downcase/0 ascii_upcase/0 asin/0 asinh/0 atan/0 atan2/2 \
        atanh/0 bsearch/1 cbrt/0 ceil/0 contains/1 copysign/2 cos/0 cosh/0 debug_empty/0 \
        decode_base64/0 decode_uri/0 encode_base64/0 encode_uri/0 endswith/1 env/0 erf/0 \
        erfc/0 error_empty/0 escape_html/0 escape_sh/0 exp/0 exp10/0 exp2/0 explode/0 \
        expm1/0 fabs/0 fdim/2 first/1 floor/0 fma/3 fmax/2 fmin/2 fmod/2 frexp/0 \
        fromdateiso8601/0 fromjson/0 gmtime/0 group_by/1 halt/1 has/1 hypot/2 ilogb/0 \
        implode/0 indices/1 j0/0 j1/0 jn/2 key_values/0 keys_unsorted/0 last/1 ldexp/2 \
        length/0 lgamma/0 limit/2 localtime/0 log/0 log10/0 log1p/0 log2/0 ltrim/0 \
        ltrimstr/1 matches/2 max_by_or_empty/1 min_by_or_empty/1 mktime/0 modf/0 \
        nearbyint/0 nextafter/2 now/0 path/1 path_value/1 pow/2 range/3 remainder/2 \
        reverse/0 rint/0 round/0 rtrim/0 rtrimstr/1 scalbln/2 sin/0 sinh/0 skip/2 sort/0 \
        sort_by/1 split/1 split_/2 split_matches/2 sqrt/0 startswith/1 stderr_empty/0 \
        strflocaltime/1 strftime/1 strptime/1 tan/0 tanh/0 tgamma/0 toboolean/0 tobytes/0 \
        todateiso8601/0 tojson/0 tonumber/0 trim/0 trunc/0 unescape_html/0 \
        utf8bytelength/0 y0/0 y1/0 yn/2";

    #[test]
    fn every_filter_the_library_builds_in_has_been_looked_at() {
        let built_in = jaq_core::funs::<Data>()
            .chain(jaq_std::funs())
            .chain(jaq_json::funs());
        let mut names: Vec<String> = built_in
            .map(|(name, takes, _)| format!("{name}/{}", takes.len()))
            .collect();
        names.sort();
        let looked_at: Vec<&str> = BUILT_IN.split_whitespace().collect();
        assert_eq!(names, looked_at);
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
        // An error that quotes every fact is cut short.
        let quoting = failed(r#"ltrimstr("x")"#);
        assert!(quoting.chars().count() <= MOST_SAID + 1, "{quoting}");
        assert!(quoting.ends_with('…'), "{quoting}");
        assert_eq!(failed(r#"error({"code": 7})"#), r#"{"code":7}"#);
    }

    #[test]
    fn a_failure_is_the_last_thing_a_filter_gives() {
        // What was picked out before it is kept, and nothing after it is run,
        // which here would never end.
        let filter = Filter::compile(r#".kernel, error("later"), repeat(.os)"#).unwrap();
        let results: Vec<_> = filter.run(&facts()).unwrap().collect();
        assert_eq!(
            results,
            [Ok(json!("Linux")), Err(Error::Failed("later".to_string()))]
        );
    }

    #[test]
    fn something_long_is_cut_short_and_says_so() {
        assert_eq!(shortened("not today"), "not today");
        let long = "é".repeat(MOST_SAID + 50);
        let short = shortened(&long);
        assert_eq!(short.chars().count(), MOST_SAID + 1);
        assert!(short.ends_with('…'));
        assert_eq!(shortened(&"é".repeat(MOST_SAID)), "é".repeat(MOST_SAID));
    }

    #[test]
    fn each_error_has_its_own_status_and_says_whose_fault_it_is() {
        let unreadable = Error::Unreadable("why".to_string());
        assert_eq!(unreadable.status(), Status::BadArguments);
        assert_eq!(unreadable.to_string(), "the filter can't be read: why");
        let unprepared = Error::Unprepared("why".to_string());
        assert_eq!(unprepared.status(), Status::NotWritten);
        assert_eq!(unprepared.to_string(), "it couldn't be filtered: why");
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
