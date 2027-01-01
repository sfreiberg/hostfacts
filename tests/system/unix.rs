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
    assert_eq!(root.device, fields[0]);
    let blocks: u64 = fields[1].parse().unwrap();
    assert_eq!(root.size_bytes.unwrap() / 1024, blocks);
    assert!(!root.filesystem.is_empty());
}

#[test]
fn every_mount_listed_is_at_a_path_and_holds_something() {
    for (path, mountpoint) in facts().mountpoints.unwrap() {
        assert!(path.starts_with('/'), "{path}");
        assert!(!mountpoint.filesystem.is_empty(), "{path}");
        assert_ne!(mountpoint.size_bytes, Some(0), "{path}");
    }
}
