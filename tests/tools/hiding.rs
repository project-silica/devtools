use crate::attacks::{Shop, caught, manifest, none};
use crate::bench::git;
use std::fs;
use std::os::unix::fs::symlink;

const ORG: &str = concat!("project-", "silica");

fn missed(shop: &Shop, tool: &str, cases: &[(&str, String)]) -> Vec<String> {
    let mut missed = Vec::new();
    for (file, text) in cases {
        shop.mid(file, text);
        let ran = shop.0.run(&[tool]);
        missed.extend(caught(&ran, &format!("mid/{file}")).map(|m| format!("{text:?}: {m}")));
        shop.gone(file);
    }
    missed
}

fn left_alone(shop: &Shop, tool: &str, cases: &[(&str, String)]) {
    for (file, text) in cases {
        shop.mid(file, text);
        let ran = shop.0.run(&[tool]);
        assert_eq!(ran.code, 0, "{file}: {text}: {}", ran.out);
        shop.gone(file);
    }
}

#[test]
fn a_comment_is_found_wherever_a_file_can_hold_one() {
    let shop = Shop::new("hiding-comments");
    let cases = [
        ("a.json", "{\n  // x\n  \"a\": \"//\"\n}\n"),
        ("settings", "# x\nkey value\n"),
        ("a.txt", "#!/bin/sh\na # x\n"),
        ("a.bin", "#!/usr/bin/env bash\na # x\n"),
        ("a.lock", "#!/usr/bin/env -S awk -f\n{ a } # x\n"),
        ("nul.rs", "const A: &str = \"\0\";\nfn a() {} // x\n"),
        ("a.yml", "with:\n  first: |\n    a\n    b # x\n"),
        ("a.sh", "bash <<'E'\n# x\nE\n"),
        ("a.sh", "ssh host bash -s <<'E'\n# x\nE\n"),
        ("a.sh", "cat <<'E' | tee b.sh\n# x\nE\n"),
        ("a.sh", "cat >b.sh 2>&1 <<'E'\n# x\nE\n"),
        ("a.sh", "cat >b.sh 2>/dev/null <<'E'\n#x\nE\n"),
        ("a.sh", "bash -ec '\n  a # x\n'\n"),
        ("a.sh", "sh -c 'a # x'\n"),
        ("a.sh", "awk '{ a() } #x\n{ b() }' c\n"),
        ("a.awk", "/'/ { a() } # x\n"),
        ("a.awk", "a / b { c() } #x\n"),
        ("a.md", "[//]: # (x)\n"),
        ("a.svg", "<svg><style>a { } /* x */</style></svg>\n"),
        ("a.html", "<script>\na(); // x\n</script>\n"),
        ("a.c", "char *a = FOR\"b\"; // x\n"),
    ];
    none(missed(&shop, "rules", &cases.map(|(f, t)| (f, t.to_string()))));
    let plain = [
        ("fuzz/corpus/a/seed", "# not code\n"),
        ("LICENSE", "# a licence\n"),
        ("a.json", "{\"a\": \"https://b.invalid/*c\"}\n"),
        ("a.yml", "a:\n  description: |\n    b # c\n"),
        ("a.sh", "cat >&2 <<'E'\n# x\nE\nawk '/#/ { print \"#\" }' a\n"),
        ("a.sh", "git -c a='# b' c; bash -c 'a \"# b\"'\n"),
        ("a.awk", "/#/ { a = b / 2; c = \"/ #\"; if (/[/#]/) d() }\n"),
        ("a.svg", "<svg><style>a { b: url(https://c.invalid) }</style></svg>\n"),
        ("a.cpp", "auto a = u8R\"(// b)\";\n"),
    ];
    left_alone(&shop, "rules", &plain.map(|(f, t)| (f, t.to_string())));
}

#[test]
fn the_banned_interpreter_is_found_by_its_other_names() {
    let shop = Shop::new("hiding-interpreter");
    let cases = [
        ("a.sh", "#!/usr/bin/env -S uv run\na\n"),
        ("a.sh", "#!/usr/bin/perl\na\n"),
        ("a.sh", "pip3 install a\n"),
        ("a.sh", "exec pypy3 a\n"),
        ("a.sh", "uv run a\n"),
        ("a.sh", "uvx a\n"),
        ("a.yml", "- run: pipx run a\n"),
        ("a.rs", "fn a() { Command::new(\"ipython\"); }\n"),
    ];
    none(missed(&shop, "rules", &cases.map(|(f, t)| (f, t.to_string()))));
    let plain = [
        ("a.sh", "#!/usr/bin/env bash\na uv b; pipe 3\n"),
        ("a.rs", "#![no_std]\nfn yuv(uv: u8) {}\n"),
    ];
    left_alone(&shop, "rules", &plain.map(|(f, t)| (f, t.to_string())));
}

#[test]
fn a_call_into_a_repository_above_is_found_whatever_leads_there() {
    let shop = Shop::new("hiding-calls");
    let high = |before: &str| format!("{before}{ORG}/high");
    let cases = [
        ("a.sh", "\"$TOP/high/tools/run.sh\"\n".to_string()),
        ("a.sh", "\"${HERE}\"/high/tools/run.sh\n".into()),
        (
            "a.sh",
            format!("org=https://github.com/{ORG}\ngit clone \"$org/high\"\n"),
        ),
        ("a.sh", format!("git clone \"https://github.com/{ORG}/$repo\"\n")),
        ("a.sh", format!("git clone {}.git\n", high("git@github.com:"))),
        (
            "a.sh",
            format!("curl {}/main/a\n", high("https://raw.githubusercontent.com/")),
        ),
        ("a.sh", format!("gh api {}/releases\n", high("repos/"))),
        ("a.sh", format!("gh release download -R {}\n", high(""))),
        (
            "src/a.rs",
            "fn a() { ws.join(\"high\").join(\"tools/run.sh\"); }\n".into(),
        ),
        (".gitmodules", "[submodule \"a\"]\n\turl = ../high.git\n".into()),
    ];
    let mut all = missed(&shop, "check-deps", &cases);
    symlink("../high/tools", shop.0.at("ws/mid/near")).unwrap();
    all.extend(caught(&shop.0.run(&["check-deps"]), "mid/near"));
    shop.gone("near");
    none(all);
    let plain = [
        (
            "a.sh",
            "\"$TOP/high/other\"; \"$TOP/low/src/lib.rs\"; \"$TOP/highest/tools\"\n".to_string(),
        ),
        ("a.sh", format!("test \"$a\" = {ORG}/mid; gh -R {ORG}/low\n")),
        (
            "src/a.rs",
            "fn a() { b.join(\"high\"); b.join(\"low\").join(\"src\"); }\n".into(),
        ),
        (
            ".gitmodules",
            "[submodule \"a\"]\n\turl = https://a.invalid/high.git\n".into(),
        ),
    ];
    left_alone(&shop, "check-deps", &plain);
    symlink("src", shop.0.at("ws/mid/near")).unwrap();
    shop.holds("check-deps");
}

#[test]
fn a_private_crate_is_found_whatever_name_or_table_brings_it() {
    let shop = Shop::new("hiding-crates");
    let mut missed = Vec::new();
    let git = format!("https://github.com/{ORG}/low");
    for rest in [
        "[dependencies]\nfine = { package = \"hidden\", path = \"../low/hidden\" }\n".to_string(),
        "[dependencies]\nhidden = { path = \"../low/hidden\", optional = true }\n\n[features]\na = [\"dep:hidden\"]\n"
            .into(),
        "[dev-dependencies]\nhidden = { path = \"../low/hidden\" }\n".into(),
        "[build-dependencies]\nhidden = { path = \"../low/hidden\" }\n".into(),
        "[target.'cfg(unix)'.dependencies]\nhidden = { path = \"../low/hidden\" }\n".into(),
        format!("[dependencies]\nhidden = {{ git = \"{git}\" }}\n"),
        "[patch.crates-io]\nhidden={path='../low/hidden'}\n".into(),
        "[patch.crates-io.hidden]\npath = \"../low/hidden\"\n".into(),
        format!("[patch.crates-io]\nhidden = {{ git = \"{git}\" }}\n"),
        "[[example]]\nname = \"a\"\npath = \"../low/hidden/src/lib.rs\"\n".into(),
        "[[example]]\nname = \"a\"\npath='../low/hidden/src/lib.rs'\n".into(),
    ] {
        manifest(&shop.0, "mid", "mid", &rest);
        let ran = shop.0.run(&["check-deps"]);
        let found = ran.code == 1 && (ran.out.contains("/hidden") || ran.out.contains(&format!("takes {git}")));
        missed.extend((!found).then(|| format!("{rest}{}", ran.out)));
    }
    manifest(
        &shop.0,
        "mid",
        "mid",
        "[patch.crates-io]\noffered = { path = '../low' }\n",
    );
    shop.holds("check-deps");
    for (file, text) in [
        (
            ".cargo/config.toml",
            "[patch.crates-io]\nhidden = { path = \"../low/hidden\" }\n",
        ),
        (".cargo/config.toml", "paths = [\"../low/hidden\"]\n"),
        (
            "src/reach.rs",
            "const A: &str = include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/../low/hidden/Cargo.toml\"));\n",
        ),
    ] {
        shop.mid(file, text);
        missed.extend(caught(&shop.0.run(&["check-deps"]), &format!("mid/{file}")));
        shop.gone(file);
    }
    none(missed);
    for (file, text) in [
        (
            ".cargo/config.toml",
            "[env]\nA = { value = \"../low/a.cmake\", relative = true }\n",
        ),
        (
            ".cargo/config.toml",
            "[patch.crates-io]\noffered = { path = \"../low\" }\n",
        ),
        (
            "src/reach.rs",
            "const A: &str = include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/src/../a.txt\"));\n",
        ),
    ] {
        shop.mid(file, text);
        shop.holds("check-deps");
        shop.gone(file);
    }
}

#[test]
fn what_lies_under_vendor_is_what_somebody_published() {
    let shop = Shop::new("hiding-vendor");
    let mut missed = Vec::new();
    for file in ["vendor/mine/src/lib.rs", "vendor/run.sh", "a/vendor/b/c.c"] {
        shop.mid(file, "int a;\n");
        missed.extend(caught(&shop.0.run(&["check-deps"]), &format!("mid/{file}")));
        shop.gone(file);
    }
    none(missed);
    for file in ["vendor/README.md", "vendor/.gitkeep"] {
        shop.mid(file, "a\n");
    }
    let list = "a\n";
    shop.mid("vendor/roots/list.pem", list);
    let sum = "87428fc522803d31065e7bce3cf03fe475096631e5e07bbd7a0fde60c4cf25c7";
    shop.mid("vendor/roots/SHA256SUMS", &format!("{sum}  list.pem\n"));
    shop.holds("check-deps");
    shop.mid("vendor/roots/list.pem", "b\n");
    none(
        caught(&shop.0.run(&["check-deps"]), "vendor/roots/list.pem")
            .into_iter()
            .collect(),
    );
    shop.mid("vendor/roots/list.pem", list);
    shop.mid("vendor/roots/more.rs", "fn a() {}\n");
    none(
        caught(&shop.0.run(&["check-deps"]), "vendor/roots/more.rs")
            .into_iter()
            .collect(),
    );
}

const FORK: &str = "upstream = \"https://x.invalid/engine\"\nowned = [\"ours\"]\ntaken = [\"third_party\"]\n";

#[test]
fn a_file_in_a_fork_is_upstreams_or_somebody_answers_for_it() {
    let b = crate::bench::Bench::new("hiding-fork");
    b.lists(&[("engine", FORK)]);
    b.write("ws/engine/src/a.rs", "// theirs\n");
    b.stands("engine");
    b.write("ws/engine/ours/a.rs", "fn a() {}\n");
    b.write("ws/engine/src/silica.rs", "fn a() {}\n");
    b.write("ws/engine/src/a.rs", "// changed\n");
    b.write("ws/engine/third_party/b/c.rs", "// published\n");
    b.write("ws/engine/src/vendor/d.rs", "// vendored\n");
    let ran = b.run(&["rules", "engine"]);
    assert_eq!(ran.code, 0, "{}", ran.out);
    for file in ["src/b.rs", "tool/x/a.sh", "tool/x/b.sh"] {
        b.write(&format!("ws/engine/{file}"), "a\n");
    }
    let ran = b.run(&["rules", "engine"]);
    let says = |what: &str| {
        format!(
            "ERROR: rules: engine/{what} is not its upstream's, and workspace.toml does not say whose it is (owned: ours, taken: somebody else's)\n"
        )
    };
    assert_eq!((ran.code, ran.out), (1, says("src/b.rs") + &says("tool (2 files)")));
    let text = fs::read_to_string(b.at("ws/workspace.toml")).unwrap();
    let base = text.split("base = \"").nth(1).unwrap()[..40].to_string();
    b.write("ws/workspace.toml", &text.replace(&base, &"1".repeat(40)));
    let ran = b.run(&["rules", "engine"]);
    let says = "ERROR: rules: engine lacks 111111111111, the commit of its upstream it stands on (dev sync engine)\n";
    assert_eq!((ran.code, ran.out.as_str()), (1, says));
    git(&b.at("ws/engine"), &["config", "core.sparseCheckout", "true"]);
    let ran = b.run(&["rules", "engine"]);
    assert_eq!(
        ran.code, 0,
        "a part of a repository is judged in its own clone: {}",
        ran.out
    );
}

#[test]
fn a_directive_of_a_forks_own_tests_is_no_comment() {
    let b = crate::bench::Bench::new("hiding-directives");
    b.lists(&[("engine", FORK)]);
    b.write("ws/engine/ours/a.txt", "a\n");
    b.write("ws/engine/third_party/a.txt", "a\n");
    b.stands("engine");
    let verify =
        "// RUN: %clang_cc1 -verify %s\nint a = b; // expected-error {{undeclared}}\n// expected-no-diagnostics\n";
    let compiled =
        "//@ compile-flags: --target a\nfn a() { b } //~ ERROR cannot find\n//~^ NOTE here\n//[one]~v ERROR there\n";
    let judged = |file: &str, text: &str| {
        b.write(file, text);
        b.run(&["rules", "engine"])
    };
    let (c, rust) = ("ws/engine/clang/silica.c", "ws/engine/tests/ui/silica.rs");
    for (file, text) in [(c, verify), (rust, compiled)] {
        let ran = judged(file, text);
        assert_eq!(ran.code, 0, "{}", ran.out);
        let ran = judged(file, &format!("{text}// why\n"));
        assert_eq!((ran.code, ran.out.matches("ERROR:").count()), (1, 1), "{}", ran.out);
        fs::remove_file(b.at(file)).unwrap();
    }
    for (file, text) in [
        (
            c,
            "// RUN: %clang_cc1 %s\nint a; // expected-error {{nothing reads this}}\n",
        ),
        ("ws/engine/src/silica.rs", "fn a() {} //~ ERROR nothing reads this\n"),
    ] {
        let ran = judged(file, text);
        assert_eq!(ran.code, 1, "{text}");
        fs::remove_file(b.at(file)).unwrap();
    }
}
