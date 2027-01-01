//! What Linux, a Mac and the BSDs say of their mounts the same way, which is
//! facter's way.

use crate::mountpoints::Space;

/// How much a filesystem holds and how full it is, from its sizes in bytes.
/// `whole` is what `used_bytes` is a part of, for how full it is.
pub(crate) fn space(size_bytes: u64, available_bytes: u64, used_bytes: u64, whole: u64) -> Space {
    Space {
        size_bytes,
        available_bytes,
        used_bytes,
        capacity: capacity(used_bytes, whole),
        size: for_people(size_bytes),
        available: for_people(available_bytes),
        used: for_people(used_bytes),
    }
}

/// How full something is, as facter writes it: to two places, unless it's
/// full or empty.
fn capacity(used: u64, whole: u64) -> String {
    if used == whole {
        "100%".to_string()
    } else if used > 0 {
        format!("{:.2}%", used as f64 / whole as f64 * 100.0)
    } else {
        "0%".to_string()
    }
}

/// A size as facter writes it for people: to two places, in the largest unit
/// there's one of, such as `1.82 TiB`.
fn for_people(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];

    if bytes < 1024 {
        return format!("{bytes} bytes");
    }
    // How many times 1024 goes into it, which is ten bits at a time.
    let mut unit = (bytes.ilog2() / 10) as usize;
    let mut number = in_unit(bytes, unit);
    // What rounds up to 1024 of one unit is one of the next.
    if number >= 1024.0 && unit < UNITS.len() {
        unit += 1;
        number = 1.0;
    }
    format!("{number:.2} {}", UNITS[unit - 1])
}

/// A size in a unit, rounded to two places.
fn in_unit(bytes: u64, unit: usize) -> f64 {
    let one = 1024_f64.powi(unit as i32);
    (100.0 * bytes as f64 / one).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_full_something_is_is_written_as_facter_writes_it() {
        assert_eq!(capacity(0, 100), "0%");
        assert_eq!(capacity(100, 100), "100%");
        assert_eq!(capacity(1, 3), "33.33%");
        assert_eq!(capacity(4523, 10000), "45.23%");
        assert_eq!(capacity(50, 100), "50.00%");
        // One that holds nothing is as full as it can be.
        assert_eq!(capacity(0, 0), "100%");
    }

    #[test]
    fn a_size_is_written_for_people_as_facter_writes_it() {
        assert_eq!(for_people(0), "0 bytes");
        assert_eq!(for_people(1023), "1023 bytes");
        assert_eq!(for_people(1024), "1.00 KiB");
        assert_eq!(for_people(1536), "1.50 KiB");
        assert_eq!(for_people(1_048_576), "1.00 MiB");
        assert_eq!(for_people(8_589_934_592), "8.00 GiB");
        assert_eq!(for_people(994_662_584_320), "926.35 GiB");
        assert_eq!(for_people(2_000_398_934_016), "1.82 TiB");
        // What rounds up to 1024 of a unit is one of the next.
        assert_eq!(for_people(1_048_575), "1.00 MiB");
        assert_eq!(for_people(u64::MAX), "16.00 EiB");
    }

    #[test]
    fn the_sizes_are_given_in_bytes_and_for_people() {
        let space = space(4096, 1024, 3072, 4096);
        assert_eq!(space.size_bytes, 4096);
        assert_eq!(space.available_bytes, 1024);
        assert_eq!(space.used_bytes, 3072);
        assert_eq!(space.capacity, "75.00%");
        assert_eq!(space.size, "4.00 KiB");
        assert_eq!(space.available, "1.00 KiB");
        assert_eq!(space.used, "3.00 KiB");
    }
}
