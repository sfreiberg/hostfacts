# hostfacts

hostfacts reports facts about the machine it runs on: the operating system,
processors, memory, hostname, network addresses and hardware. It's a Rust
library with a command-line tool on top, along the lines of Puppet's
[facter](https://github.com/puppetlabs/facter), and it uses facter's fact
names wherever they make sense.

It's early days. Nothing is published yet, and fact names may still change.

It's written for Linux, macOS, Windows, FreeBSD and NetBSD. So far it has only
been run on macOS, Linux and Windows, and only the library exists. The
command-line tool comes next.

## Using the library

```rust
let facts = hostfacts::gather()?;
println!("{} {}", facts.kernel, facts.os.architecture.unwrap_or_default());
```

`Facts` implements `serde::Serialize`, so it can be written out as JSON or
anything else serde supports.

If the interfaces can't be listed, `networking.interfaces` and the primary
interface's facts are left out, and `facts.errors` says why.

`gather()` asks the resolver for the host's fully qualified name, which can take
up to two seconds. `gather_with(Fqdn::Skip)` doesn't ask, and
`gather_with(Fqdn::Known(name))` takes a name you already have.

To see everything for the machine you're on:

```
cargo run --example facts
```

## Where it differs from facter

- `os.architecture` spells `x86_64` and `arm64` one way, whatever the system
  calls them.
- FreeBSD reports `processors.threads`, which facter doesn't. Its kernel doesn't
  say how many sockets there are, so `physicalcount` and `cores` are left out,
  and NetBSD reports none of the three.
- Nothing is run to find a fact. Where facter runs `lscpu` or `lsb_release`,
  hostfacts reads the files those read, so `os.distro` comes from `os-release`.
- An interface's addresses are listed in order, so two runs agree. facter
  lists them as the system does.
- `networking.dhcp` is left out, as finding the DHCP server means running a
  program or reading a client's own lease files.
- The primary interface is the one the system would send from to reach another
  network, which it works out from its routes. facter reads the default route.
- Sizes are given in bytes only.
- `services` lists the installed Windows services. facter has no such fact.

## License

MIT. See [LICENSE](LICENSE).
