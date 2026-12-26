use crate::bench::{Bench, NO_BASE, git, rust_homes};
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
             [repos.player]\ngroup = \"products\"\ncommit = \"{COMMIT}\"\nneeds = [\"base\", \"engine\"]\n\n\
             [repos.fork]\ngroup = \"toolchain\"\ncommit = \"{COMMIT}\"\n{NO_BASE}upstream = \"https://example.invalid/fork\"\nowned = [\"ours\"]\n"
        ),
    );
    package(&b, "ws/base", "base-rt", "");
    package(&b, "ws/engine", "libsys", "");
    package(&b, "ws/engine/private", "engine-abi", "");
    package(&b, "ws/player", "player", "libsys = { path = \"../engine\" }");
    b.write("ws/image/tools/build.sh", "#!/bin/sh\ntrue\n");
    b.write("ws/fork/theirs/a.rs", "// upstream says why\nfn a() {}\n");
    b.write("ws/fork/ours/b.rs", "fn b() {}\n");
    for repo in ["base", "engine", "image", "player"] {
        repository(&b, repo);
    }
    b.stands("fork");
    b
}

const ALL: [&str; 6] = ["--group", "core", "--group", "products", "--group", "toolchain"];

fn held(b: &Bench, tool: &str) -> crate::bench::Ran {
    b.run(&[&[tool], &ALL[..]].concat())
}

fn refused(b: &Bench, tool: &str, says: &[&str]) {
    let ran = held(b, tool);
    assert_eq!(ran.code, 1, "{tool}: {}", ran.out);
    for s in says {
        assert!(ran.out.contains(s), "{tool}: no {s:?} in {}", ran.out);
    }
}

#[test]
fn a_product_may_not_use_a_crate_another_repository_keeps_private() {
    let b = workspace("relations-private");
    assert_eq!(held(&b, "check-deps").code, 0, "{}", held(&b, "check-deps").out);
    package(
        &b,
        "ws/player",
        "player",
        "engine-abi = { path = \"../engine/private\" }",
    );
    refused(&b, "check-deps", &["player/player", "engine/engine-abi"]);
}

#[test]
fn no_repository_calls_a_tool_of_one_above_it() {
    let b = workspace("relations-calls");
    b.write("ws/player/build.sh", "#!/bin/sh\n\"$WS/image/tools/build.sh\"\n");
    refused(&b, "check-deps", &["player/build.sh:2", "image/tools"]);
}

#[test]
fn a_repository_the_workspace_does_not_list_is_an_error() {
    let b = workspace("relations-unlisted");
    package(&b, "ws/stray", "stray", "");
    repository(&b, "stray");
    refused(&b, "check-deps", &["stray"]);
    assert_eq!(
        b.run(&["check-deps"]).code,
        1,
        "an unlisted repository is wrong in any group"
    );
}

#[test]
fn a_fork_is_held_to_the_rules_where_its_files_are_ours() {
    let b = workspace("relations-fork");
    let ran = held(&b, "rules");
    assert_eq!(ran.code, 0, "{}", ran.out);
    b.write("ws/fork/ours/b.rs", "// why\nfn b() {}\n");
    refused(&b, "rules", &["fork/ours/b.rs:1"]);
}

#[test]
fn a_product_is_held_to_the_interpreter_rule() {
    let b = workspace("relations-interpreter");
    b.write(
        "ws/player/run.sh",
        &format!("#!/bin/sh\n{}3 x\n", ["pyth", "on"].concat()),
    );
    refused(&b, "rules", &["player/run.sh:2"]);
}

#[test]
fn a_fork_keeps_its_licence_notice_and_no_other_comment() {
    let b = Bench::new("rules-notice");
    let fork = "upstream = \"https://x.invalid/engine\"\nowned = [\"ours\"]\n";
    b.lists(&[("engine", fork), ("os", "")]);
    let (open, close) = (["/", "*"].concat(), ["*", "/"].concat());
    let notice = format!(
        "{open} This Source Code Form is subject to the terms of the Mozilla Public\n * License, v. 2.0. If a copy of the MPL was not distributed with this\n * file, You can obtain one at https://mozilla.org/MPL/2.0/. {close}\n\n"
    );
    let code = "pub fn a() {}\n";
    for repo in ["engine", "os"] {
        b.write(&format!("ws/{repo}/ours/a.rs"), &format!("{notice}{code}"));
        git(&b.at(&format!("ws/{repo}")), &["init", "-q"]);
    }
    b.stands("engine");
    let judged = |repo: &str| b.run(&["rules", repo]);
    assert_eq!(judged("engine").code, 0, "{}", judged("engine").out);
    assert_eq!(judged("os").code, 1, "a repository of ours has no such notice");
    let remark = ["/", "/ why\n"].concat();
    for (text, why) in [
        (format!("{notice}{remark}{code}"), "a comment after it"),
        (format!("{code}{notice}"), "a notice that opens no file"),
        (format!("{}{code}", notice.replace("Mozilla", "Other")), "another text"),
        (
            format!("{}{code}", notice.replace(&close, &format!("and more {close}"))),
            "a remark in it",
        ),
    ] {
        b.write("ws/engine/ours/a.rs", &text);
        assert_eq!(judged("engine").code, 1, "{why}: {text}");
    }
    b.write("ws/engine/ours/a.rs", &format!("{notice}{remark}{code}"));
    assert_eq!(b.run(&["rules", "--strip", "engine"]).code, 0);
    let left = fs::read_to_string(b.at("ws/engine/ours/a.rs")).unwrap();
    assert_eq!(left, format!("{notice}{code}"));
}

const LICENCE: &str = "Copyright 2026 The Engine Authors\n\nLicensed under the Engine License, Version 2.0, <LICENSE or\nhttps://engine.invalid/LICENSE>, at your option.";

fn slashed(text: &str) -> String {
    text.lines()
        .map(|l| format!("{}\n", format!("// {l}").trim_end()))
        .collect()
}

fn forks(name: &str) -> Bench {
    let mut b = Bench::new(name);
    b.env = rust_homes();
    let fork = |more: &str| format!("upstream = \"https://x.invalid/theirs\"\n{more}");
    b.lists(&[
        ("compiler", &fork("")),
        ("browser", &fork("owned = [\"components/net/chrome.rs\"]\n")),
        ("image", ""),
    ]);
    b.write(
        "ws/spec/UNSAFE_MODULES.md",
        "| Repo | Path | Why |\n| --- | --- | --- |\n",
    );
    for file in [
        "compiler/library/std/src/sys/pal/silica/mod.rs",
        "compiler/compiler/spec/amd64_projectsilica_silica.rs",
        "browser/third_party/winit/src/platform/silica.rs",
        "browser/third_party/winit/src/platform/unix.rs",
        "browser/components/net/chrome.rs",
        "browser/support/Silica.cpp",
        "image/tools/build.sh",
    ] {
        b.write(&format!("ws/{file}"), "\n");
    }
    for file in ["compiler/library/std/src/lib.rs", "browser/components/net/lib.rs"] {
        b.write(
            &format!("ws/{file}"),
            &format!("{}{}\n", slashed("why"), ["un", "safe { a() }"].concat()),
        );
        b.write(
            &format!("ws/{}/README.md", file.split('/').next().unwrap()),
            "[gone](GONE.md)\n",
        );
    }
    b.stands("compiler");
    b.stands("browser");
    git(&b.at("ws/image"), &["init", "-q"]);
    b
}

#[test]
fn a_comment_in_a_file_of_ours_is_found_in_every_fork() {
    let b = forks("relations-named");
    for (repo, file) in [
        ("compiler", "library/std/src/sys/pal/silica/mod.rs"),
        ("compiler", "compiler/spec/amd64_projectsilica_silica.rs"),
        ("browser", "third_party/winit/src/platform/silica.rs"),
        ("browser", "components/net/chrome.rs"),
        ("browser", "support/Silica.cpp"),
    ] {
        let judged = || b.run(&["rules", repo]);
        assert_eq!(judged().code, 0, "{}", judged().out);
        b.write(&format!("ws/{repo}/{file}"), "int a; // why\n");
        let ran = judged();
        assert_eq!(
            (ran.code, ran.out.matches("ERROR:").count()),
            (1, 1),
            "{file}: {}",
            ran.out
        );
        assert!(ran.out.contains(&format!("{repo}/{file}:1")), "{}", ran.out);
        b.write(&format!("ws/{repo}/{file}"), "\n");
    }
}

#[test]
fn what_the_workspace_calls_ours_is_there() {
    let b = forks("relations-gone");
    git(&b.at("ws/browser"), &["rm", "-q", "components/net/chrome.rs"]);
    let ran = b.run(&["rules", "browser"]);
    let says = "ERROR: rules: browser has no components/net/chrome.rs, which workspace.toml names\n";
    assert_eq!((ran.code, ran.out.as_str()), (1, says));
}

#[test]
fn every_check_holds_a_fork_where_its_files_are_ours() {
    let b = forks("relations-checks");
    let raw = ["fn a() { un", "safe { b() } }\n"].concat();
    for (tool, text, says) in [
        ("rules", "fn a() {} // why\n", ":1: fn a"),
        ("check-unsafe", raw.as_str(), " has unsafe code"),
        ("check-docs", "[gone](GONE.md)\n", ":1: names GONE.md"),
        ("check-deps", "../image/tools/build.sh\n", ":1 reaches image/tools"),
    ] {
        for repo in ["compiler", "browser"] {
            let file = if tool == "check-docs" {
                "README.silica.md"
            } else {
                "silica.rs"
            };
            let judged = || b.run(&[tool, repo]);
            assert_eq!(judged().code, 0, "{tool} {repo}: {}", judged().out);
            b.write(&format!("ws/{repo}/src/{file}"), text);
            let ran = judged();
            let found = ran.out.contains(&format!("{repo}/src/{file}{says}"));
            assert!(ran.code == 1 && found, "{tool} {repo}: {}", ran.out);
            assert_eq!(ran.out.matches("ERROR:").count(), 1, "{tool} {repo}: {}", ran.out);
            fs::remove_file(b.at(&format!("ws/{repo}/src/{file}"))).unwrap();
        }
    }
}

#[test]
fn whoever_is_cloned_is_judged_for_what_it_uses_unless_a_group_is_named() {
    let b = workspace("relations-default");
    let ran = b.run(&["check-deps"]);
    assert_eq!(
        (ran.code, ran.out.as_str()),
        (0, "CHECK-DEPS: OK (base engine image player fork)\n")
    );
    b.write("ws/fork/ours/a.sh", "../image/tools/build.sh\n");
    let ran = b.run(&["check-deps"]);
    assert!(
        ran.code == 1 && ran.out.contains("fork/ours/a.sh:1 reaches image/tools"),
        "{}",
        ran.out
    );
    git(&b.at("ws/fork"), &["config", "core.sparseCheckout", "true"]);
    let ran = b.run(&["check-deps"]);
    assert_eq!(
        (ran.code, ran.out.as_str()),
        (0, "CHECK-DEPS: OK (base engine image player)\n"),
        "a part of a repository is judged in its own clone"
    );
    assert_eq!(b.run(&["check-deps", "fork"]).code, 1, "unless it is asked for");
    git(&b.at("ws/fork"), &["config", "core.sparseCheckout", "false"]);
    let core = b.run(&["check-deps", "--group", "core"]);
    assert_eq!(
        (core.code, core.out.as_str()),
        (0, "CHECK-DEPS: OK (base engine image)\n")
    );
    fs::remove_dir_all(b.at("ws/player")).unwrap();
    fs::remove_file(b.at("ws/fork/ours/a.sh")).unwrap();
    let ran = b.run(&["check-deps"]);
    assert_eq!(
        (ran.code, ran.out.as_str()),
        (0, "CHECK-DEPS: OK (base engine image fork)\n")
    );
}

#[test]
fn a_call_into_a_repository_above_is_found_however_it_goes_there() {
    let b = workspace("relations-ways");
    let ours = ["project-", "silica"].concat();
    let ways = [
        ("build.sh", "(cd \"$WS/image\" && cargo build)\n".to_string(), "image"),
        ("build.sh", "cd ../image\n".into(), "image"),
        ("build.sh", "cd ${WS}/image; make\n".into(), "image"),
        ("build.sh", "./image/tools/build.sh\n".into(), "image/tools"),
        (
            ".github/workflows/ci.yml",
            format!("run: git clone https://github.com/{ours}/image.git\n"),
            "image",
        ),
        (
            ".github/workflows/ci.yml",
            format!("repository: {ours}/image\n"),
            "image",
        ),
        (
            ".github/workflows/ci.yml",
            "run: ./image/tools/build.sh\n".into(),
            "image/tools",
        ),
    ];
    let mut missed = Vec::new();
    for (file, text, what) in &ways {
        b.write(&format!("ws/player/{file}"), text);
        let ran = b.run(&["check-deps", "player"]);
        let found = ran
            .out
            .lines()
            .any(|l| l.starts_with("ERROR") && l.contains(&format!("player/{file}:1")) && l.contains(what));
        if ran.code != 1 || !found {
            missed.push(format!("{text}{}", ran.out));
        }
        fs::remove_file(b.at(&format!("ws/player/{file}"))).unwrap();
    }
    assert!(missed.is_empty(), "missed:\n{}", missed.join("\n"));
    for (file, text) in [
        (
            ".github/workflows/ci.yml",
            format!("uses: {ours}/.github/{}/alone.yml@main\n", ".github/workflows"),
        ),
        (".github/workflows/ci.yml", format!("repository: {ours}/engine\n")),
        (
            "build.sh",
            "cd \"$WS/engine\"; an image; cd images; echo \"$WS/images\"\n".into(),
        ),
    ] {
        b.write(&format!("ws/player/{file}"), &text);
        let ran = b.run(&["check-deps", "player"]);
        assert_eq!(ran.code, 0, "{text}{}", ran.out);
        fs::remove_file(b.at(&format!("ws/player/{file}"))).unwrap();
    }
}

#[test]
fn a_file_of_ours_may_open_with_the_licence_that_upstreams_file_beside_it_opens_with() {
    let b = forks("rules-licence");
    let code = "fn a() {}\n";
    let judged = || b.run(&["rules", "browser"]);
    let ours = |text: &str| b.write("ws/browser/third_party/winit/src/platform/silica.rs", text);
    let theirs = |text: &str| b.write("ws/browser/third_party/winit/src/platform/unix.rs", text);
    let said = slashed(LICENCE);
    ours(&format!("{said}\n{code}"));
    assert_eq!(judged().code, 1, "no file of upstream's says so: {}", judged().out);
    theirs(&format!(
        "{}\n{}{code}",
        slashed(&LICENCE.replace("2026", "2019")),
        slashed("what this does")
    ));
    assert_eq!(judged().code, 0, "{}", judged().out);
    let block = format!("/*\n{LICENCE}\n*/\n");
    theirs(&format!("{block}\n{code}"));
    assert_eq!(judged().code, 0, "{}", judged().out);
    for (text, why) in [
        (
            format!("{said}\n{}{code}", slashed("what this does")),
            "a comment after it",
        ),
        (
            format!("{}{said}\n{code}", slashed("what this does")),
            "a comment before it",
        ),
        (format!("{said}{}\n{code}", slashed("what this does")), "a remark in it"),
        (format!("{code}{said}"), "a notice that opens no file"),
        (format!("//\n\n{code}"), "a comment that says nothing"),
        (
            format!("{}\n{code}", slashed(&LICENCE.replace("Engine", "Other"))),
            "another licence",
        ),
    ] {
        ours(&text);
        assert_eq!(judged().code, 1, "{why}: {text}");
    }
    ours(&format!("{said}\n{}{code}", slashed("what this does")));
    assert_eq!(b.run(&["rules", "--strip", "browser"]).code, 0);
    let left = fs::read_to_string(b.at("ws/browser/third_party/winit/src/platform/silica.rs")).unwrap();
    assert_eq!(left, format!("{said}\n{code}"));
    b.write("ws/image/unix.rs", &format!("{said}\n{code}"));
    b.write("ws/image/silica.rs", &format!("{said}\n{code}"));
    assert_eq!(
        b.run(&["rules", "image"]).code,
        1,
        "a repository of ours has no such notice"
    );
}

#[test]
fn what_a_forks_test_runner_reads_is_no_comment() {
    let b = forks("rules-directives");
    let judged = || b.run(&["rules", "compiler"]);
    let runs = "// REQUIRES: x86\n// RUN: %clang %s | FileCheck %s --check-prefix=PIE\n// RUN: %clang %s | FileCheck %s -check-prefixes=ONE,TWO\n";
    let reads = "// PIE: \"-pie\"\n// PIE-NOT: \"-lm\"\n// ONE-SAME: a\nint a;\n// TWO-NEXT: b\n";
    let file = "ws/compiler/test/silica.c";
    b.write(file, &format!("{runs}{reads}"));
    assert_eq!(judged().code, 0, "{}", judged().out);
    for (text, line) in [
        (format!("{runs}{reads}// Check that it links.\n"), 9),
        (format!("{runs}{reads}// NOTE: it links\n"), 9),
        (format!("{runs}{reads}// PIE-BECAUSE: it links\n"), 9),
        (format!("{runs}int a; // PIE\n"), 4),
        ("// CHECK: nothing runs this\nint a;\n".to_string(), 1),
    ] {
        b.write(file, &text);
        let ran = judged();
        assert_eq!(
            (ran.code, ran.out.matches("ERROR:").count()),
            (1, 1),
            "{text}{}",
            ran.out
        );
        assert!(
            ran.out.contains(&format!("compiler/test/silica.c:{line}: ")),
            "{text}{}",
            ran.out
        );
    }
    b.write(file, &format!("{runs}{reads}// why\n"));
    assert_eq!(b.run(&["rules", "--strip", "compiler"]).code, 0);
    assert_eq!(fs::read_to_string(b.at(file)).unwrap(), format!("{runs}{reads}"));
    b.write("ws/image/a.c", &format!("{runs}{reads}"));
    assert_eq!(b.run(&["rules", "image"]).code, 1, "no repository of ours is tested so");
}

#[test]
fn what_is_built_for_silica_poses_as_no_other_system() {
    let mut b = Bench::new("relations-purity");
    b.env = rust_homes();
    b.lists(&[
        ("kernel", ""),
        ("os", ""),
        ("gpu", "group = \"products\"\n"),
        (
            "mlibc",
            "group = \"toolchain\"\nupstream = \"https://x.invalid/mlibc\"\nowned = [\"tools\"]\n",
        ),
    ]);
    let repos = ["kernel", "os", "gpu", "mlibc"];
    for repo in repos {
        b.write(&format!("ws/{repo}/README.md"), "x86_64-unknown-none\n");
        git(&b.at("ws").join(repo), &["init", "-q"]);
    }
    let at = |repo: &str, file: &str| format!("ws/{repo}/{file}");
    b.write(&at("gpu", "README.md"), "\n");
    let judged = |args: &[&str]| b.run(&[&["check-target-purity"], args].concat());
    let all = judged(&[]);
    assert_eq!((all.code, all.out.as_str()), (0, "CHECK-TARGET-PURITY: OK\n"));
    let linux = "-D__linux__\n";
    let home = concat!("cd /home", "/somebody/x\n");
    let mut missed = Vec::new();
    for (repo, file, text, says) in [
        ("gpu", "tools/build.sh", linux, "defines another system's macro"),
        ("gpu", "patches/mesa/a.patch", linux, "defines another system's macro"),
        (
            "gpu",
            "src/a.c",
            "open(\"/dev/null\")\n",
            "names a path of another system",
        ),
        ("gpu", "tools/fetch.sh", "git clone x\n", "fetches while it builds"),
        ("mlibc", "tools/a.rs", "\"x-unknown-none\"\n", "poses as no system"),
        ("mlibc", "test/silica.c", "a x-unknown-none\n", "poses as no system"),
        (
            "mlibc",
            "sysdeps/silica/a.c",
            "/etc/hosts\n",
            "names a path of another system",
        ),
        ("os", "tools/toolchain.sh", linux, "defines another system's macro"),
        ("os", "src/a.rs", home, "names somebody's home directory"),
        (
            "kernel",
            "targets/amd64.json",
            "",
            "describes a target outside the compiler",
        ),
    ] {
        b.write(&at(repo, file), text);
        let line = if text.is_empty() { String::new() } else { ":1".into() };
        for args in [&[][..], &[repo]] {
            let ran = judged(args);
            let found = ran
                .out
                .starts_with(&format!("ERROR: check-target-purity: {repo}/{file}{line} {says}"));
            if ran.code != 1 || !found || ran.out.lines().count() != 1 {
                missed.push(format!("{repo}/{file} {args:?}: {}", ran.out));
            }
        }
        fs::remove_file(b.at(&at(repo, file))).unwrap();
    }
    assert!(missed.is_empty(), "{}", missed.join("\n"));
    for (repo, file, text) in [
        ("gpu", "patches/mesa/a.patch", "--- /dev/null\n"),
        ("gpu", "tools/build.sh", "a >/dev/null\n"),
        ("gpu", "vendor/a.sh", linux),
        ("mlibc", "tests/silica/a.c", "open(\"/dev/null\")\n"),
        ("mlibc", "sysdeps/linux/a.c", linux),
        ("mlibc", "scripts/silica/a.rs", linux),
        ("mlibc", "test/silica.c", "// RUN: a --target=x-unknown-none\n"),
        ("os", "src/a.rs", linux),
    ] {
        b.write(&at(repo, file), text);
        let ran = judged(&[]);
        assert_eq!(ran.code, 0, "{file}: {}", ran.out);
        fs::remove_file(b.at(&at(repo, file))).unwrap();
    }
    b.write(&at("mlibc", "sysdeps/silica/include/a.h"), "\n");
    let link = b.at(&at("mlibc", "sysdeps/silica/include/b.h"));
    std::os::unix::fs::symlink("../../linux/include/b.h", &link).unwrap();
    let ran = judged(&["mlibc"]);
    assert!(
        ran.code == 1 && ran.out.contains("is another system's header"),
        "{}",
        ran.out
    );
    fs::remove_file(&link).unwrap();
    b.write("ws/target/sysroot-amd64/lib/libm.a", "");
    let ran = judged(&[]);
    assert!(
        ran.code == 1 && ran.out.contains("libm.a is an empty library"),
        "{}",
        ran.out
    );
    assert_eq!(judged(&["gpu"]).code, 0, "one repository answers for itself");
}

#[test]
fn a_repository_is_reached_where_it_is_cloned() {
    let b = Bench::new("relations-place");
    b.lists(&[("mid", ""), (".github", "path = \"ci\"\n")]);
    let place = ["ci/", "actions"].concat();
    b.write(&format!("ws/{place}/run.sh"), "true\n");
    for repo in ["mid", "ci"] {
        fs::create_dir_all(b.at("ws").join(repo)).unwrap();
        git(&b.at("ws").join(repo), &["init", "-q"]);
    }
    b.write("ws/mid/tools/a.sh", &["..", "/.github/actions\n"].concat());
    assert_eq!(b.run(&["check-deps"]).code, 0, "a workflow of its own");
    b.write("ws/mid/tools/a.sh", &format!("\"$WS/{place}/run.sh\"\n"));
    let ran = b.run(&["check-deps"]);
    assert!(
        ran.code == 1 && ran.out.contains(&format!("reaches {place}")),
        "{}",
        ran.out
    );
}
