use super::*;

#[test]
fn the_kernel_is_what_uname_says() {
    let facts = facts();
    let (Some(kernel), Some(release)) = (output_of("uname", &["-s"]), output_of("uname", &["-r"]))
    else {
        return;
    };
    assert_eq!(facts.kernel, kernel);
    assert_eq!(facts.kernelrelease.unwrap(), release);
}

#[test]
fn the_architecture_is_what_uname_says_spelled_one_way() {
    let Some(machine) = output_of("uname", &["-m"]) else {
        return;
    };
    let expected = match machine.as_str() {
        "aarch64" | "arm64" => "arm64",
        "amd64" | "x86_64" => "x86_64",
        other => other,
    };
    assert_eq!(facts().os.architecture.unwrap(), expected);
}

#[test]
fn the_hostname_is_the_systems_short_name() {
    let Some(hostname) = output_of("hostname", &[]) else {
        return;
    };
    let short = hostname.to_lowercase();
    let short = short.split('.').next().unwrap().to_string();
    assert_eq!(facts().networking.hostname.unwrap(), short);
}
