use crate::bench::{Bench, Ran, rust_homes};
use std::fs;
use std::os::unix::fs::symlink;
use std::process::Command;

const OURS: &str = "https://github.com/project-silica";

struct Shop(Bench);

fn krate(b: &Bench, dir: &str, name: &str, rest: &str) {
    b.write(&format!("{dir}/src/lib.rs"), "");
    let package = format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
    b.write(
        &format!("{dir}/Cargo.toml"),
        &format!("{package}\n[dependencies]\n{rest}\n"),
    );
}

fn usual(repo: &str) -> (&'static str, String) {
    match repo {
        "base" => ("idlc", String::new()),
        "engine" => {
            let own = "engine-core = { path = \"engine-core\" }\nlibsys = { path = \"libsys\" }";
            ("engine", format!("{own}\nidlc = {{ git = \"{OURS}/base\" }}"))
        }
        "services" => {
            let ours = format!(
                "libsys = {{ git = \"{OURS}/engine\" }}\nidlc = {{ git = \"{OURS}/base.git\", branch = \"main\" }}"
            );
            let others = "helper = { path = \"crates/helper\" }\nserde = \"1\"";
            ("services", format!("{ours}\n{others}"))
        }
        _ => ("drivers", format!("idlc = {{ git = \"{OURS}/base\" }}")),
    }
}

impl Shop {
    fn new(name: &str) -> Shop {
        let mut b = Bench::new(name);
        b.env = rust_homes();
        let below = "needs = [\"base\", \"engine\"]\n";
        let far = "url = \"https://git.example.invalid/silica/drivers.git\"\n";
        b.lists(&[
            ("spec", ""),
            ("base", "publishes = [\"idlc\"]\n"),
            (
                "engine",
                "needs = [\"base\"]\npublishes = [\"libsys\", \"silica-accel\"]\napart = [\"silica-accel\"]\n",
            ),
            ("services", below),
            ("drivers", &format!("{far}{below}")),
        ]);
        for repo in ["spec", "base", "engine", "services", "drivers"] {
            b.write(&format!("ws/{repo}/.gitignore"), "target\n");
            crate::bench::git(&b.at("ws").join(repo), &["init", "-q"]);
        }
        b.write(
            "ws/spec/SPEC.md",
            "- **Vendored external crate allowlist (x):**\n  - *Host:* `serde`.\n",
        );
        krate(&b, "ws/engine/engine-core", "engine-core", "");
        krate(
            &b,
            "ws/engine/libsys",
            "libsys",
            "engine-core = { path = \"../engine-core\" }",
        );
        krate(
            &b,
            "ws/engine/accel",
            "silica-accel",
            "engine-core = { path = \"../engine-core\" }",
        );
        krate(&b, "ws/engine/boot", "boot", "");
        krate(&b, "ws/services/crates/helper", "helper", "");
        let shop = Shop(b);
        ["base", "engine", "services", "drivers"]
            .iter()
            .for_each(|r| shop.with(r, ""));
        shop
    }

    fn with(&self, repo: &str, more: &str) {
        let (name, dependencies) = usual(repo);
        krate(&self.0, &format!("ws/{repo}"), name, &format!("{dependencies}\n{more}"));
    }

    fn run(&self) -> Ran {
        self.0.run(&["check-deps"])
    }

    fn right(&self, what: &str) {
        let ran = self.run();
        assert_eq!(
            (ran.code, ran.out.as_str()),
            (0, "CHECK-DEPS: OK (spec base engine services drivers)\n"),
            "{what}"
        );
    }

    fn wrong(&self, what: &str, says: &[&str]) {
        let ran = self.run();
        assert_eq!(
            (ran.code, ran.out.matches("ERROR:").count()),
            (1, 1),
            "{what}: {}",
            ran.out
        );
        let line = ran.out.lines().find(|l| l.starts_with("ERROR: check-deps: ")).unwrap();
        says.iter()
            .for_each(|s| assert!(line.contains(s), "{what}: {s:?} in {line}"));
        assert!(!ran.out.contains("CHECK-DEPS: OK"), "{what}");
    }

    fn permits(&self, repo: &str, dependency: &str) {
        self.with(repo, dependency);
        self.right(dependency);
        self.with(repo, "");
    }

    fn forbids(&self, repo: &str, dependency: &str, what: &str) {
        self.with(repo, dependency);
        self.wrong(dependency, &[&format!("{repo}/"), what]);
        self.with(repo, "");
    }
}

fn git(repo: &str) -> String {
    format!("{{ git = \"{OURS}/{repo}\" }}")
}

#[test]
fn each_repository_uses_only_those_below_it() {
    let s = Shop::new("deps-direction");
    s.right("a workshop as it should be");
    for (repo, name, to) in [
        ("base", "libsys", "engine"),
        ("base", "again", "base"),
        ("base", "tool", "image"),
        ("engine", "svc", "services"),
        ("engine", "k2", "engine"),
        ("engine", "tool", "image"),
        ("services", "engine-core", "engine"),
        ("services", "d", "drivers"),
        ("services", "s", "spec"),
        ("services", "tool", "image"),
        ("drivers", "svc", "services"),
        ("drivers", "w", "workshop"),
    ] {
        s.forbids(repo, &format!("{name} = {}", git(to)), &format!("{to}/{name}"));
    }
    s.forbids(
        "services",
        "d = { git = \"https://git.example.invalid/silica/drivers\" }",
        "drivers/d",
    );
    s.permits(
        "services",
        &format!("libsys2 = {{ package = \"libsys\", git = \"{OURS}/engine\", rev = \"abc\" }}"),
    );
    s.permits(
        "engine",
        &format!("idl2 = {{ package = \"idlc\", git = \"{OURS}/base\", branch = \"main\" }}"),
    );
    s.permits("drivers", &format!("libsys = {{ git = \"{OURS}/engine.git\" }}"));
    let elsewhere = "o = { git = \"https://example.invalid/silica/image\" }";
    s.forbids("drivers", elsewhere, "drivers depends on o from");
    s.forbids("drivers", "w = \"2\"", "the external crate w");
}

#[test]
fn a_dependency_is_judged_by_its_package_and_kind_does_not_matter() {
    let s = Shop::new("deps-kinds");
    s.forbids(
        "services",
        &format!("lib2 = {{ package = \"engine-core\", git = \"{OURS}/engine\" }}"),
        "engine/engine-core",
    );
    for heading in [
        "[build-dependencies]",
        "[dev-dependencies]",
        "[target.'cfg(unix)'.dependencies]",
    ] {
        s.forbids("services", &format!("{heading}\ntool = {}", git("image")), "image/tool");
    }
    s.forbids(
        "services",
        &format!("tool = {{ git = \"{OURS}/image\", optional = true }}"),
        "image/tool",
    );
    s.forbids(
        "services",
        &format!("tool = {{ git = \"{OURS}/image\", tag = \"v1\" }}"),
        "image/tool",
    );
    for url in [
        "https://github.com/OURS/image.git",
        "https://github.com/OURS/image/",
        "https://github.com/Project-Silica/IMAGE",
        "ssh://git@github.com/OURS/image",
        "http://github.com/OURS/image",
        "https://www.github.com/OURS/image",
    ] {
        let url = url.replace("OURS", "project-silica");
        s.forbids("services", &format!("tool = {{ git = \"{url}\" }}"), "image/tool");
    }
}

#[test]
fn instructions_of_the_processor_are_for_programs_only() {
    let s = Shop::new("deps-accel");
    s.permits("services", "silica-accel = { path = \"../engine/accel\" }");
    s.permits("drivers", &format!("silica-accel = {}", git("engine")));
    s.forbids("engine", "silica-accel = { path = \"accel\" }", "silica-accel");
    s.forbids(
        "engine",
        "fast = { package = \"silica-accel\", path = \"accel\", optional = true }",
        "silica-accel",
    );
    s.forbids(
        "engine",
        "[target.'cfg(unix)'.build-dependencies]\nsilica-accel = { path = \"accel\" }",
        "silica-accel",
    );
    for via in ["libsys", "boot"] {
        let manifest = s.0.at(&format!("ws/engine/{via}/Cargo.toml"));
        let before = fs::read_to_string(&manifest).unwrap();
        krate(
            &s.0,
            &format!("ws/engine/{via}"),
            via,
            "silica-accel = { path = \"../accel\" }",
        );
        s.wrong(via, &[&format!("engine/{via}"), "silica-accel"]);
        fs::write(&manifest, before).unwrap();
    }
}

#[test]
fn a_path_is_judged_by_where_it_leads() {
    let s = Shop::new("deps-paths");
    krate(&s.0, "outside", "outside", "");
    s.permits(
        "services",
        "libsys3 = { package = \"libsys\", path = \"../engine/libsys\" }",
    );
    s.permits("services", "other = { package = \"idlc\", path = \"../base\" }");
    s.permits("services", "again = { package = \"helper\", path = \"crates/helper\" }");
    s.forbids(
        "services",
        "kc = { package = \"engine-core\", path = \"../engine/engine-core\" }",
        "engine/engine-core",
    );
    s.forbids("base", "libsys = { path = \"../engine/libsys\" }", "engine/libsys");
    s.forbids(
        "services",
        &format!("other = {{ path = \"{}\" }}", s.0.path("outside")),
        "other leaves",
    );
    s.forbids(
        "services",
        "other = { path = \"crates/../../drivers\" }",
        "drivers/other",
    );
    s.forbids(
        "engine",
        "[dev-dependencies]\nother = { path = \"../services\" }",
        "services/other",
    );
    symlink(s.0.at("outside"), s.0.at("ws/services/crates/link")).unwrap();
    s.wrong("a link that leads outside", &["services/crates/link leads to"]);
    s.with("services", "other = { path = \"crates/link\" }");
    let ran = s.run();
    assert!(
        ran.code == 1 && ran.out.contains("dependency other leaves"),
        "{}",
        ran.out
    );
    fs::remove_file(s.0.at("ws/services/crates/link")).unwrap();
    s.with("services", "");
    s.forbids(
        "engine",
        "[package.metadata]\nx = { path = \"../services\", y = \"../services/crates\" }",
        "services/crates",
    );
}

#[test]
fn every_manifest_is_read_and_one_that_cannot_be_is_named() {
    let s = Shop::new("deps-manifests");
    let engine = format!("libsys = {}", git("engine"));
    krate(&s.0, "ws/base/fuzz", "fuzz", &format!("{engine}\n[workspace]"));
    s.wrong("a workspace of its own", &["base/fuzz", "engine/libsys"]);
    fs::remove_dir_all(s.0.at("ws/base/fuzz")).unwrap();
    krate(&s.0, "ws/base/vendor/x", "x", &engine);
    krate(&s.0, "ws/base/target/x", "x", &engine);
    let sum = |file: &str| {
        let bytes = fs::read(s.0.at("ws/base/vendor/x").join(file)).unwrap();
        format!("{}  {file}\n", devtools::sha256::hex(&bytes))
    };
    s.0.write("ws/base/vendor/x/SHA256SUMS", &(sum("Cargo.toml") + &sum("src/lib.rs")));
    s.right("what is vendored or built is not ours");
    s.with(
        "engine",
        "[workspace]\nmembers = [\"libsys\", \"engine-core\", \"accel\", \"boot\"]",
    );
    let libsys = fs::read_to_string(s.0.at("ws/engine/libsys/Cargo.toml")).unwrap();
    krate(
        &s.0,
        "ws/engine/libsys",
        "libsys",
        &format!("svc = {}", git("services")),
    );
    s.wrong("a member is reported once", &["engine/libsys", "services/svc"]);
    fs::write(s.0.at("ws/engine/libsys/Cargo.toml"), libsys).unwrap();
    s.with("engine", "");
    s.0.write("ws/services/templates/app/Cargo.toml", "name = {{name}}\n");
    s.wrong(
        "a manifest cargo cannot read",
        &["cargo cannot read templates/app/Cargo.toml"],
    );
    fs::remove_dir_all(s.0.at("ws/services/templates")).unwrap();
    s.0.write("ws/drivers/Cargo.toml", "this is not toml [\n");
    s.wrong("a repository's own", &["drivers: cargo metadata failed"]);
}

#[test]
fn every_violation_is_named() {
    let s = Shop::new("deps-several");
    s.with("base", &format!("libsys = {}", git("engine")));
    s.with("services", &format!("tool = {}", git("image")));
    s.with("drivers", "other = { path = \"../services\" }");
    let ran = s.run();
    assert_eq!((ran.code, ran.out.matches("ERROR:").count()), (1, 3), "{}", ran.out);
    for what in ["engine/libsys", "image/tool", "services/other"] {
        assert!(ran.out.contains(what), "{what} in {}", ran.out);
    }
    let ran = s.0.run(&["check-deps", "bogus"]);
    assert!(
        ran.code == 2 && ran.out.contains("bogus") && !ran.out.contains("CHECK-DEPS: OK"),
        "{}",
        ran.out
    );
}

fn sum(text: &str) -> String {
    let out = Command::new("sh")
        .args(["-c", "printf %s \"$0\" | sha256sum | cut -c1-64", text])
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

#[test]
fn a_vendored_crate_is_the_published_one() {
    let s = Shop::new("deps-vendored");
    let dir = "ws/services/vendor/dep";
    let (source, manifest, package) = ("pub fn f() {}", "[package]\nname = \"dep\"", sum("dep"));
    let files = format!(
        "\"Cargo.toml\":\"{}\",\"src/lib.rs\":\"{}\"",
        sum(manifest),
        sum(source)
    );
    let registry = "source = \"registry+https://github.com/rust-lang/crates.io-index\"";
    let lock = format!("version = 4\n\n[[package]]\nname = \"dep\"\nversion = \"1.0.0\"\n{registry}\n");
    let lay = |files: &str, package: &str| {
        let _ = fs::remove_dir_all(s.0.at("ws/services/vendor"));
        s.0.write(&format!("{dir}/src/lib.rs"), source);
        s.0.write(&format!("{dir}/Cargo.toml"), manifest);
        s.0.write(
            &format!("{dir}/.cargo-checksum.json"),
            &format!("{{\"files\":{{{files}}}{package}}}"),
        );
        s.0.write(
            "ws/services/Cargo.lock",
            &format!("{lock}checksum = \"{}\"\n", sum("dep")),
        );
    };
    let named = format!(",\"package\":\"{package}\"");
    lay(&files, &named);
    s.right("a published crate");
    s.0.write(&format!("{dir}/src/lib.rs"), "pub fn f() { }");
    s.wrong("an edited file", &["vendor/dep/src/lib.rs is not the published file"]);
    fs::remove_file(s.0.at(&format!("{dir}/src/lib.rs"))).unwrap();
    s.wrong("a missing file", &["vendor/dep/src/lib.rs is not the published file"]);
    lay(&files, &named);
    s.0.write(&format!("{dir}/src/extra.rs"), "x");
    s.wrong("an added file", &["vendor/dep/src/extra.rs is not the published file"]);
    lay("", &named);
    s.wrong(
        "an emptied list",
        &["vendor/dep/src/lib.rs is code in a crate that lists no files"],
    );
    s.0.write(&format!("{dir}/src/lib.rs"), &["//", " a stub\n"].concat());
    s.right("a stub");
    lay(&files, "");
    s.wrong("no package checksum", &["vendor/dep is not a package"]);
    lay(&files, &format!(",\"package\":\"{}\"", sum("other")));
    s.wrong("another package's checksum", &["vendor/dep is not a package"]);
    lay(&files, &named);
    s.0.write(&format!("{dir}/src/lib.rs"), "pub fn f() { }");
    fs::rename(s.0.at("ws/services/vendor"), s.0.at("ws/services/third-party")).unwrap();
    s.right("a crate that is not vendored");
    let own = "version = 4\n\n[[package]]\nname = \"own\"\nversion = \"0.0.0\"\n";
    s.0.write("ws/services/Cargo.lock", own);
    s.right("a lock file's own package needs no checksum");
    fs::remove_dir_all(s.0.at("ws/services/third-party")).unwrap();
    s.0.write("ws/services/Cargo.lock", &lock);
    s.wrong(
        "a lock file without a checksum",
        &["Cargo.lock: \"dep\" has no checksum"],
    );
}

#[test]
fn one_repository_is_judged_without_the_others() {
    let s = Shop::new("deps-one");
    s.with("base", "libsys = { path = \"../engine/libsys\" }");
    let engine = s.0.run(&["check-deps", "engine"]);
    assert_eq!((engine.code, engine.out.as_str()), (0, "CHECK-DEPS: OK (engine)\n"));
    let base = s.0.run(&["check-deps", "base"]);
    assert_eq!((base.code, base.out.matches("ERROR:").count()), (1, 1), "{}", base.out);
    for wrong in [&["nobody"][..], &["base", "engine"]] {
        let ran = s.0.run(&[&["check-deps"], wrong].concat());
        assert!(
            ran.code == 2 && ran.out.contains("usage: dev check-deps"),
            "{}",
            ran.out
        );
    }
}

#[test]
fn what_is_needed_for_tests_only_is_in_nothing_that_ships() {
    let s = Shop::new("deps-tests");
    s.right("a repository that may ship what it needs");
    let list = fs::read_to_string(s.0.at("ws/workspace.toml")).unwrap();
    let engine = "[repos.\"engine\"]\n";
    s.0.write(
        "ws/workspace.toml",
        &list.replace(engine, &format!("{engine}tests_with = [\"base\"]\n")),
    );
    s.wrong(
        "a dependency that ships",
        &["engine/engine depends on base/idlc", "in its tests only"],
    );
    let ships = fs::read_to_string(s.0.at("ws/engine/Cargo.toml")).unwrap();
    for (table, good) in [("build-dependencies", false), ("dev-dependencies", true)] {
        let moved = ships.replace("idlc = ", &format!("\n[{table}]\nidlc = "));
        assert_ne!(moved, ships);
        s.0.write("ws/engine/Cargo.toml", &moved);
        match good {
            true => s.right(table),
            false => s.wrong(table, &["base/idlc", "in its tests only"]),
        }
    }
}

#[test]
fn a_crate_that_waits_for_the_owner_is_open_and_any_other_is_an_error() {
    let s = Shop::new("deps-open");
    let item = |repo: &str, owner: bool, crates: &str| {
        let summary = "summary = \"[repo] = x\"\n";
        s.0.write(
            "ws/spec/OPEN_WORK.toml",
            &format!(
                "[[item]]\nid = \"other\"\nrepo = \"drivers\"\nowner_decision_needed = false\n{summary}\n[[item]]\nid = \"codecs\"\nrepo = \"{repo}\"\nowner_decision_needed = {owner}\ncrates = [{crates}]\n{summary}"
            ),
        );
    };
    s.with("services", "[dependencies.codec]\nversion = \"2\"");
    s.wrong(
        "nobody asked",
        &["services/services depends on the external crate codec"],
    );
    item("services", true, "\"codec\"");
    let ran = s.run();
    assert_eq!(
        (ran.code, ran.out.as_str()),
        (
            0,
            "OPEN: check-deps: services/services depends on the external crate codec, which waits for the owner (spec/OPEN_WORK.toml: codecs)\nCHECK-DEPS: OK (spec base engine services drivers)\n"
        )
    );
    item("drivers", true, "\"codec\"");
    let ran = s.run();
    let both = [
        "ERROR: check-deps: services/services depends on the external crate codec",
        "ERROR: check-deps: drivers does not use codec",
    ];
    assert!(ran.code == 1 && both.iter().all(|s| ran.out.contains(s)), "{}", ran.out);
    item("services", false, "\"codec\"");
    s.wrong("not the owner's to decide", &["the external crate codec"]);
    item("services", true, "\"codec\", \"gone\"");
    s.wrong("one that nothing uses", &["services", "gone"]);
    item("services", true, "\"codec\"");
    s.with(
        "services",
        "[dependencies.codec]\nversion = \"2\"\n[dependencies.other]\nversion = \"2\"",
    );
    s.wrong("one more", &["the external crate other"]);
}
