//! Turns what a filter picks out into JSON, which is what's printed.
//!
//! A filter's values are nearly JSON's. A number that isn't is turned into
//! what jq prints for it, and lists and objects are only gone into so deep.

use jaq_json::{Num, Val};
use serde_json::{Number, Value};

use super::shortened;

/// How deep the lists and objects a filter picks out may be, one in another,
/// unless another depth is asked for. The facts are a third as deep, and
/// what's far deeper is a filter gone wrong.
pub(crate) const USUAL_DEPTH: u16 = 20;

/// The deepest that can be asked for. What's picked out is gone into one list
/// or object inside another, and far deeper than this there's no room to.
pub(crate) const MOST_DEPTH: u16 = 100;

/// Why something picked out can't be written, when it's how deep it goes.
pub(super) const TOO_DEEP: &str =
    "what it picked out goes deeper in lists and objects than `--max-depth`";

/// What a filter picked out, as JSON, or why it can't be. `depth` is how many
/// lists and objects, one in another, may be gone into.
pub(super) fn from_picked(picked: Val, depth: u16) -> Result<Value, String> {
    let json = json(&picked, depth);
    if json.is_err() {
        leave_unfreed(picked);
    }
    json
}

/// Leaves a value where it is, and doesn't free it.
///
/// One that's too deep to turn into JSON may be too deep to free as well, as
/// both go into one list or object inside another, and freeing it would stop
/// the program where it stood. Nothing is lost by keeping it: the filter has
/// failed, and the program is about to end.
fn leave_unfreed(value: Val) {
    std::mem::forget(value);
}

/// `deeper` is how many more lists and objects may be gone into.
fn json(picked: &Val, deeper: u16) -> Result<Value, String> {
    let inside = |part: &Val| match deeper.checked_sub(1) {
        Some(deeper) => json(part, deeper),
        None => Err(TOO_DEEP.to_string()),
    };
    Ok(match picked {
        Val::Null => Value::Null,
        Val::Bool(truth) => Value::Bool(*truth),
        Val::Num(number) => json_number(number),
        Val::TStr(text) | Val::BStr(text) => {
            Value::String(String::from_utf8_lossy(text).into_owned())
        }
        Val::Arr(items) => Value::Array(items.iter().map(inside).collect::<Result<_, _>>()?),
        Val::Obj(parts) => {
            let named = parts
                .iter()
                .map(|(name, part)| Ok((json_name(name)?, inside(part)?)));
            Value::Object(named.collect::<Result<_, String>>()?)
        }
    })
}

/// JSON names things with text. jq refuses a name that's anything else, and
/// so does this, as two names could otherwise come out the same.
fn json_name(name: &Val) -> Result<String, String> {
    match name {
        Val::TStr(text) => Ok(String::from_utf8_lossy(text).into_owned()),
        other => Err(format!(
            "`{}` is used as a name, and only text can be",
            shortened(&other.to_string())
        )),
    }
}

fn json_number(number: &Num) -> Value {
    match number {
        Num::Int(whole) => Value::from(*whole),
        Num::Float(float) => json_float(*float),
        // A whole number of any size, and a decimal, both from their digits.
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
/// A whole number that fits in 64 bits is written without a decimal point, as
/// `4 / 2` is 2.
fn json_float(float: f64) -> Value {
    /// One more than the largest `i64` and `u64`, which are both floats.
    const PAST_I64: f64 = 9_223_372_036_854_775_808.0;
    const PAST_U64: f64 = 18_446_744_073_709_551_616.0;

    if float.is_nan() {
        return Value::Null;
    }
    let finite = float.clamp(f64::MIN, f64::MAX);
    let whole = finite.fract() == 0.0;
    if whole && (-PAST_I64..PAST_I64).contains(&finite) {
        Value::from(finite as i64)
    } else if whole && (PAST_I64..PAST_U64).contains(&finite) {
        Value::from(finite as u64)
    } else {
        Number::from_f64(finite).map_or(Value::Null, Value::Number)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::{Error, Filter, MOST_SAID};
    use super::*;

    /// Everything a filter picks out of nothing, going so deep.
    fn run(filter: &str, depth: u16) -> Result<Vec<Value>, Error> {
        Filter::compile(filter)?.run(&Value::Null, depth)?.collect()
    }

    fn picked(filter: &str) -> Vec<Value> {
        run(filter, USUAL_DEPTH).unwrap()
    }

    #[test]
    fn what_is_picked_out_can_only_be_so_deep() {
        let nested = |deep: u32| format!("reduce range({deep}) as $i (1; [.])");
        let too_deep = Err(Error::Failed(TOO_DEEP.to_string()));

        assert_eq!(run(&nested(2), USUAL_DEPTH), Ok(vec![json!([[1]])]));
        assert!(run(&nested(20), USUAL_DEPTH).is_ok());
        assert_eq!(run(&nested(21), USUAL_DEPTH), too_deep);
        assert_eq!(run("reduce range(21) as $i (1; {a: .})", 20), too_deep);
        // As deep as is asked for, and no deeper.
        assert_eq!(run(&nested(2), 1), too_deep);
        assert_eq!(run(r#""Linux""#, 0), Ok(vec![json!("Linux")]));
        assert_eq!(run("{a: 1}", 0), too_deep);
        assert!(run(&nested(100), MOST_DEPTH).is_ok());
        // Far deeper than could be gone into, or taken apart.
        assert_eq!(run(&nested(1_000_000), MOST_DEPTH), too_deep);
    }

    #[test]
    fn numbers_are_written_as_jq_writes_them() {
        // A whole number has no decimal point, however it was worked out.
        assert_eq!(picked("4 / 2"), [json!(2)]);
        assert_eq!(picked("8589934592 / 1073741824"), [json!(8)]);
        assert_eq!(picked("1 / 4"), [json!(0.25)]);
        assert_eq!(picked("-3.0"), [json!(-3)]);
        // However large, if 64 bits hold it.
        assert_eq!(picked("pow(2; 53)"), [json!(9_007_199_254_740_992_u64)]);
        assert_eq!(picked("pow(2; 62)"), [json!(4_611_686_018_427_387_904_u64)]);
        assert_eq!(picked("-pow(2; 63)"), [json!(i64::MIN)]);
        assert_eq!(picked("pow(2; 63)"), [json!(9_223_372_036_854_775_808_u64)]);
        assert_eq!(picked("pow(2; 64)"), [json!(18_446_744_073_709_551_616.0)]);
        // One too large for a machine's word is still every digit of itself.
        assert_eq!(
            picked("18446744073709551615"),
            [json!(18_446_744_073_709_551_615_u64)]
        );
        assert_eq!(picked("8589934592"), [json!(8_589_934_592_u64)]);
        // What JSON can't write: not a number, and no end.
        assert_eq!(picked("nan"), [json!(null)]);
        assert_eq!(picked("infinite"), [json!(f64::MAX)]);
        assert_eq!(picked("-infinite"), [json!(f64::MIN)]);
    }

    #[test]
    fn a_name_that_is_not_text_is_refused_as_jq_refuses_it() {
        let failed = |filter: &str| match run(filter, USUAL_DEPTH) {
            Err(Error::Failed(why)) => why,
            other => panic!("{filter}: {other:?}"),
        };
        assert_eq!(
            failed(r#"{(1): "a", "1": "b"}"#),
            "`1` is used as a name, and only text can be"
        );
        // Wherever in what's picked out it is.
        assert!(!failed("[{(true): 1}]").is_empty());
        // A name that goes on and on is cut short.
        let long = failed("{([range(300)]): 1}");
        assert!(long.chars().count() < MOST_SAID + 60, "{long}");
        assert!(
            long.ends_with("…` is used as a name, and only text can be"),
            "{long}"
        );
    }
}
