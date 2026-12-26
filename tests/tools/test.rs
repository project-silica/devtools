use crate::bench::{Bench, Ran, git, rust_homes};
use std::fs;

const LOWER: &str = "ws/idl";
const LIB: &str = "pub fn one() -> u32 {\n    1\n}\n\n#[test]\nfn is_one() {\n    assert_eq!(one(), 1);\n}\n";

struct Shop(Bench);

impl Shop {
    fn new(name: &str) -> Shop {
        let mut b = Bench::new(name);
        b.env = rust_homes();
        b.write(
            "ws/spec/UNSAFE_MODULES.md",
            "| Repo | Path | Why |\n| --- | --- | --- |\n",
        );
        b.write("ws/engine/.gitignore", "/target\n");
        b.write(
            "ws/engine/Cargo.toml",
            "[workspace]\nmembers = [\"a\", \"b\"]\nresolver = \"3\"\n",
        );
        for name in ["a", "b"] {
            b.write(&format!("ws/engine/{name}/Cargo.toml"), &package(name, ""));
            b.write(&format!("ws/engine/{name}/src/lib.rs"), LIB);
        }
        b.write(
            "ws/engine/Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"a\"\nversion = \"0.0.0\"\n\n[[package]]\nname = \"b\"\nversion = \"0.0.0\"\n",
        );
        git(&b.at("ws/engine"), &["init", "-q"]);
        Shop(b)
    }

    fn file(&self, path: &str, text: &str) {
        self.0.write(&format!("ws/engine/{path}"), text);
    }

    fn test(&self) -> Ran {
        self.0.run(&["test", "engine"])
    }

    fn passes(&self, tests: usize) -> Ran {
        let ran = self.test();
        let last = ran.out.lines().last().unwrap_or_default().to_string();
        let good = last.starts_with(&format!("TEST: OK (engine: {tests} tests, "));
        assert!(ran.code == 0 && good, "want {tests} tests: {}", ran.out);
        ran
    }

    fn fails(&self, why: &[&str]) {
        let ran = self.test();
        assert_eq!(ran.code, 1, "{}", ran.out);
        assert_eq!(ran.out.lines().last(), Some("TEST: FAILED (engine)"), "{}", ran.out);
        for noise in ["... ok\n", " Compiling ", " Finished ", " Running "] {
            assert!(!ran.out.contains(noise), "{noise:?} in {}", ran.out);
        }
        for part in why {
            assert!(ran.out.contains(part), "{part:?} in {}", ran.out);
        }
    }
}

fn package(name: &str, rest: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nedition = \"2024\"\n{rest}")
}

#[test]
fn every_test_of_a_repository_runs_and_is_counted() {
    let shop = Shop::new("test-counts");
    shop.passes(2);
    shop.file("b/tests/more.rs", "#[test]\nfn more() {}\n");
    shop.passes(3);
    let kept = fs::read_dir(shop.0.at("ws/engine")).unwrap();
    let kept: Vec<_> = kept.map(|e| e.unwrap().file_name()).collect();
    assert!(!kept.iter().any(|n| n == "target"), "{kept:?}");
}

#[test]
fn one_failure_hides_no_other() {
    let shop = Shop::new("test-failures");
    shop.file("a/src/lib.rs", &LIB.replace("one(), 1", "one(), 2"));
    shop.file(
        "b/src/lib.rs",
        &format!("{LIB}\n#[test]\nfn two() {{\n    panic!(\"it is not\");\n}}\n"),
    );
    shop.fails(&["test is_one ... FAILED", "left: 1", "test two ... FAILED", "it is not"]);
    let remark = ["/", "/ why\n"].concat();
    let raw = ["pub fn raw(p: *const u8) -> u8 { ", "unsafe { *p } }\n"].concat();
    shop.file(
        "a/src/lib.rs",
        &format!("{remark}{LIB}{raw}pub fn wide( ) {{ let x = 1; }}\n"),
    );
    shop.fails(&[
        "ERROR: rules: comments: engine/a/src/lib.rs:1",
        "ERROR: check-unsafe: engine/a/src/lib.rs has unsafe code",
        "ERROR: test: cargo fmt",
        "ERROR: test: cargo clippy",
        "test two ... FAILED",
    ]);
}

#[test]
fn a_program_that_only_silica_runs_is_not_built_here() {
    let shop = Shop::new("test-elsewhere");
    let elsewhere = "#![no_std]\n#![no_main]\n\ncompile_error!(\"not for this machine\");\n";
    shop.file("b/src/main.rs", elsewhere);
    shop.fails(&["not for this machine"]);
    shop.file("b/Cargo.toml", &package("b", "\n[[bin]]\nname = \"b\"\ntest = false\n"));
    shop.passes(2);
}

#[test]
fn a_crate_can_ask_for_a_run_on_a_newer_processor() {
    let shop = Shop::new("test-cpu");
    let asks = |cpu: &str| {
        package(
            "b",
            &format!("\n[package.metadata.silica]\ntest-also-for = \"{cpu}\"\n"),
        )
    };
    shop.file("b/Cargo.toml", &asks("x86-64-v3"));
    let wide = "#[cfg(target_feature = \"avx2\")]\n#[test]\nfn is_wide() {}\n";
    shop.file("b/src/lib.rs", &format!("{LIB}\n{wide}"));
    let ran = shop.test();
    assert_eq!(ran.code, 0, "{}", ran.out);
    let skipped = ran
        .out
        .contains("SKIP: test: b for x86-64-v3: this processor is older\n");
    let counted = ran.out.contains("TEST: OK (engine: 4 tests, ");
    assert!(skipped != counted, "{}", ran.out);
    shop.file("b/Cargo.toml", &asks("z80"));
    let ran = shop.test();
    assert_eq!(ran.code, 2, "{}", ran.out);
    assert!(ran.out.contains("no processor is known as \"z80\""), "{}", ran.out);
}

#[test]
fn a_repository_with_nothing_to_test_is_an_error() {
    let shop = Shop::new("test-nothing");
    for name in ["a", "b"] {
        shop.file(&format!("{name}/src/lib.rs"), "pub fn one() {}\n");
    }
    let ran = shop.test();
    assert_eq!(ran.code, 2, "{}", ran.out);
    assert!(ran.out.ends_with("ERROR: test: engine has no test\n"), "{}", ran.out);
    for (args, why) in [
        (&["test"][..], "is in no repository of the workspace"),
        (&["test", "idl"], "idl has no Cargo.toml"),
        (&["test", "nobody"], "nobody is no repository"),
        (&["test", "engine", "os"], "usage: dev test [repository]"),
    ] {
        let ran = shop.0.run(args);
        assert_eq!(ran.code, 2, "{}", ran.out);
        assert!(ran.out.contains(why), "{why:?} in {}", ran.out);
    }
}

#[test]
fn the_repository_one_stands_in_is_tested() {
    let shop = Shop::new("test-here");
    let ran = shop.0.run_in("ws/engine/a/src", &["test"]);
    assert!(
        ran.code == 0 && ran.out.contains("TEST: OK (engine: 2 tests, "),
        "{}",
        ran.out
    );
}

#[test]
fn any_step_that_fails_alone_fails_the_run() {
    let shop = Shop::new("test-alone");
    let remark = ["/", "/ why\n"].concat();
    let raw = [
        "\npub fn raw() -> u8 {\n    let a = 1;\n    ",
        "unsafe { std::ptr::read(&a) }\n}\n",
    ]
    .concat();
    for (what, text, why) in [
        ("a comment", format!("{remark}{LIB}"), "ERROR: rules: comments: "),
        (
            "unsafe code",
            format!("{LIB}{raw}"),
            "ERROR: check-unsafe: engine/a/src/lib.rs has",
        ),
        ("the format", LIB.replace("    1\n", "  1\n"), "ERROR: test: cargo fmt"),
        (
            "a lint",
            LIB.replace("    1\n", "    return 1;\n"),
            "ERROR: test: cargo clippy",
        ),
        ("a test", LIB.replace("one(), 1", "one(), 2"), "ERROR: test: cargo test"),
    ] {
        shop.file("a/src/lib.rs", &text);
        let ran = shop.test();
        let errors: Vec<&str> = ran.out.lines().filter(|l| l.starts_with("ERROR: ")).collect();
        assert_eq!((ran.code, errors.len()), (1, 1), "{what}: {}", ran.out);
        assert!(errors[0].starts_with(why), "{what}: {}", ran.out);
    }
}

#[test]
fn what_is_built_goes_where_it_was_asked_to() {
    let mut shop = Shop::new("test-target");
    shop.passes(2);
    assert!(shop.0.at("ws/target/cache").is_dir() && !shop.0.at("elsewhere").exists());
    shop.0.env.push(("CARGO_TARGET_DIR".into(), "elsewhere".into()));
    shop.passes(2);
    assert!(shop.0.at("elsewhere/debug").is_dir());
}

#[test]
fn a_repository_is_judged_by_its_own_files_only() {
    let shop = Shop::new("test-own");
    shop.0
        .lists(&[("idl", "publishes = [\"rt\"]\n"), ("engine", "needs = [\"idl\"]\n")]);
    shop.0.write(&format!("{LOWER}/.gitignore"), "/target\n");
    git(&shop.0.at(LOWER), &["init", "-q"]);
    shop.0.write(&format!("{LOWER}/rt/Cargo.toml"), &package("rt", ""));
    shop.0.write(&format!("{LOWER}/rt/src/lib.rs"), "pub fn   rt( ) { }\n");
    shop.file(
        "a/Cargo.toml",
        &package(
            "a",
            &format!("\n[dependencies]\nrt = {{ path = \"../../../{LOWER}/rt\" }}\n"),
        ),
    );
    let lock = fs::read_to_string(shop.0.at("ws/engine/Cargo.lock")).unwrap();
    let lock = lock.replacen("\"0.0.0\"\n", "\"0.0.0\"\ndependencies = [\n \"rt\",\n]\n", 1);
    shop.file(
        "Cargo.lock",
        &format!("{lock}\n[[package]]\nname = \"rt\"\nversion = \"0.0.0\"\n"),
    );
    shop.passes(2);
    shop.file("b/src/lib.rs", &LIB.replace("    1\n", "  1\n"));
    shop.fails(&["ERROR: test: cargo fmt"]);
}

#[test]
fn what_it_depends_on_and_what_its_documents_name_are_part_of_the_test() {
    let shop = Shop::new("test-whole");
    shop.0
        .lists(&[("engine", "needs = [\"services\"]\n"), ("services", "")]);
    shop.file("README.md", "See [the services](../services/README.md).\n");
    shop.passes(2);
    shop.file("README.md", "See [the guide](GUIDE.md).\n");
    shop.fails(&["ERROR: check-docs: engine/README.md:1: names GUIDE.md, which does not exist"]);
    shop.0.lists(&[("engine", ""), ("services", "")]);
    shop.file("README.md", "See the services.\n");
    shop.file(
        "a/tests/up.rs",
        "#[test]\nfn up() {\n    include_str!(\"../../../services/a.txt\");\n}\n",
    );
    shop.0.write("ws/services/a.txt", "a\n");
    git(&shop.0.at("ws/services"), &["init", "-q"]);
    shop.fails(&["ERROR: check-deps: engine/a/tests/up.rs:3 "]);
}

#[test]
fn a_mistake_in_a_guest_test_is_told_without_a_guest() {
    let shop = Shop::new("test-guests");
    shop.0.lists(&[("idl", ""), ("engine", "needs = [\"idl\"]\n")]);
    let guest = |name: &str, own: &str| format!("\n[package.metadata.silica.guest.{name}]\nroot = \"b\"\n{own}\n");
    let says = "lines = [\"the guest says so\"]\n";
    shop.file("b/src/main.rs", "fn main() {}\n");
    shop.file("a/examples/load.rs", "fn main() {}\n");
    let program = "program = \"load\"\ntests = [\"kept\"]\nboot.cut.until = \"committed 450\"\n";
    let good = guest("up", says) + &guest("kept", program);
    shop.file("a/Cargo.toml", &package("a", &good));
    shop.passes(2);
    for (wrong, why) in [
        (guest("up", "lnes = [\"up\"]\n"), "up: no key is named \"lnes\""),
        (
            guest("up", &program.replace("load", "laod")),
            "up: the program laod is missing: a has no engine/a/examples/laod.rs",
        ),
        (
            guest("up", says).replace("\"b\"", "\"c\""),
            "up: no program is named c (root)",
        ),
    ] {
        shop.file("a/Cargo.toml", &package("a", &wrong));
        shop.fails(&[&format!("ERROR: test: engine/a/Cargo.toml: {why}")]);
    }
    shop.0
        .write(&format!("{LOWER}/Cargo.toml"), &package("idl", &guest("up", says)));
    shop.0.write(&format!("{LOWER}/src/lib.rs"), "");
    git(&shop.0.at(LOWER), &["init", "-q"]);
    shop.file("a/Cargo.toml", &package("a", &good));
    shop.fails(&["Cargo.toml: up: a declares a test of this name too"]);
}

#[test]
fn guest_tests_are_run_by_the_runner_the_workspace_names() {
    let shop = Shop::new("test-runner");
    let list = fs::read_to_string(shop.0.at("ws/workspace.toml")).unwrap();
    let asks = |why: &str, code: i32| {
        let ran = shop.0.run(&["test", "--guest", "up", "--fresh"]);
        assert_eq!(ran.code, code, "{}", ran.out);
        assert!(ran.out.contains(why), "{why:?} in {}", ran.out);
    };
    asks("the workspace names no runner of guest tests", 2);
    shop.0
        .write("ws/workspace.toml", &format!("guests = \"bin/guests\"\n\n{list}"));
    asks("ws/bin/guests does not start: ", 2);
    shop.0.script("ws/bin/guests", "echo \"asked: $*\"\nexit 3\n");
    asks("asked: up --fresh\n", 3);
}

#[test]
fn a_fork_is_tested_in_the_crates_that_are_ours() {
    let shop = Shop::new("test-fork");
    shop.0.lists(&[(
        "engine",
        "upstream = \"https://x.invalid/engine\"\nowned = [\"tools\"]\n",
    )]);
    let remark = ["/", "/ why\n"].concat();
    shop.file("a/src/lib.rs", &format!("{remark}pub fn   one( ) {{ panic!() }}\n"));
    shop.file("README.md", "See [the guide](GUIDE.md).\n");
    shop.file("tools/list.txt", "\n");
    shop.file("silica/Cargo.lock", "version = 4\n");
    shop.0.stands("engine");
    let ran = shop.test();
    let last = ran.out.lines().last().unwrap_or_default();
    assert!(
        ran.code == 0 && last.starts_with("TEST: OK (engine: 0 tests, "),
        "a fork without a crate of ours: {}",
        ran.out
    );
    let lock = |name: &str| format!("version = 4\n\n[[package]]\nname = \"{name}\"\nversion = \"0.0.0\"\n");
    for (dir, name) in [("tools/c", "c"), ("src/silica/d", "d")] {
        shop.file(&format!("{dir}/Cargo.toml"), &package(name, "\n[workspace]\n"));
        shop.file(&format!("{dir}/Cargo.lock"), &lock(name));
        shop.file(&format!("{dir}/src/lib.rs"), LIB);
    }
    shop.passes(2);
    let guest = "\n[workspace]\n\n[package.metadata.silica.guest.up]\nlines = [\"it is up\"]\n";
    shop.file("tools/c/Cargo.toml", &package("c", guest));
    shop.fails(&["engine/tools/c/Cargo.toml declares a guest test, and is no crate of engine's workspace"]);
    shop.file("tools/c/Cargo.toml", &package("c", "\n[workspace]\n"));
    shop.file("tools/c/src/lib.rs", &LIB.replace("one(), 1", "one(), 2"));
    shop.fails(&["test is_one ... FAILED", "left: 1"]);
    shop.file("tools/c/src/lib.rs", &LIB.replace("    1\n", "  1\n"));
    shop.fails(&["ERROR: test: cargo fmt"]);
    let raw = ["pub fn raw(p: *const u8) -> u8 { ", "unsafe { *p } }\n"].concat();
    shop.file("tools/c/src/lib.rs", &format!("{LIB}{raw}"));
    shop.fails(&["ERROR: check-unsafe: engine/tools/c/src/lib.rs has unsafe code"]);
    shop.file("tools/c/src/lib.rs", "pub fn one() {}\n");
    let ran = shop.test();
    assert!(
        ran.code == 2 && ran.out.ends_with("ERROR: test: engine/tools/c has no test\n"),
        "{}",
        ran.out
    );
}

#[test]
fn a_crate_that_only_silica_builds_is_tested_by_what_stands_beside_it() {
    let shop = Shop::new("test-library");
    let elsewhere = "#![no_std]\n\ncompile_error!(\"not for this machine\");\n";
    shop.file("b/src/lib.rs", elsewhere);
    shop.file("b/tests/beside.rs", "#[test]\nfn beside() {}\n");
    shop.fails(&["not for this machine"]);
    let library = "\n[lib]\ncrate-type = [\"staticlib\"]\ntest = false\n";
    shop.file("b/Cargo.toml", &package("b", library));
    shop.passes(2);
}

#[test]
fn only_a_fork_may_hold_a_crate_with_nothing_to_run_here() {
    let shop = Shop::new("test-nothing-here");
    fs::remove_dir_all(shop.0.at("ws/engine/a")).unwrap();
    let library = "\n[lib]\ncrate-type = [\"staticlib\"]\ntest = false\n";
    let elsewhere = "#![no_std]\n\ncompile_error!(\"not for this machine\");\n";
    shop.file("Cargo.toml", "[workspace]\nmembers = [\"b\"]\nresolver = \"3\"\n");
    shop.file(
        "Cargo.lock",
        "version = 4\n\n[[package]]\nname = \"b\"\nversion = \"0.0.0\"\n",
    );
    shop.file("b/Cargo.toml", &package("b", library));
    shop.file("b/src/lib.rs", elsewhere);
    let ran = shop.test();
    assert!(
        ran.code == 2 && ran.out.ends_with("ERROR: test: engine has no test\n"),
        "{}",
        ran.out
    );
    shop.0.lists(&[(
        "engine",
        "upstream = \"https://x.invalid/engine\"\nowned = [\"Cargo.toml\"]\n",
    )]);
    shop.0.stands("engine");
    let alone = package("c", &format!("{library}\n[workspace]\n"));
    shop.file("silica/c/Cargo.toml", &alone);
    shop.file(
        "silica/c/Cargo.lock",
        "version = 4\n\n[[package]]\nname = \"c\"\nversion = \"0.0.0\"\n",
    );
    shop.file("silica/c/src/lib.rs", elsewhere);
    let ran = shop.passes(0);
    let says = "SKIP: test: nothing of engine/silica/c is built for this machine\n";
    assert!(ran.out.contains(says), "{}", ran.out);
    shop.file("silica/c/src/lib.rs", &format!("  {elsewhere}"));
    shop.fails(&["ERROR: test: cargo fmt"]);
}

#[test]
fn what_is_built_for_silica_is_built_by_the_cargo_that_is_handed_in() {
    use std::os::unix::fs::PermissionsExt;
    let mut shop = Shop::new("test-handed");
    let targets = |of: &str| format!("\n[package.metadata.silica]\ntargets = [{of}]\n");
    shop.file(
        "a/Cargo.toml",
        &package("a", &targets("\"one-silica\", \"two-silica\"")),
    );
    shop.file("b/Cargo.toml", &package("b", &targets("\"one-silica\"")));
    let ran = shop.passes(2);
    for target in ["one-silica", "two-silica"] {
        let says = format!("SKIP: test: engine for {target}: SILICA_CARGO names no cargo that builds for it\n");
        assert!(ran.out.contains(&says), "{}", ran.out);
    }
    shop.0.write(
        "cargo.sh",
        "#!/bin/sh\necho \"$CARGO_TARGET_DIR $*\" >>\"$0.said\"\ntest \"$1\" != \"$(cat \"$0.fails\")\"\n",
    );
    let (handed, said) = (shop.0.at("cargo.sh"), shop.0.at("cargo.sh.said"));
    fs::set_permissions(&handed, fs::Permissions::from_mode(0o755)).unwrap();
    shop.0.write("cargo.sh.fails", "nothing");
    shop.0.env.push(("SILICA_CARGO".into(), handed.display().to_string()));
    let ran = shop.passes(2);
    assert!(!ran.out.contains("SKIP"), "{}", ran.out);
    let all = fs::read_to_string(&said).unwrap();
    let asked: Vec<&str> = all.lines().filter_map(|l| Some(l.split_once("/target ")?.1)).collect();
    assert_eq!(
        asked,
        [
            "clippy --locked --release --target one-silica -p a -p b -- -D warnings",
            "build --locked --release --target one-silica -p a -p b",
            "clippy --locked --release --target two-silica -p a -- -D warnings",
            "build --locked --release --target two-silica -p a",
        ]
    );
    shop.0.write("cargo.sh.fails", "build");
    shop.fails(&["ERROR: test: cargo build --locked --release --target one-silica -p a -p b failed"]);
}

#[test]
fn a_guest_test_that_nothing_reads_is_told() {
    let shop = Shop::new("test-guests-unread");
    shop.file(
        "b/src/main.rs",
        "fn main() {\n    let _ = std::env::args().any(|a| a == \"hold\");\n}\n",
    );
    let guest = "\n[package.metadata.silica.guest.up]\nroot = \"b\"\nlines = [\"the guest says so\"]\n";
    for (table, key) in [
        ("silica.guests.up", "guests"),
        ("silica.gest.up", "gest"),
        ("silcia.guest.up", "silcia"),
    ] {
        shop.file("a/Cargo.toml", &package("a", &guest.replace("silica.guest.up", table)));
        shop.fails(&["ERROR: test: engine/a/Cargo.toml: ", &format!("nothing reads {key:?}")]);
    }
    shop.file("a/Cargo.toml", &package("a", guest));
    shop.passes(2);
    shop.file("a/apart/Cargo.toml", &(package("apart", guest) + "\n[workspace]\n"));
    shop.fails(&[
        "ERROR: test: engine/a/apart/Cargo.toml declares a guest test, and is no crate of engine's workspace",
    ]);
    fs::remove_dir_all(shop.0.at("ws/engine/a/apart")).unwrap();
    for (word, why) in [
        ("b.hold=1", None),
        ("b.hold", None),
        ("b.hodl=1", Some("no program reads the word \"hodl\"")),
        ("c.hold=1", Some("no program is named c")),
        ("held=1", Some("no program reads the word \"held\"")),
        ("hold=1", None),
    ] {
        shop.file("a/Cargo.toml", &package("a", &format!("{guest}words = [\"{word}\"]\n")));
        match why {
            None => drop(shop.passes(2)),
            Some(why) => shop.fails(&[&format!("ERROR: test: engine/a/Cargo.toml: up: {why} (words)")]),
        }
    }
}
