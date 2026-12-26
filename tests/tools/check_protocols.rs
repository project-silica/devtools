use crate::bench::{Bench, Ran, git, rust_homes};
use std::fs;

const IDL: &str = "ws/idl";
const FILE: &str = concat!("ws/idl", "/protocols/silica/console/terminal.idl");
const FIRST: &str = "write @1\nsize @3\n";
const COMPILER: &str = r#"use std::process::exit;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let read = |path: &String| std::fs::read_to_string(path).unwrap();
    if args[0] == "check" {
        if args[1..].iter().any(|f| read(f).contains("broken")) {
            eprintln!("ERROR: a broken protocol");
            exit(1);
        }
        return;
    }
    let retire = args[1] == "--retire";
    let (old, new) = (read(&args[args.len() - 2]), read(&args[args.len() - 1]));
    for method in old.lines() {
        let retired = retire && new.contains(&format!("reserved {method}"));
        if !retired && !new.lines().any(|l| l == method) {
            eprintln!("ERROR: {method} removed");
            exit(1);
        }
    }
}
"#;

struct Shop {
    b: Bench,
    shipped: String,
}

impl Shop {
    fn new(name: &str) -> Shop {
        let mut b = Bench::new(name);
        b.env = rust_homes();
        let package = "[package]\nname = \"silica-idlc\"\nversion = \"0.0.0\"\nedition = \"2024\"\nautobins = false\n\n\
                       [[bin]]\nname = \"silica-idlc\"\npath = \"src/main.rs\"\n\n[workspace]\n";
        b.write(&format!("{IDL}/Cargo.toml"), package);
        b.write(
            &format!("{IDL}/Cargo.lock"),
            "version = 4\n\n[[package]]\nname = \"silica-idlc\"\nversion = \"0.0.0\"\n",
        );
        b.write(&format!("{IDL}/src/main.rs"), COMPILER);
        b.write(FILE, FIRST);
        b.write("ws/MILESTONE", "5\n");
        for dir in [IDL, "ws"] {
            git(&b.at(dir), &["init", "-q"]);
        }
        let mut shop = Shop {
            b,
            shipped: String::new(),
        };
        shop.shipped = shop.commit("first");
        shop.pin(&shop.shipped, &shop.shipped);
        shop
    }

    fn pin(&self, shipped: &str, integrated: &str) {
        let ws = self.b.at("ws");
        let commit = |pin: &str| format!("commit = \"{pin}\"\n");
        self.b.lists(&[("idl", &commit(shipped))]);
        git(&ws, &["add", "workspace.toml"]);
        git(&ws, &["commit", "-q", "--allow-empty", "-m", "shipped"]);
        git(&ws, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        self.b.lists(&[("idl", &commit(integrated))]);
    }

    fn commit(&self, what: &str) -> String {
        let idl = self.b.at(IDL);
        git(&idl, &["add", "-A"]);
        git(&idl, &["commit", "-qm", what]);
        git(&idl, &["rev-parse", "HEAD"])
    }

    fn check(&self) -> Ran {
        self.b.run(&["check-protocols"])
    }

    fn right(&self, pins: &[&str]) {
        let ran = self.check();
        assert_eq!(ran.code, 0, "{}", ran.out);
        let said: Vec<&str> = ran.out.lines().filter(|l| l.starts_with("protocols: ")).collect();
        assert_eq!(said.len(), pins.len(), "{}", ran.out);
        for (line, pin) in said.iter().zip(pins) {
            assert!(line.contains(&format!("1 compatible with {pin}")), "{pin} in {line}");
        }
    }

    fn wrong(&self, code: i32, says: &str) {
        let ran = self.check();
        assert_eq!(ran.code, code, "{}", ran.out);
        assert!(ran.out.contains(says), "{says:?} in {}", ran.out);
        assert!(ran.out.contains("ERROR"), "{}", ran.out);
    }
}

#[test]
fn a_published_protocol_keeps_its_methods_and_its_file() {
    let shop = Shop::new("protocols-kept");
    shop.right(&[&shop.shipped]);
    shop.b.write(FILE, "write @99\nsize @3\n");
    shop.wrong(1, "write @1 removed");
    shop.b.write(FILE, "broken\nwrite @1\nsize @3\n");
    shop.wrong(1, "a broken protocol");
    fs::remove_file(shop.b.at(FILE)).unwrap();
    shop.b
        .write(&format!("{IDL}/protocols/silica/fs/file.idl"), "open @1\n");
    shop.wrong(2, "terminal.idl, published at");
    assert_eq!(fs::read_dir(shop.b.at("ws/target/runs")).unwrap().count(), 0);
}

#[test]
fn a_method_retires_only_before_m9() {
    let shop = Shop::new("protocols-retired");
    shop.b.write(FILE, "write @1\nreserved size @3\n");
    shop.right(&[&shop.shipped]);
    shop.b.write("ws/MILESTONE", "9\n");
    shop.wrong(1, "size @3 removed");
}

#[test]
fn a_pin_that_moves_is_held_to_the_published_one_as_well() {
    let shop = Shop::new("protocols-integrated");
    shop.b.write(FILE, "write @1\nsize @3\nextent @4\n");
    let integrated = shop.commit("one method more");
    shop.pin(&shop.shipped, &integrated);
    shop.right(&[&shop.shipped, &integrated]);
    shop.b.write(FILE, FIRST);
    shop.wrong(1, "extent @4 removed");
    shop.pin(&integrated, &shop.shipped);
    shop.wrong(1, "extent @4 removed");
}

#[test]
fn what_cannot_be_checked_is_an_error() {
    let shop = Shop::new("protocols-cannot");
    let unknown = "0123456789".repeat(4);
    shop.pin(&unknown, &unknown);
    shop.wrong(2, &unknown);
    shop.pin(&shop.shipped, &shop.shipped);
    shop.b.write("ws/MILESTONE", "\n");
    shop.wrong(2, "milestone");
    fs::remove_file(shop.b.at("ws/MILESTONE")).unwrap();
    shop.wrong(2, "MILESTONE: No such file");
    shop.b.write("ws/MILESTONE", "5\n");
    fs::remove_file(shop.b.at(FILE)).unwrap();
    let none = shop.commit("no protocols");
    shop.wrong(2, "no current protocols under");
    shop.b.write(FILE, FIRST);
    shop.pin(&none, &none);
    shop.wrong(2, "no published protocols at");
    shop.b.write(&format!("{IDL}/src/main.rs"), "fn main() { broken }\n");
    shop.wrong(2, "cannot find value `broken`");
    let ran = shop.b.run(&["check-protocols", "all"]);
    assert_eq!(ran.code, 2, "{}", ran.out);
}

#[test]
fn the_repository_that_publishes_protocols_is_tested_with_them() {
    let shop = Shop::new("protocols-tested");
    let main = "fn main() {}\n\n#[test]\nfn holds() {}\n";
    shop.b.write("ws/spec/UNSAFE_MODULES.md", "| Path |\n| --- |\n");
    shop.b.write(
        "ws/idl/src/main.rs",
        &COMPILER.replace("fn main() {", "#[test]\nfn holds() {}\n\nfn main() {"),
    );
    let good = shop.b.run(&["test", "idl"]);
    assert_eq!(good.code, 0, "{}", good.out);
    assert!(good.out.contains("compatible with"), "{}", good.out);
    shop.b.write(FILE, "write @1\n");
    let bad = shop.b.run(&["test", "idl"]);
    assert_eq!(bad.code, 1, "{}", bad.out);
    assert!(bad.out.contains("TEST: FAILED"), "{}", bad.out);
    fs::remove_dir_all(shop.b.at(&format!("{IDL}/protocols"))).unwrap();
    shop.b.write(&format!("{IDL}/src/main.rs"), main);
    let gone = shop.b.run(&["test", "idl"]);
    assert_eq!(gone.code, 1, "{}", gone.out);
}
