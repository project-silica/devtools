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
| `dev test [repository]` | Everything one repository must hold by itself: all the checks below, format, lints and tests. In a fork, those of each crate of ours that has a lock file of its own. No guest, no image. |
| `dev check-deps [--group G \| repository]` | Each repository uses only the published crates of those it needs, and reaches into no other, whatever leads there: a variable, a URL, a link, a patch. What lies in `vendor` is a published crate, or a file whose checksum lies beside it (`SHA256SUMS`). An external crate that an item of `spec/OPEN_WORK.toml` puts before the owner (`crates`) is `OPEN`, every other one that SPEC does not allow an error. |
| `dev check-target-purity [--group G \| repository]` | What is built for Silica poses as no other system, names no path of one and fetches nothing while it builds. |
| `dev check-unsafe [--group G \| repository]` | `unsafe` only where `spec/UNSAFE_MODULES.md` allows it. |
| `dev check-docs [repository]` | Every document that is named exists, and code shown in one is the code. |
| `dev check-protocols` | Every published protocol keeps its file, its methods and their numbers. |
| `dev get root\|repos\|<setting>\|<repository>` | One value of the workspace, for a script. |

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

## Test

```sh
dev test
```

License: MIT OR Apache-2.0.
