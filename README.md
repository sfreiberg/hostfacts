# hostfacts

> **This is an experiment.** hostfacts is my attempt to find out what an old,
> well-worn tool (Puppet's facter, in this case) looks like when it's rebuilt
> from nothing, in Rust, with an AI doing much of the typing. It works on my
> machines. It hasn't been run in anger anywhere else, fact names may still
> change, and I wouldn't build anything important on it yet.
>
> If that sounds like something you'd want to work on too, open an issue or
> find me on GitHub ([@sfreiberg](https://github.com/sfreiberg)).

hostfacts reports facts about the machine it runs on: the operating system,
processors, memory, hostname, network addresses, hardware, mounted
filesystems, whether it's a virtual machine and how long it's been up. It's a Rust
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

`-q`, or `--query`, takes a filter that picks facts out. It's written in
[jq](https://jqlang.org)'s language:

```
$ hostfacts -q .os.name
Ubuntu
$ hostfacts -q '.networking.interfaces | keys'
- eth0
- lo
$ hostfacts -o json -q '.networking.interfaces | to_entries[] | select(.value.mtu > 1500) | .key'
"lo"
```

A name with a dot or a space in it is quoted, as in
`.networking.interfaces."eth0.100".ip`. `-r`, or `--raw-output`, prints text
that's picked out as it is, without the quotes a format would put on it, which
is what a shell script wants:

```
major=$(hostfacts -r -q .os.release.major)
```

With `-r`, what's printed is lines for a shell, with no `---` between them, so
it isn't YAML to read back.

A fact that isn't there is picked out as `null`, and that's still success.
`-e`, or `--exit-status`, makes the status 6 when the last thing picked out is
`null` or `false`, or nothing is picked out at all, so a script can tell:

```
if major=$(hostfacts -e -r -q .os.release.major); then
```

A filter can't reach past what it's given. It has no `env` or `$ENV` to read
the environment, no `now`, `localtime` or `strptime` to read the clock and the
timezone, no `halt` to end the program, and no `input` to read anything more,
so what it gives depends on the facts alone. What it picks out can be lists and
objects up to 20 deep, one in another, or as deep as `--max-depth` says, up to
100.

The filters are run by [jaq](https://github.com/01mf02/jaq), which differs
from jq in some smaller ways that its own page lists.

`hostfacts version` prints the version, the commit it was built from, the Rust
compiler that built it, and when. It takes `-o`, `-q`, `-r` and `-e` too, so
`hostfacts version -r -q .commit` prints the commit alone.

Its exit status says how it went:

| Status | Meaning |
|---|---|
| 0 | Everything asked for was printed. |
| 1 | No facts could be gathered. |
| 2 | The arguments or the filter made no sense. |
| 3 | Some facts couldn't be gathered, and the rest were printed. |
| 4 | What was asked for couldn't be written out. |
| 5 | The filter failed on these facts. |
| 6 | With `--exit-status`, the filter picked out nothing, or `null` or `false` last. |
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
- `virtual` and `is_virtual` are told without running anything: from the
  kernel's own files on Linux, a `sysctl` on a Mac, FreeBSD and NetBSD, and
  the maker and model on Windows. facter also runs `virt-what`, `vmware` and
  `lspci` where they're installed. The few kinds only `virt-what` tells, such
  as `zlinux`, are never reported.
- On Linux and Windows, a machine its maker's name doesn't tell is asked of
  its processor, which on a PC says what hypervisor provides it. That tells
  KVM from QEMU without it, and names a machine of KVM's that a hosting
  company has given its own name, which facter has for `physical` on Windows.
  A processor that nothing provides is a physical machine's.
- On Linux, where the processor can't say, as on Arm, the machine's
  description of itself is read for what it's a guest of, and then the PCI
  devices, from `/sys` where `lspci` reads them. A machine QEMU made that has
  none of KVM's is `qemu`. Google's devices aren't looked for, as its machines
  are known by their firmware first.
- A `QEMU Virtual Machine`, which is what QEMU calls one on Arm without KVM,
  is `qemu`. facter has it for `hyperv`.
- A virtual machine or container whose kind nothing says is `generic`, which
  is FreeBSD's word for one, where facter has `physical` or the machine the
  container is on. That's a hypervisor or a container of a kind that isn't
  known here, and on a Mac one the kernel says is a guest, such as any on
  Apple's own hypervisor. A Mac on VMware or Parallels is known by its model.
  facter also tells VirtualBox by its firmware and older versions of
  Parallels by their network card, which aren't read, so those are `generic`
  too.
- Windows's own Linux is `wsl`, which is systemd's name for it, as facter has
  none.
- The same machine can be a different kind on Linux and on Windows, as in
  facter, whose rules for the two this follows: Nutanix's is `ahv` on Windows
  and `kvm` on Linux, OpenStack's `openstack` and `kvm`, and Xen's `xen` and
  `xenu` or `xenhvm`.
- A container is also known by what systemd and Podman note of it under
  `/run`, so it's told for one whoever asks. facter reads only what the first
  process is told, which takes root. A container in a Kubernetes pod shows
  nothing of itself and is taken for its host, as in facter.
- Xen's first domain, `xen0`, is the one Xen lets control the others. facter
  takes any domain with the device they're run through for it. On FreeBSD and
  NetBSD the kernel calls every domain the same, so the first is `xenu` too.
- `hypervisors` is on Linux and Windows only, as in facter. It follows from
  the kind of machine `virtual` tells, where facter's rules for each entry
  are its own. So a machine Microsoft made is only in `hyperv` if it's a
  virtual one, and a machine is in `kvm` if its kind is one KVM is behind,
  which counts Nutanix's, oVirt's and Red Hat's. On Linux a container, or the
  host of OpenVZ's or Linux-VServer's, is listed with the hypervisor of the
  machine it's on.
- In `hypervisors`, Docker's `id` is the container's alone, where facter has
  whatever follows it in the control group's path. Xen's `privileged` is left
  out where Xen doesn't say, and a Windows guest of Xen is always `hvm`.
  VirtualBox's and VMware's versions aren't read yet, and facter's `xen`
  fact, which lists the domains, isn't there.
- One of Amazon's machines that's a whole machine to itself, such as
  `c5.metal`, is `physical`. facter has every one of Amazon's as `kvm`. One
  of Google's that's a whole machine is still `gce`, as in facter.
- LXC is told by a control group under `/lxc/`. facter's rule for it never
  matches what the kernel writes.
- On FreeBSD, VirtualBox is `virtualbox` as it is elsewhere, where facter has
  the kernel's `vbox`, and a kind the kernel names that isn't known here is
  `generic`, where facter passes the name on. NetBSD's kinds are given
  facter's names from other systems, as facter doesn't run there.
- `timezone` is asked of the system's own record of its zones. It's the
  short name as it is now, so it changes when the clocks do, as in facter.
- `system_uptime` is asked of the kernel. facter runs `cat`, `sysctl` or
  `uptime` for it. On Linux it's how long ago the first process started,
  which in a container is how long the container has been up. facter gives
  that for Docker's containers alone, by running `ps`, and the machine's
  uptime for every other kind.
- A few facts are different every time they're gathered: `system_uptime`,
  and how full each of the `mountpoints` is. They're gathered with the rest,
  as in facter. Whoever keeps facts to see what has changed decides what to
  make of those.
- Memory is given in bytes only.
- `services` lists the installed Windows services. facter has no such fact.
- In `mountpoints`, a filesystem on Linux gets a second to say how full it
  is, and one that doesn't is given as holding nothing. facter waits, and a
  share whose server is gone never answers.
- In `mountpoints`, Linux's `/dev/root` is given as the device the kernel was
  started from when that's a path. facter also looks one up from a `PARTUUID`.

## License

MIT. See [LICENSE](LICENSE).
