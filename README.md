# hostfacts

hostfacts reports facts about the machine it runs on: the operating system,
processors, memory, hostname, network addresses, hardware and mounted
filesystems. It's a Rust
library with a command-line tool on top, along the lines of Puppet's
[facter](https://github.com/puppetlabs/facter), and it uses facter's fact
names wherever they make sense.

It's early days. Nothing is published yet, and fact names may still change.

It's written for Linux, macOS, Windows, FreeBSD and NetBSD.

## Using the command-line tool

```
cargo run -p hostfacts-cli
```

prints every fact as YAML:

```yaml
kernel: Linux
os:
  name: Ubuntu
  family: Debian
  release:
    full: "24.04"
```

`-o json`, or `--output json`, prints them as JSON. If a format is given more
than once, the last one counts.

Text is quoted wherever it could be taken for a number, such as `"24.04"`. A
reader of the older YAML 1.1, such as Ruby's, takes a few more shapes for
numbers, `1,000` and `02:00` among them. No fact has those shapes today, but an
interface or a service could be named so. JSON has no such doubt.

`hostfacts version` prints the version, the commit it was built from, the Rust
compiler that built it, and when. It takes `-o` too.

Its exit status says how it went:

| Status | Meaning |
|---|---|
| 0 | Everything asked for was printed. |
| 1 | No facts could be gathered. |
| 2 | The arguments made no sense. |
| 3 | Some facts couldn't be gathered, and the rest were printed. |
| 4 | What was asked for couldn't be written out. |
| 141 | Whatever was reading stopped before the end. |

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

## Where it differs from facter

- `os.architecture` spells `x86_64` and `arm64` one way, whatever the system
  calls them.
- FreeBSD reports `processors.threads`, which facter doesn't. Its kernel doesn't
  say how many sockets there are, so `physicalcount` and `cores` are left out,
  and NetBSD reports none of the three.
- Almost nothing is run to find a fact. Where facter runs `lscpu`,
  `lsb_release` or `dhcpcd`, hostfacts reads the files those read, so
  `os.distro` comes from `os-release` and a DHCP server from the client's
  leases. The one exception is a Mac's DHCP server: only root can read its
  leases, so `ipconfig` is asked, as facter asks it, and given two seconds to
  answer.
- A DHCP server is only reported for an address the interface still has, so a
  lease left behind by an earlier setup names none. On Linux it's found for
  systemd-networkd, `dhclient`, `dhcpcd` and older versions of NetworkManager.
  NetworkManager's current client doesn't keep the server in its lease, so a
  host it manages reports no `dhcp`, as with facter.
- An interface's addresses are listed in order, so two runs agree. facter
  lists them as the system does.
- The primary interface is the one the system would leave by to reach another
  network. The kernel is asked, as `ip route get` and `route get` ask it, and
  Windows through `GetBestInterfaceEx`, so this follows every routing rule and
  isn't read from a file. facter reads the default route. Two UDP sockets are
  also pointed at documentation addresses (`192.0.2.1` and `2001:db8::1`) to
  learn which address the host sends from. Nothing is sent through them.
- An interface's `ip` is the address the host sends from, if that's one of its
  own, and otherwise its first. Its `ip6` is never an IPv6 privacy address
  when it has another that reaches as far, as those are replaced about daily.
  facter takes the first of each. Every address is still listed under
  `bindings` and `bindings6`. NetBSD's privacy addresses aren't told apart yet.
- Sizes are given in bytes only.
- `services` lists the installed Windows services. facter has no such fact.
- `mountpoints` gives the size of each filesystem and not how full it is,
  which changes by the minute. It leaves out the kernel's own filesystems and
  those kept in memory, such as `proc` and `tmpfs`. A network share is listed
  without a size, so a server that's gone can't hold the facts up. Windows'
  volumes aren't listed.
- `filesystems` is only on Linux.

## License

MIT. See [LICENSE](LICENSE).
