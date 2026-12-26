# devtools

The tools every Silica repository shares. Standard library only, and it depends on no other repository.

`workspace.toml`, at the root of the workshop, lists each repository with its commit, where it is cloned if not at its name (`path`), what it needs and which crates it publishes. Every tool here reads that file and nothing else says the same thing twice.

In a fork (`upstream`), a file is ours if its path names Silica, or if `owned` lists it. Every check holds those files and leaves upstream's alone. `base` is the commit of its upstream that the fork stands on, and moves when upstream is merged. A file that `base` does not have must be ours, or lie in a place `taken` lists for what somebody else wrote and we brought in; `dev rules` names every other one.

| Command | What it does |
| --- | --- |
| `dev sync [--update] [--branch B] [--group G \| repository]` | Clones what is missing, or one repository and those it needs that publish a crate, each at its pin, or at its branch `B` where it has one. A fork comes with its `base`. Never moves a clone that is there. |
| `dev pin [--check] [--group G]` | Pins each clone at its `main`, or names every clone that is not its pin and every pin that is not on its `main`. |
| `dev landed [--remote]` | Names every branch, worktree and change that is not on `main`. |
| `dev rules [--strip] [--group G \| repository]` | No comments and no other interpreter. A file of ours in a fork may open with the Mozilla notice, or with the licence that upstream's file beside it opens with, and keeps what the fork's test runner reads (`RUN:`, `CHECK:`, `expected-error`, `//@`). A file nothing can read is an error, and so is one in a fork that nobody answers for. |
| `dev test [repository]` | Everything one repository must hold by itself: all the checks below, format, lints and tests. In a fork, those of each crate of ours that has a lock file of its own. No guest, no image. A mistake in the declaration of a guest test is found here too. |
| `dev test --guest [NAME...\|all]` | Boots the guest tests of these names, all of them, or, without a name, those that are about what differs from the pins. |
| `dev check-deps [--group G \| repository]` | Each repository uses only the published crates of those it needs, and reaches into no other, whatever leads there: a variable, a URL, a link, a patch. What lies in `vendor` is a published crate, or a file whose checksum lies beside it (`SHA256SUMS`). An external crate that an item of `spec/OPEN_WORK.toml` puts before the owner (`crates`) is `OPEN`, every other one that SPEC does not allow an error. |
| `dev check-target-purity [--group G \| repository]` | What is built for Silica poses as no other system, names no path of one and fetches nothing while it builds. |
| `dev check-unsafe [--group G \| repository]` | `unsafe` only where `spec/UNSAFE_MODULES.md` allows it. |
| `dev check-docs [repository]` | Every document that is named exists, and code shown in one is the code. |
| `dev check-protocols` | Every published protocol keeps its file, its methods and their numbers. |
| `dev get root\|repos\|<setting>\|<repository>` | One value of the workspace, for a script. |

`dev test --guest` hands over to the runner that `workspace.toml` names (`guests = "tools/guests.sh"`), so nothing here names the repository it is in. It also takes `--arch amd64\|aarch64\|riscv64\|all`, `--nightly` (the tests that only the night runs, too), `--fresh`, `--plan`, `--names` and `--repo NAME` (with `SILICA_CHANGED_BASE`, what differs is that repository's difference from this commit).

Groups are `core`, `products` and `toolchain`. Without a group or a repository, `sync`, `pin`, `rules` and `check-unsafe` mean `core`; `check-deps`, `check-docs` and `check-target-purity` mean every repository that is cloned whole.

A library or program that only Silica can build says so with `test = false`; its tests stand beside it in `tests/`.

A crate that has faster code for a newer processor asks for a second run of its tests there:

```toml
[package.metadata.silica]
test-also-for = "x86-64-v3"
```

A crate that is built for Silica names the targets:

```toml
[package.metadata.silica]
targets = ["amd64-projectsilica-silica"]
```

`dev test` then lints and builds it for each, with the cargo that `SILICA_CARGO` names. Without that variable it says what it left out (`SKIP`).

## A test in a guest

What needs a running system is declared beside the code it is about, in the `Cargo.toml` of its crate (not in a fork: there, in a crate of ours that uses it). The runner builds the image, boots the machine and judges what it said; there is no script to write.

```toml
[package.metadata.silica.guest.partitions_full_table]
checks = ["partitions"]
words = ["partcheck.partitions=129"]
disks.many = "partitions 128"
machine = ["disk {many}"]
tests = ["partitions.listed_whole", "partitions.size"]
lines = ["partcheck: 129 partitions listed, in {#>=2} parts"]
```

A guest passes when it ends the way it declares and says everything it declares as often as declared. It fails for anything it does not declare: a `TEST` that is not listed, twice or no `PASS`, and any alarm (`ERROR`, `PANIC`, a service that crashed, a device that was refused, a driver that was restarted unasked). It must start its kernel once, with every processor, and, if it ends in order, say `BOOT OK` once and `init: NAME passed` once for the service behind each check.

**Lines** are whole lines, not patterns. `{}` is any text, `{#}` a number, `{#<50}` and `{#>=640}` a number within a bound, `{name}` the same text without spaces in every line that names it, `{{` and `}}` braces. Lines of the machine's second console start with `port: `, those of QEMU's trace with `trace: `, those of a decoded backtrace with `symbolized: `.

| Key | What it says |
| --- | --- |
| `checks` | The checks `init` starts: services with `start = "check:NAME"`. |
| `words` | More words of the kernel's command line. |
| `machine` | The machine, as options of `tools/qemu.sh` without their dashes: `"disk {data}"`, `"net user"`, `"no-iommu"`. `"console-port"` alone keeps the second console. |
| `disks` | Disks by name, for `{name}` elsewhere: `"empty MIB"`, `"data MIB"`, `"partitions COUNT"` or `"image"`, then `, COUNT zeros at BYTE` and `, in memory`. |
| `tests` | The names that must each say `TEST NAME PASS` once; or the line that announces how many did, with the hole `{tests}`. |
| `lines` | Lines that must come, once each, or `{ line = "..", times = N }` with `N`, `"A.."`, `"A..B"` or `"..B"`. |
| `order` | The same, and one after the other. |
| `alarms` | Alarms that belong to this test, in the same form. One among `lines` is a mistake. |
| `never` | Lines that must not come. A program of the image must be able to say them, or they prove nothing. |
| `until` | The line at which the machine is cut off. What it says after it does not count, an alarm does. |
| `ends` | `"in order"` (the usual), `"refused"` (the loader or kernel would not start), `"shut down"`, `"stopped"` (by the program) or `"still running"` (when its time is over). |
| `on`, `type`, `port_type` | `["line", "answer"]`: a command to QEMU, keys, or bytes to the second console when the line comes. A line that never came is a failure. |
| `timeout`, `smp` | Seconds, 60, and processors, 2. |
| `root` | Another root task than `init`. |
| `files`, `drivers`, `services`, `packages` | More of each in the image: files and packages as `name = "path"`, drivers and services as lines of the image's lists. |
| `image`, `profile`, `epoch`, `unattended` | Options of the image builder without their dashes, the image `server` or `desktop`, the rollback epoch, and an image that does not end by itself. |
| `arch` | The machines, `["amd64"]` if not said. |
| `alone` | Runs before the others with the machine to itself, because it measures time. |
| `nightly` | Left out of a change's tests. |
| `also_for` | Crates whose change also needs this test and that nothing else ties to it. The driver of a device that `machine` adds is one: a guest that runs a driver its test does not name fails. |
| `needs_host` | `kvm`, `3d`, `sudo`, or a program that must be installed. Without it the test is skipped, by name and reason. |
| `each` | `each.NAME` is a test of its own: what is said beside it, and this. `{each}` is its name. |
| `program`, `boot` | See below. |

In `each` and `boot` a list is added to the shared one, a single value replaces it. `{image}`, `{dir}` (the test's own directory) and `{crate}` stand wherever a path does.

**A program on the host**, for what one boot cannot show: `program = "NAME"` is `examples/NAME.rs` of the crate, and each machine it may boot is a `boot.GUEST` with the keys above. `tests` beside `program` are what the program itself proves.

```rust
use devtools::guest::Test;

fn main() {
    let number = |text: &str| text.parse::<u64>().expect("a number");
    let mut test = Test::begin();
    let cut = test.boot("cut", &[]).ended();
    let last = number(&cut.last("fscheck: committed {n}")["n"]);
    let next = test.boot("second", &[]).ended();
    assert!(number(&next.held["records"]) > last);
    test.passed("fs.power_cut");
}
```

Every boot is judged as above, whatever the program does with it; `ended` fails with the reason. A declared guest that was never booted, and one whose end the program did not wait for, are failures. `boot` takes values for holes of the declaration (`&[("port", "10022")]`; `image` boots that image), `until` waits for a line, `stop` ends the machine, `pieces` has what images are made of, `port` finds a free port. A test-wide disk is made once and kept between boots.

**Which tests a change needs** follows from the crates: a test is about its own crate, the services its checks start, what those need and control, its drivers, what every guest runs, and all they are built from. A file that is in no crate, a crate that no test is about and a commit that is not there run everything.

## Test

```sh
dev test
```

License: MIT OR Apache-2.0.
