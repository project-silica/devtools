use crate::bench::{Bench, git, rust_homes};
use std::fs;

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn package(b: &Bench, dir: &str, name: &str, dependencies: &str) {
    b.write(&format!("{dir}/src/lib.rs"), "");
    b.write(
        &format!("{dir}/Cargo.toml"),
        &format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n{dependencies}\n"
        ),
    );
}

fn repository(b: &Bench, repo: &str) {
    let dir = b.at("ws").join(repo);
    fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q"]);
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-qm", "one", "--allow-empty"]);
}

fn workspace(name: &str) -> Bench {
    let mut b = Bench::new(name);
    b.env = rust_homes();
    b.write(
        "ws/workspace.toml",
        &format!(
            "[repos.base]\ngroup = \"core\"\ncommit = \"{COMMIT}\"\npublishes = [\"base-rt\"]\n\n\
             [repos.engine]\ngroup = \"core\"\ncommit = \"{COMMIT}\"\npublishes = [\"libsys\"]\nneeds = [\"base\"]\n\n\
             [repos.image]\ngroup = \"core\"\ncommit = \"{COMMIT}\"\nneeds = [\"base\", \"engine\"]\n\n\
             [repos.media]\ngroup = \"products\"\ncommit = \"{COMMIT}\"\nneeds = [\"base\", \"engine\"]\n\n\
             [repos.fork]\ngroup = \"toolchain\"\ncommit = \"{COMMIT}\"\nupstream = \"https://example.invalid/fork\"\nowned = [\"ours\"]\n"
        ),
    );
    package(&b, "ws/base", "base-rt", "");
    package(&b, "ws/engine", "libsys", "");
    package(&b, "ws/engine/private", "engine-abi", "");
    package(&b, "ws/media", "media", "libsys = { path = \"../engine\" }");
    b.write("ws/image/tools/build.sh", "#!/bin/sh\ntrue\n");
    b.write("ws/fork/theirs/a.rs", "// upstream says why\nfn a() {}\n");
    b.write("ws/fork/ours/b.rs", "fn b() {}\n");
    for repo in ["base", "engine", "image", "media", "fork"] {
        repository(&b, repo);
    }
    b
}

fn refused(b: &Bench, tool: &str, says: &[&str]) {
    let ran = b.run(&[tool]);
    assert_eq!(ran.code, 1, "{tool}: {}", ran.out);
    for s in says {
        assert!(ran.out.contains(s), "{tool}: no {s:?} in {}", ran.out);
    }
}

#[test]
fn a_product_may_not_use_a_crate_another_repository_keeps_private() {
    let b = workspace("relations-private");
    assert_eq!(b.run(&["check-deps"]).code, 0, "{}", b.run(&["check-deps"]).out);
    package(&b, "ws/media", "media", "engine-abi = { path = \"../engine/private\" }");
    refused(&b, "check-deps", &["media/media", "engine/engine-abi"]);
}

#[test]
fn no_repository_calls_a_tool_of_one_above_it() {
    let b = workspace("relations-calls");
    b.write("ws/media/build.sh", "#!/bin/sh\n\"$WS/image/tools/build.sh\"\n");
    refused(&b, "check-deps", &["media/build.sh:2", "image/tools"]);
}

#[test]
fn a_repository_the_workspace_does_not_list_is_an_error() {
    let b = workspace("relations-unlisted");
    package(&b, "ws/stray", "stray", "");
    repository(&b, "stray");
    refused(&b, "check-deps", &["stray"]);
}

#[test]
fn a_fork_is_held_to_the_rules_where_its_files_are_ours() {
    let b = workspace("relations-fork");
    let ran = b.run(&["rules"]);
    assert_eq!(ran.code, 0, "{}", ran.out);
    b.write("ws/fork/ours/b.rs", "// why\nfn b() {}\n");
    refused(&b, "rules", &["fork/ours/b.rs:1"]);
}

#[test]
fn a_product_is_held_to_the_interpreter_rule() {
    let b = workspace("relations-interpreter");
    b.write(
        "ws/media/run.sh",
        &format!("#!/bin/sh\n{}3 x\n", ["pyth", "on"].concat()),
    );
    refused(&b, "rules", &["media/run.sh:2"]);
}
