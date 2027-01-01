//! Notes what the command is built from and with, for `hostfacts version`.

use std::error::Error;

use vergen_gitcl::{Build, Emitter, Gitcl, Rustc};

fn main() -> Result<(), Box<dyn Error>> {
    // Everything that ends up in the command, or when it was built would go
    // stale.
    for path in [
        "src",
        "Cargo.toml",
        "../src",
        "../Cargo.toml",
        "../Cargo.lock",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }

    let built = Build::builder().build_timestamp(true).build();
    // Where there's no history to ask, the commit a published copy was made
    // from is taken from what cargo records in it.
    let commit = Gitcl::builder()
        .sha(true)
        .dirty(true)
        .vcs_info_fallback(true)
        .build();
    let compiler = Rustc::builder().semver(true).build();
    // What can't be found out is noted as that, and neither stops the build
    // nor warns of it, as a copy of the source with no history is nothing
    // wrong. `hostfacts version` leaves it out.
    Emitter::default()
        .default_on_error()
        .quiet()
        .add_instructions(&built)?
        .add_instructions(&commit)?
        .add_instructions(&compiler)?
        .emit()?;
    Ok(())
}
