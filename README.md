# devtools

The tools every Silica repository shares. Standard library only, and it depends on no other repository.

`workspace.toml`, at the root of the workshop, lists each repository with its commit, what it needs, which crates it publishes and, for a fork, which files are ours. Every tool here reads that file and nothing else says the same thing twice.

| Command | What it does |
| --- | --- |
| `dev sync [--update] [--branch B] [--group G]` | Clones what is missing, each at its pin, or at its branch `B` where it has one. Never moves a clone that is there. |
| `dev pin [--check] [--group G]` | Pins each clone at its `main`, or names every clone that is not its pin. |
| `dev landed [--remote]` | Names every branch, worktree and change that is not on `main`. |
| `dev rules [--strip] [repository]` | No comments and no other interpreter. In a fork, only in our files. |
| `dev check-deps` | Each repository uses only the published crates of those it needs, and reaches into no other. |
| `dev check-unsafe` | `unsafe` only where `spec/UNSAFE_MODULES.md` allows it. |
| `dev check-docs` | Every document that is named exists, and code shown in one is the code. |
| `dev get root\|repos\|<setting>\|<repository>` | One value of the workspace, for a script. |

Groups are `core` (the default), `products` and `toolchain`.

## Test

```sh
cargo test --locked --offline
```

License: MIT OR Apache-2.0.
