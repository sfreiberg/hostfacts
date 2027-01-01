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
