//! How much the host has had to do of late, as the kernel averages it.

use serde::Serialize;

/// How many processes were running or waiting to, on average, over the last
/// minute, five minutes and quarter of an hour. They're written as facter
/// names them: `1m`, `5m` and `15m`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct LoadAverages {
    #[serde(rename = "1m")]
    pub one: f64,
    #[serde(rename = "5m")]
    pub five: f64,
    #[serde(rename = "15m")]
    pub fifteen: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_is_written_under_facters_name_for_it() {
        let load = LoadAverages {
            one: 0.5,
            five: 1.25,
            fifteen: 2.0,
        };
        assert_eq!(
            serde_json::to_value(load).unwrap(),
            serde_json::json!({ "1m": 0.5, "5m": 1.25, "15m": 2.0 })
        );
    }
}
