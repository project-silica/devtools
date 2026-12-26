use crate::bench::{Bench, git};
use std::fs;
use std::process::Command;

fn documented(name: &str) -> Bench {
    let b = Bench::new(name);
    b.write(
        "ws/spec/UNSAFE_MODULES.md",
        "# Unsafe\n\n| Repo | Path | Why |\n| --- | --- | --- |\n| engine | `engine/arch/` | HAL |\n",
    );
    b.write("ws/examples/demo.rs", "fn main() {}\n");
    b.write(
        "ws/docs/deep/GUIDE.md",
        "# Guide\n\n```rust file=examples/demo.rs\nfn main() {}\n```\n",
    );
    b
}

fn one_error(b: &Bench, what: &str) {
    let ran = b.run(&["check-docs"]);
    assert_eq!((ran.code, ran.out.matches("ERROR:").count()), (1, 1), "{}", ran.out);
    assert!(ran.out.contains(what), "{what:?} in {}", ran.out);
}

fn right(b: &Bench) {
    let ran = b.run(&["check-docs"]);
    assert_eq!((ran.code, ran.out.as_str()), (0, "CHECK-DOCS: OK\n"));
}

#[test]
fn the_unsafe_list_is_a_table_with_paths() {
    let b = documented("docs-unsafe");
    right(&b);
    let list = b.at("ws/spec/UNSAFE_MODULES.md");
    let good = fs::read_to_string(&list).unwrap();
    for (row, why) in [
        ("| engine | no-backticks | why |\n", "missing backticked path"),
        ("| engine | `` | why |\n", "missing backticked path"),
        ("| engine | `a | why |\n", "missing backticked path"),
        ("| Kernel! | `a/` | why |\n", "invalid repo name"),
        ("| engine | `a/`\n", "expected 3 table columns"),
    ] {
        fs::write(&list, format!("{good}{row}")).unwrap();
        one_error(&b, why);
    }
    fs::write(&list, "# Unsafe\n").unwrap();
    one_error(&b, "missing markdown table header");
    for half in [
        "| Repo | Path | Why |\n",
        "| --- | --- | --- |\n",
        "Repo | Path\n| --- | --- |\n",
        "| Repo\n| --- | --- |\n",
    ] {
        fs::write(&list, half).unwrap();
        one_error(&b, "missing markdown table header");
    }
    fs::write(&list, "|\n| Repo | Path |\n| --- | --- |\n").unwrap();
    one_error(&b, "expected 3 table columns");
    fs::remove_file(&list).unwrap();
    one_error(&b, "spec/UNSAFE_MODULES.md: missing");
}

#[test]
fn a_source_shown_in_a_document_is_the_source() {
    let b = documented("docs-copies");
    b.write("ws/examples/demo.rs", "fn main() { let _ = 1; }\n");
    one_error(
        &b,
        "docs/deep/GUIDE.md: line 3: the block differs from examples/demo.rs",
    );
    fs::remove_file(b.at("ws/examples/demo.rs")).unwrap();
    one_error(&b, "no such file");
    for unreadable in ["", "examples/demo.rs twice"] {
        let shown = format!("```rust file={unreadable}\nfn main() {{}}\n```\n");
        b.write("ws/docs/deep/GUIDE.md", &shown);
        one_error(&b, "no such file");
    }
}

#[test]
fn a_document_that_is_named_exists() {
    let b = documented("docs-names");
    let gone = ["spec/", "GONE.md"].concat();
    b.write(
        "ws/engine/a.rs",
        &format!("fn a() {{}}\n`{gone}`\nspec/UNSAFE_MODULES.md\n"),
    );
    b.write("ws/engine/engine/arch/hal.rs", "\n");
    b.write("ws/engine/vendor/x/y", &gone);
    for args in [&["init", "-q"][..], &["add", "a.rs", "vendor"]] {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(b.at("ws/engine"))
                .status()
                .unwrap()
                .success()
        );
    }
    one_error(&b, &format!("engine/a.rs:2: names {gone}, which does not exist"));
}

#[test]
fn an_argument_is_refused() {
    assert_eq!(documented("docs-refuses").run(&["check-docs", "bogus"]).code, 2);
}

#[test]
fn a_tool_that_a_guide_names_is_the_workshops_or_its_own() {
    let b = documented("docs-tools");
    b.write("ws/tools/shared.sh", "\n");
    b.write("ws/engine/tools/own.sh", "\n");
    let guide = |named: &str| b.write("ws/engine/README.md", &format!("Run `./tools/{named}`.\n"));
    guide("own.sh");
    b.write("ws/engine/engine/arch/hal.rs", "\n");
    for args in [&["init", "-q"][..], &["add", "."]] {
        git(&b.at("ws/engine"), args);
    }
    right(&b);
    guide("shared.sh");
    right(&b);
    guide("gone.sh");
    one_error(&b, "engine/README.md:1: names tools/gone.sh, which does not exist");
    guide("own.sh");
    let list = b.at("ws/spec/UNSAFE_MODULES.md");
    let good = fs::read_to_string(&list).unwrap();
    fs::write(&list, format!("{good}| engine | `gone/`\n")).unwrap();
    one_error(&b, "expected 3 table columns");
    fs::write(&list, format!("{good}| engine | `gone/` | why |\n")).unwrap();
    one_error(&b, "engine has no gone/");
    git(&b.at("ws/engine"), &["config", "core.sparseCheckout", "true"]);
    right(&b);
}

#[test]
fn one_repository_is_judged_by_its_own_documents() {
    let b = documented("docs-one");
    b.lists(&[("engine", ""), ("services", ""), ("later", "")]);
    for repo in ["engine", "services"] {
        b.write(&format!("ws/{repo}/README.md"), "# It\n");
        git(&b.at("ws").join(repo), &["init", "-q"]);
    }
    b.write("ws/services/README.md", "[gone](GONE.md)\n");
    b.write("ws/engine/README.md", "[not cloned](../later/README.md)\n");
    let engine = b.run(&["check-docs", "engine"]);
    assert_eq!((engine.code, engine.out.as_str()), (0, "CHECK-DOCS: OK\n"));
    b.write("ws/engine/README.md", "[cloned](../services/GONE.md)\n");
    let engine = b.run(&["check-docs", "engine"]);
    assert_eq!(
        (engine.code, engine.out.matches("ERROR:").count()),
        (1, 1),
        "{}",
        engine.out
    );
    assert!(engine.out.contains("engine/README.md:1: names ../services/GONE.md"));
    let nobody = b.run(&["check-docs", "nobody"]);
    assert!(
        nobody.code == 2 && nobody.out.contains("usage: dev check-docs"),
        "{}",
        nobody.out
    );
}
