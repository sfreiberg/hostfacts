# hostfacts

hostfacts reports facts about the machine it runs on: the operating system,
processors, memory, hostname, network addresses and hardware. It's a Rust
library with a command-line tool on top, along the lines of Puppet's
[facter](https://github.com/puppetlabs/facter), and it uses facter's fact
names wherever they make sense.

It's early days. Nothing is published yet, and fact names may still change.

It runs on Linux, macOS, Windows, FreeBSD and NetBSD. So far only the library
exists. The command-line tool comes next.

## Using the library

```rust
let facts = hostfacts::gather()?;
println!("{} {}", facts.kernel, facts.os.architecture.unwrap_or_default());
```

`Facts` implements `serde::Serialize`, so it can be written out as JSON or
anything else serde supports. To see everything for the machine you're on:

```
cargo run --example facts
```

## Where it differs from facter

- `os.architecture` is always `x86_64` or `arm64`, whatever the system calls it.
- `processors.models` lists each model once, not once per processor.
- `processors.physicalcount` is the number of sockets on every system. facter
  gives the number of cores on a Mac.
- `processors.physicalcount`, `cores` and `threads` aren't reported on Windows
  yet. Neither facter nor hostfacts reports them on the BSDs.
- Nothing is run to find a fact. Where facter runs `lscpu` or `lsb_release`,
  hostfacts reads the files those read, so `os.distro` comes from `os-release`.
- `networking.interfaces` is a list, because interface names can contain dots.
  `networking.addresses` lists every address the host has.
- Sizes are given in bytes only.
- `services` lists the installed Windows services. facter has no such fact.

## License

MIT. See [LICENSE](LICENSE).
