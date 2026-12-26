use crate::bench::{Bench, Ran, git};
use std::fs;

const COMMIT: &str = "0000000000000000000000000000000000000000";
const LISTED: [&str; 3] = ["low", "mid", "high"];

pub struct Shop(pub Bench);

pub fn manifest(b: &Bench, dir: &str, name: &str, rest: &str) {
    let head = format!("[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n[workspace]\n\n");
    b.write(&format!("ws/{dir}/Cargo.toml"), &(head + rest));
    b.write(&format!("ws/{dir}/src/lib.rs"), "\n");
}

impl Shop {
    pub fn new(name: &str) -> Shop {
        let mut b = Bench::new(name);
        b.env = crate::bench::rust_homes();
        let pin = format!("commit = \"{COMMIT}\"\n");
        b.lists(&[
            ("low", &format!("{pin}publishes = [\"offered\"]\n")),
            ("mid", &format!("{pin}needs = [\"low\"]\n")),
            (
                "high",
                &format!("{pin}needs = [\"low\", \"mid\"]\npublishes = [\"high\"]\n"),
            ),
        ]);
        b.write(
            "ws/spec/UNSAFE_MODULES.md",
            "| Repo | Path | Why |\n| --- | --- | --- |\n| mid | `src/ok.rs` | x |\n",
        );
        b.write("ws/mid/src/ok.rs", "\n");
        b.write(
            "ws/spec/SPEC.md",
            "- **Vendored external crate allowlist (x):**\n  - *Host:* `loom`.\n- **Other:** `serde`\n",
        );
        manifest(&b, "low", "offered", "");
        manifest(&b, "low/hidden", "hidden", "");
        manifest(&b, "mid", "mid", "");
        manifest(&b, "high", "high", "");
        b.write("ws/high/tools/run.sh", "true\n");
        for repo in LISTED {
            git(&b.at("ws").join(repo), &["init", "-q"]);
            git(&b.at("ws").join(repo), &["add", "-A"]);
        }
        Shop(b)
    }

    pub fn holds(&self, tool: &str) {
        let ran = self.0.run(&[tool]);
        assert_eq!(ran.code, 0, "{tool}: {}", ran.out);
    }

    pub fn mid(&self, file: &str, text: &str) {
        self.0.write(&format!("ws/mid/{file}"), text);
    }

    pub fn gone(&self, file: &str) {
        fs::remove_file(self.0.at(&format!("ws/mid/{file}"))).unwrap();
    }
}

pub fn caught(ran: &Ran, what: &str) -> Option<String> {
    let seen = ran.code != 0 && ran.out.lines().any(|l| l.contains("ERROR") && l.contains(what));
    (!seen).then(|| format!("{what} was missed: {}", ran.out))
}

pub fn none(missed: Vec<String>) {
    assert!(missed.is_empty(), "{}", missed.join("\n"));
}

#[test]
fn unsafe_code_is_found_however_it_is_written() {
    let shop = Shop::new("attack-unsafe");
    shop.holds("check-unsafe");
    let hidden = [
        "fn a() { let _ = 1 / @ { b() }; }",
        "fn a() { p(\"http://x\"); @ { b() } }",
        "fn a() { @\n{ b() } }",
        "fn a() { @\t{ b() } }",
        "fn a() { p('\"'); @ { b() } }",
        "@  impl Send for A {}",
        "@ extern \"C\" { fn a(); }",
        "#[@(no_mangle)]\nfn a() {}",
        "@ trait T {}",
    ];
    let mut missed = Vec::new();
    for (n, code) in hidden.iter().enumerate() {
        let file = format!("src/u{n}.rs");
        shop.mid(&file, &code.replace('@', "unsafe"));
        missed.extend(caught(&shop.0.run(&["check-unsafe"]), &file));
        shop.gone(&file);
    }
    none(missed);
    for plain in [
        "pub unsafe fn a() {}",
        "type A = unsafe extern \"C\" fn();",
        "const A: &str = \"unsafe { }\";",
        "#![forbid(unsafe_code)]",
    ] {
        shop.mid("src/plain.rs", plain);
        shop.holds("check-unsafe");
    }
}

#[test]
fn a_comment_is_found_in_every_kind_of_file_and_a_kind_nobody_reads_is_refused() {
    let shop = Shop::new("attack-comments");
    shop.holds("rules");
    let slash = "fn a() {} // x\n";
    let mut missed = Vec::new();
    for (file, text) in [
        ("a.rs", "#[cfg_attr(all(), doc = \"x\")]\nfn a() {}\n"),
        ("b.RS", slash),
        ("c.wgsl", slash),
        ("d.js", slash),
        ("e.s", "nop # x\n"),
        ("f.cmake", "a() # x\n"),
        ("g.flags", "# x\n"),
        ("h.service", "# x\n"),
        ("Makefile", "a: # x\n"),
        ("Dockerfile", "# x\n"),
        ("tool", "#!/bin/bash -eu\ntrue # x\n"),
        ("other", "#!/usr/bin/awk -f\n# x\n"),
    ] {
        shop.mid(file, text);
        missed.extend(caught(&shop.0.run(&["rules"]), &format!("mid/{file}")));
        shop.gone(file);
    }
    fs::write(shop.0.at("ws/mid/latin.rs"), b"fn a() {} // \xe9\n").unwrap();
    missed.extend(caught(&shop.0.run(&["rules"]), "mid/latin.rs"));
    shop.gone("latin.rs");
    none(missed);
    for (file, text) in [
        ("fuzz/corpus/a/seed", "# not code\n"),
        ("a.json", "{}\n"),
        ("a.patch", "+// x\n"),
    ] {
        shop.mid(file, text);
        shop.holds("rules");
    }
}

#[test]
fn a_dependency_cannot_get_round_what_a_repository_publishes() {
    let shop = Shop::new("attack-deps");
    shop.holds("check-deps");
    let mut missed = Vec::new();
    for (rest, what) in [
        (
            "[dependencies]\nhidden = { git = \"https://example.invalid/mirror/low\" }\n",
            "mirror/low",
        ),
        ("[dependencies]\nserde = \"1\"\n", "serde"),
        (
            "[dependencies]\noffered = { path = \"../low\" }\n\n[patch.crates-io]\nhidden = { path = \"../low/hidden\" }\n",
            "hidden",
        ),
    ] {
        manifest(&shop.0, "mid", "mid", rest);
        missed.extend(caught(&shop.0.run(&["check-deps"]), what));
    }
    manifest(&shop.0, "mid", "mid", "[dev-dependencies]\nloom = \"0.7\"\n");
    shop.holds("check-deps");
    shop.mid("sub/Cargo.toml", "not toml [");
    missed.extend(caught(&shop.0.run(&["check-deps"]), "sub/Cargo.toml"));
    shop.gone("sub/Cargo.toml");
    for text in [
        "#[path = \"../../low/hidden/src/lib.rs\"]\nmod p;\n",
        "const A: &[u8] = include_bytes!(\"../../low/hidden/Cargo.toml\");\n",
    ] {
        shop.mid("src/reach.rs", text);
        missed.extend(caught(&shop.0.run(&["check-deps"]), "src/reach.rs"));
        shop.gone("src/reach.rs");
    }
    none(missed);
}

#[test]
fn a_call_into_a_repository_above_is_found_whether_or_not_it_is_cloned() {
    let shop = Shop::new("attack-calls");
    let mut missed = Vec::new();
    for cloned in [true, false] {
        if !cloned {
            fs::remove_dir_all(shop.0.at("ws/high")).unwrap();
        }
        shop.holds("check-deps");
        for call in [
            "\"$WS/high/tools/run.sh\"",
            "\"$ROOT\"/high/tools/run.sh",
            "../high/tools/run.sh",
            concat!("git clone https://github.com/project-", "silica/high"),
        ] {
            shop.mid("x.sh", call);
            let what = format!(
                "mid/x.sh:1 reaches {}",
                if call.contains("git") {
                    "project-silica/high"
                } else {
                    "high"
                }
            );
            missed.extend(caught(&shop.0.run(&["check-deps"]), &what).map(|m| format!("cloned {cloned}: {m}")));
        }
        fs::write(shop.0.at("ws/mid/x.sh"), b"\"$WS/high/tools/run.sh\" \xe9\n").unwrap();
        missed.extend(caught(&shop.0.run(&["check-deps"]), "mid/x.sh:1"));
        shop.gone("x.sh");
    }
    fs::rename(shop.0.at("ws/mid/.git"), shop.0.at("away")).unwrap();
    missed.extend(caught(&shop.0.run(&["check-deps"]), "mid"));
    none(missed);
}

#[test]
fn a_document_names_only_what_exists() {
    let shop = Shop::new("attack-docs");
    git(&shop.0.at("ws"), &["init", "-q"]);
    shop.0.write("ws/.gitignore", "/low/\n/mid/\n/high/\n/target/\n");
    shop.0.write("ws/tools/here.sh", "true\n");
    shop.0.write(
        "ws/README.md",
        "[s](spec/SPEC.md#x) [w](https://x.invalid) ./tools/here.sh\n",
    );
    shop.holds("check-docs");
    let head = "| Repo | Path | Why |\n| --- | --- | --- |\n";
    let mut missed = Vec::new();
    for (file, text, what) in [
        ("mid/new.md", format!("see {}/GONE.md\n", "spec"), "GONE.md"),
        ("README.md", format!("see {}/GONE.md\n", "spec"), "GONE.md"),
        (concat!("spec", "/S.md"), "see [s](GONE.md)\n".into(), "GONE.md"),
        (
            concat!("docs", "/T.md"),
            format!("run ./{}/gone.sh\n", "tools"),
            "gone.sh",
        ),
        (
            concat!("docs", "/F.md"),
            "```rust file=mid/src/ok.rs\n".into(),
            "/F.md: line 1",
        ),
        (
            "spec/UNSAFE_MODULES.md",
            format!("{head}| mid | `src/gone.rs` | x |\n"),
            "src/gone.rs",
        ),
        (
            "spec/UNSAFE_MODULES.md",
            format!("{head}| nobody | `x.rs` | x |\n"),
            "nobody",
        ),
    ] {
        let path = format!("ws/{file}");
        let before = fs::read_to_string(shop.0.at(&path)).ok();
        shop.0.write(&path, &text);
        missed.extend(caught(&shop.0.run(&["check-docs"]), what).map(|m| format!("{file}: {m}")));
        match before {
            Some(text) => shop.0.write(&path, &text),
            None => fs::remove_file(shop.0.at(&path)).unwrap(),
        }
    }
    none(missed);
    shop.holds("check-docs");
}

#[test]
fn a_repository_git_does_not_know_is_never_passed_over() {
    let shop = Shop::new("attack-bare");
    fs::rename(shop.0.at("ws/mid/.git"), shop.0.at("away")).unwrap();
    let judges = ["check-deps", "check-unsafe", "rules"];
    none(judges.iter().filter_map(|t| caught(&shop.0.run(&[t]), "mid")).collect());
    LISTED
        .iter()
        .for_each(|r| fs::remove_dir_all(shop.0.at("ws").join(r)).unwrap());
    none(
        judges
            .iter()
            .filter_map(|t| caught(&shop.0.run(&[t]), "none of"))
            .collect(),
    );
}

#[test]
fn the_shared_tools_are_oss_and_only_the_names_of_what_was_judged_are_said() {
    let b = Bench::new("attack-tools");
    b.lists(&[("os", ""), ("mid", ""), ("absent", "")]);
    let tool = ["tools", "/run.sh"].concat();
    b.write(&format!("ws/os/{tool}"), "true\n");
    b.write("ws/mid/a.sh", "true\n");
    std::os::unix::fs::symlink(["os", "/tools"].concat(), b.at("ws/tools")).unwrap();
    for repo in ["os", "mid"] {
        git(&b.at("ws").join(repo), &["init", "-q"]);
        git(&b.at("ws").join(repo), &["add", "-A"]);
    }
    git(&b.at("ws"), &["init", "-q"]);
    let ran = b.run(&["check-deps"]);
    assert_eq!((ran.code, ran.out.as_str()), (0, "CHECK-DEPS: OK (os mid)\n"));
    b.write("ws/mid/a.sh", &format!("../{tool}\n"));
    none(
        caught(&b.run(&["check-deps"]), &format!("reaches {tool}"))
            .into_iter()
            .collect(),
    );
    b.write("ws/mid/a.sh", "see absent/thing, absent/ and ../absentee/\n");
    let ran = b.run(&["check-deps"]);
    assert_eq!(ran.code, 0, "{}", ran.out);
    for bare in ["cd ../absent\n", "cd ../absent/ && make\n", "cd \"$WS/absent\"\n"] {
        b.write("ws/mid/a.sh", bare);
        none(caught(&b.run(&["check-deps"]), "reaches absent").into_iter().collect());
    }
    b.write("ws/mid/tools/run.sh", "true\n");
    b.write("ws/mid/a.sh", &format!("../{tool}\n"));
    let ran = b.run(&["check-deps"]);
    assert_eq!(ran.code, 0, "{}", ran.out);
    fs::remove_dir_all(b.at("ws/mid/tools")).unwrap();
    b.lists(&[("os", ""), ("mid", "needs = [\"os\"]\n"), ("absent", "")]);
    let ran = b.run(&["check-deps"]);
    assert_eq!(ran.code, 0, "{}", ran.out);
    b.write("ws/mid/a.sh", "../absent/thing\n");
    none(
        caught(&b.run(&["check-deps"]), "reaches absent/thing")
            .into_iter()
            .collect(),
    );
}

#[test]
fn what_a_repository_may_reach_is_left_alone() {
    let shop = Shop::new("attack-allowed");
    shop.mid("tools/run.sh", "true\n");
    shop.mid("tools/tools/x.sh", "true\n");
    shop.mid("src/data.txt", "data\n");
    for (file, text) in [
        ("src/near.rs", "const A: &str = include_str!(\"../src/data.txt\");\n"),
        ("x.sh", "$WS/mid/tools/run.sh; $WS/low/src/lib.rs; ../tools/run.sh\n"),
        ("patches/x.sh", "../high/tools/run.sh\n"),
        ("x.lock", "../high/tools/run.sh\n"),
    ] {
        shop.mid(file, text);
        shop.holds("check-deps");
        shop.gone(file);
    }
    shop.mid("x.sh", "../high/tools/run.sh\n");
    none(
        caught(&shop.0.run(&["check-deps"]), "reaches high/tools")
            .into_iter()
            .collect(),
    );
}

#[test]
fn a_patch_leads_only_to_what_a_needed_repository_publishes() {
    let shop = Shop::new("attack-patch");
    let mut missed = Vec::new();
    let patched = |to: &str| {
        let patch = format!("[patch.crates-io]\nx = {{ path = \"../{to}\" }}\n");
        manifest(&shop.0, "mid", "mid", &patch);
        shop.0.run(&["check-deps"])
    };
    for cloned in [true, false] {
        if !cloned {
            for repo in ["low", "high"] {
                fs::remove_dir_all(shop.0.at("ws").join(repo)).unwrap();
            }
        }
        let ran = patched("low");
        assert_eq!(ran.code, 0, "cloned {cloned}: {}", ran.out);
        missed.extend(caught(&patched("high"), "takes ../high").map(|m| format!("cloned {cloned}: {m}")));
    }
    none(missed);
}

#[test]
fn a_member_is_judged_once() {
    let shop = Shop::new("attack-once");
    let member = "[package]\nname = \"a\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n[dependencies]\nserde = \"1\"\n";
    shop.mid("a/Cargo.toml", member);
    shop.mid("a/src/lib.rs", "\n");
    shop.mid("Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"a\"]\n");
    let ran = shop.0.run(&["check-deps"]);
    assert_eq!((ran.code, ran.out.matches("serde").count()), (1, 1), "{}", ran.out);
}

#[test]
fn a_fork_keeps_the_sources_its_upstream_chose() {
    let shop = Shop::new("attack-fork");
    let elsewhere = "[dependencies]\nx = { git = \"https://example.invalid/x\" }\nserde = \"1\"\n";
    manifest(&shop.0, "mid", "mid", elsewhere);
    let ran = shop.0.run(&["check-deps"]);
    assert_eq!((ran.code, ran.out.matches("ERROR").count()), (1, 2), "{}", ran.out);
    let fork = "upstream = \"https://example.invalid/mid\"\nowned = [\"Cargo.toml\"]\n";
    shop.0.lists(&[("low", ""), ("mid", fork)]);
    fs::remove_dir_all(shop.0.at("ws/high")).unwrap();
    shop.holds("check-deps");
}

#[test]
fn a_target_cannot_be_built_from_another_repositorys_source() {
    let shop = Shop::new("attack-target");
    let mut missed = Vec::new();
    for rest in [
        "[[bin]]\nname = \"x\"\npath = \"../high/src/lib.rs\"\n",
        "[dependencies]\n\n[[test]]\nname = \"x\"\npath = \"../high/src/lib.rs\"\n",
    ] {
        manifest(&shop.0, "mid", "mid", rest);
        missed.extend(caught(&shop.0.run(&["check-deps"]), "reaches high/src"));
    }
    manifest(&shop.0, "mid", "mid", "[dependencies.high]\npath = \"../high\"\n");
    let ran = shop.0.run(&["check-deps"]);
    assert_eq!((ran.code, ran.out.matches("ERROR").count()), (1, 1), "{}", ran.out);
    none(missed);
}

#[test]
fn a_document_is_judged_by_its_own_words_only() {
    let shop = Shop::new("attack-words");
    fs::create_dir_all(shop.0.at("ws/tools")).unwrap();
    let (gone, link) = (["tools", "/gone.sh"].concat(), "[x](gone.md)");
    for (file, text) in [
        ("a.md", format!("x{gone} /{gone} a/{gone} ${gone} -{gone}")),
        (
            "a.md",
            ["tools", "/.sh ", "tools", "/gone.txt ", "tools", "/gone"].concat(),
        ),
        ("a.sh", format!("{gone} {link}")),
        ("a.yml", format!("a: {link}")),
        (
            "a.md",
            "[x](https://example.invalid/a) [y](#here) [z](a.md#here)".to_string(),
        ),
    ] {
        shop.mid(file, &text);
        shop.holds("check-docs");
        shop.gone(file);
    }
    let mut missed = Vec::new();
    for (file, text) in [
        ("a.md", &gone),
        ("a.md", &format!("`./{gone}`")),
        ("a.yml", &format!("run: ./{gone}")),
        ("a.md", &link.to_string()),
    ] {
        shop.mid(file, text);
        missed.extend(caught(&shop.0.run(&["check-docs"]), &format!("mid/{file}:1: names")));
        shop.gone(file);
    }
    none(missed);
    fs::remove_dir(shop.0.at("ws/tools")).unwrap();
    shop.mid("a.md", &gone);
    shop.holds("check-docs");
}

#[test]
fn only_our_own_rust_is_judged_for_unsafe_code() {
    let shop = Shop::new("attack-unsafe-files");
    let text = ["fn a() { un", "safe { b() } }\n"].concat();
    for file in ["a.md", "vendor/x/src/lib.rs", "src/ok.rs"] {
        shop.mid(file, &text);
        shop.holds("check-unsafe");
    }
    shop.mid("src/okay.rs", &text);
    none(
        caught(&shop.0.run(&["check-unsafe"]), "mid/src/okay.rs")
            .into_iter()
            .collect(),
    );
}

#[test]
fn a_file_that_cannot_be_read_is_not_an_empty_one() {
    let shop = Shop::new("attack-unread");
    let mut missed = Vec::new();
    let package = "\"package\":\"-\"";
    let bytes = b"pub fn f() {} \xff\n";
    for (tool, file, more) in [
        ("check-docs", concat!("docs", "/a.md"), ""),
        ("check-deps", "mid/Cargo.lock", ""),
        ("check-deps", "mid/vendor/x/src/lib.rs", package),
    ] {
        if !more.is_empty() {
            shop.mid("vendor/x/.cargo-checksum.json", &format!("{{\"files\":{{}},{more}}}"));
        }
        let path = shop.0.at("ws").join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        if !more.is_empty() {
            fs::remove_file(&path).unwrap();
            std::os::unix::fs::symlink("nowhere", &path).unwrap();
        }
        let ran = shop.0.run(&[tool]);
        missed.extend(caught(&ran, file.trim_start_matches("mid/")).map(|m| format!("{file}: {m}")));
        fs::remove_file(&path).unwrap();
    }
    none(missed);
}

#[test]
fn every_kind_of_file_a_fork_holds_is_read() {
    let shop = Shop::new("attack-fork-kinds");
    let mut missed = Vec::new();
    for (file, clean, dirty) in [
        ("a.inc", "int a = 1;\n", "int a = 1; // x\n"),
        ("a.webidl", "interface A {};\n", "interface A {}; /* x */\n"),
        ("a.ll", "@a = global [2 x i8] c\"; \"\n", "@a = global i8 0 ;x\n"),
        ("a.s", ".text\nmov x0, #1\n", ".text\nnop # x\n"),
        ("b.s", ".ascii \"// #\"\n", ".text // x\n"),
    ] {
        shop.mid(file, clean);
        shop.holds("rules");
        shop.mid(file, dirty);
        missed.extend(caught(&shop.0.run(&["rules"]), &format!("mid/{file}:")));
        shop.gone(file);
    }
    none(missed);
    for empty in ["a.o", "libc.so", ".keep"] {
        shop.mid(empty, "");
        shop.holds("rules");
        shop.gone(empty);
    }
}
