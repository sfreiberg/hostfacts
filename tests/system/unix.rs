use super::*;

#[test]
fn the_kernel_is_what_uname_says() {
    let facts = facts();
    let kernel = output_of("uname", &["-s"]);
    let release = output_of("uname", &["-r"]);
    assert_eq!(facts.kernel, kernel);
    assert_eq!(facts.kernelrelease.unwrap(), release);
}

#[test]
fn the_architecture_is_what_uname_says_spelled_one_way() {
    let machine = output_of("uname", &["-m"]);
    let expected = match machine.as_str() {
        "aarch64" | "arm64" => "arm64",
        "amd64" | "x86_64" => "x86_64",
        other => other,
    };
    assert_eq!(facts().os.architecture.unwrap(), expected);
}

#[test]
fn the_hostname_is_the_systems_short_name() {
    let hostname = output_of("hostname", &[]);
    let short = hostname.to_lowercase();
    let short = short.split('.').next().unwrap().to_string();
    assert_eq!(facts().networking.hostname.unwrap(), short);
}

#[test]
fn the_root_is_mounted_as_df_says() {
    // Such as `/dev/sda1  41152736  9876543  31276193  25%  /`, under a line
    // that heads the columns, with sizes in blocks of 1024 bytes.
    let printed = output_of("df", &["-P", "-k", "/"]);
    let fields: Vec<&str> = printed.lines().last().unwrap().split_whitespace().collect();
    let mountpoints = facts().mountpoints.unwrap();
    let root = &mountpoints["/"];
    // `df` doesn't say which device Linux's `/dev/root` stands for.
    if fields[0] != "/dev/root" {
        assert_eq!(root.device, fields[0]);
    }
    assert!(!root.filesystem.is_empty());
    // Some filesystems share their room with others and change size as those
    // fill, so it's as `df` says to within a part in a hundred.
    let said: u64 = fields[1].parse::<u64>().unwrap() * 1024;
    let size = root.space.size_bytes;
    assert!(size.abs_diff(said) <= said / 100, "{size} and {said}");
}

#[test]
fn every_mount_listed_is_at_a_path_and_no_fuller_than_full() {
    for (path, mountpoint) in facts().mountpoints.unwrap() {
        assert!(path.starts_with('/'), "{path}");
        assert!(!mountpoint.filesystem.is_empty(), "{path}");
        let space = mountpoint.space;
        assert!(space.used_bytes <= space.size_bytes, "{path}");
        assert!(space.capacity.ends_with('%'), "{path}");
    }
}

#[test]
fn the_load_is_averaged_over_three_lengths_of_time() {
    let load = facts().load_averages.unwrap();
    for average in [load.one, load.five, load.fifteen] {
        assert!(average.is_finite() && average >= 0.0, "{average}");
    }
}
