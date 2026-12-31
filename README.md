# hostfacts

hostfacts reports facts about the machine it runs on: the operating system,
processors, memory, hostname, network addresses and hardware. It's a Rust
library with a command-line tool on top, along the lines of Puppet's
[facter](https://github.com/puppetlabs/facter), and it uses facter's fact
names wherever they make sense.

It's early days. Nothing is published yet, and fact names may still change.

The aim is to support Linux, macOS, Windows, FreeBSD and NetBSD.

## License

MIT. See [LICENSE](LICENSE).
