# devtools

The tools every Silica repository shares. Standard library only, and it depends on no other repository.

`workspace.toml`, at the root of the workshop, lists each repository with its commit, where it is cloned if not at its name (`path`), what it needs, which crates it publishes and, for a fork, which files are ours. Every tool here reads that file and nothing else says the same thing twice.

| Command | What it does |
| --- | --- |
| `dev sync [--update] [--branch B] [--group G \| repository]` | Clones what is missing, or one repository and what it needs, each at its pin, or at its branch `B` where it has one. Never moves a clone that is there. |
| `dev pin [--check] [--group G]` | Pins each clone at its `main`, or names every clone that is not its pin and every pin that is not on its `main`. |
| `dev landed [--remote]` | Names every branch, worktree and change that is not on `main`. |
| `dev rules [--strip] [repository]` | No comments and no other interpreter. In a fork, only in our files, which keep the Mozilla licence notice they open with. |
| `dev test [repository]` | Everything one repository must hold by itself: format, lints, tests, rules, `unsafe`, dependencies, documents and, for `idl`, protocols. No guest, no image. |
| `dev check-deps [--group G \| repository]` | Each repository uses only the published crates of those it needs, and reaches into no other. |
| `dev check-unsafe` | `unsafe` only where `spec/UNSAFE_MODULES.md` allows it. |
| `dev check-docs [repository]` | Every document that is named exists, and code shown in one is the code. |
| `dev check-protocols` | Every published protocol keeps its file, its methods and their numbers. |
| `dev get root\|repos\|<setting>\|<repository>` | One value of the workspace, for a script. |

Groups are `core` (the default), `products` and `toolchain`.

A crate that has faster code for a newer processor asks for a second run of its tests there:

```toml
[package.metadata.silica]
test-also-for = "x86-64-v3"
```

## Test

```sh
dev test
```

License: MIT OR Apache-2.0.
