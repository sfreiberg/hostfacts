//! Prints every fact about this host as JSON: `cargo run --example facts`.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let facts = hostfacts::gather()?;
    println!("{}", serde_json::to_string_pretty(&facts)?);
    Ok(())
}
