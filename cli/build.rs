//! Notes what the command is built from and with, for `hostfacts version`.

use vergen_gitcl::{Build, Emitter, Gitcl, Rustc};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let built = Build::builder().build_timestamp(true).build();
    let commit = Gitcl::builder().sha(false).build();
    let compiler = Rustc::builder().semver(true).build();
    // What can't be found out, as in a copy of the source with no history,
    // is noted as unknown and doesn't stop the build.
    Emitter::default()
        .add_instructions(&built)?
        .add_instructions(&commit)?
        .add_instructions(&compiler)?
        .emit()?;
    Ok(())
}
