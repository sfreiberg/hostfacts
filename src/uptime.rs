//! How long the host has been up, in the units facter gives it in.

use serde::Serialize;

/// How long the host has been up. Each is the whole of that unit, so two and
/// a half days is 2 days, 60 hours and 216,000 seconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SystemUptime {
    pub seconds: u64,
    pub hours: u64,
    pub days: u64,
    /// For people: the days if there's been a whole one, such as `12 days`,
    /// and otherwise the hours and minutes, such as `3:07 hours`.
    pub uptime: String,
}

impl SystemUptime {
    pub(crate) fn from_seconds(seconds: u64) -> Self {
        let hours = seconds / 3600;
        let days = hours / 24;
        let minutes = seconds / 60 % 60;
        let uptime = match days {
            0 => format!("{hours}:{minutes:02} hours"),
            1 => "1 day".to_string(),
            days => format!("{days} days"),
        };
        Self {
            seconds,
            hours,
            days,
            uptime,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_unit_is_the_whole_of_it() {
        let up = SystemUptime::from_seconds(216_000 + 59);
        assert_eq!((up.seconds, up.hours, up.days), (216_059, 60, 2));
        assert_eq!(up.uptime, "2 days");
    }

    #[test]
    fn it_is_written_for_people_as_facter_writes_it() {
        let written = |seconds| SystemUptime::from_seconds(seconds).uptime;
        assert_eq!(written(0), "0:00 hours");
        assert_eq!(written(5 * 60 + 59), "0:05 hours");
        assert_eq!(written(3 * 3600 + 7 * 60), "3:07 hours");
        assert_eq!(written(24 * 3600 - 1), "23:59 hours");
        assert_eq!(written(24 * 3600), "1 day");
        assert_eq!(written(2 * 24 * 3600 - 1), "1 day");
        assert_eq!(written(12 * 24 * 3600 + 3600), "12 days");
    }
}
