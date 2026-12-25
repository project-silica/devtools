use crate::bench::{Bench, git};
use std::fs;
use std::path::{Path, PathBuf};

const SOURCES: [&str; 5] = ["toolchain", "llvm-project", "mlibc", "cargo", "compiler"];
const OURS: &str = "https://github.com/project-silica/";
const SYNC: &[&str] = &["sync", "--group", "toolchain"];
const PIN: &[&str] = &["pin", "--group", "toolchain"];
const CHECK: &[&str] = &["pin", "--check", "--group", "toolchain"];

struct Shop {
    b: Bench,
    whole: String,
}

fn commit(dir: &Path, text: &str) {
    fs::write(dir.join("file"), format!("{text}\n")).unwrap();
    git(dir, &["add", "file"]);
    git(dir, &["commit", "-qm", text]);
}

fn rest(repo: &str, pin: &str) -> String {
    let fork = format!("upstream = \"https://example.invalid/{repo}\"\nowned = [\"file\"]\n");
    let more = match repo {
        "toolchain" => "",
        "cargo" => "inside = \"compiler/src/tools/cargo\"\n",
        "compiler" => {
            "modules = [\"library/backtrace\", \"src/tools/cargo\"]\nlinks = [\"src/llvm-project\", \"src/tools/cargo\"]\n"
        }
        _ => "",
    };
    format!("group = \"toolchain\"\ncommit = \"{pin}\"\n{fork}{more}")
}

impl Shop {
    fn new(name: &str) -> Shop {
        let b = Bench::new(name);
        let origin = b.path("origin");
        let config = format!("[url \"file://{origin}/\"]\ninsteadOf = {OURS}\n[protocol \"file\"]\nallow = always\n");
        b.write(".gitconfig", &config);
        let mut rests: Vec<(&str, String)> = Vec::new();
        for repo in ["backtrace"].iter().chain(&SOURCES) {
            let dir = b.at("origin").join(repo);
            fs::create_dir_all(&dir).unwrap();
            git(&dir, &["init", "-q"]);
            if *repo == "compiler" {
                let llvm = git(&b.at("origin/llvm-project"), &["rev-parse", "HEAD~1"]);
                let link = format!("160000,{llvm},src/llvm-project");
                git(&dir, &["update-index", "--add", "--cacheinfo", &link]);
                for (path, from) in [("library/backtrace", "backtrace"), ("src/tools/cargo", "cargo")] {
                    let instead = format!("url.file://{origin}/.insteadOf={OURS}");
                    let url = format!("{OURS}{from}");
                    git(&dir, &["-c", &instead, "submodule", "add", "-q", &url, path]);
                    if from == "cargo" {
                        git(&dir.join(path), &["checkout", "-q", "HEAD~1"]);
                        git(&dir, &["add", path]);
                    }
                }
            }
            commit(&dir, repo);
            let pin = git(&dir, &["rev-parse", "HEAD"]);
            if SOURCES.contains(repo) {
                rests.push((repo, rest(repo, &pin)));
                commit(&dir, "newer");
            }
        }
        let repos: Vec<(&str, &str)> = rests.iter().rev().map(|(r, t)| (*r, t.as_str())).collect();
        b.lists(&repos);
        let whole = fs::read_to_string(b.at("ws/workspace.toml")).unwrap();
        Shop { b, whole }
    }

    fn cloned(name: &str) -> Shop {
        let shop = Shop::new(name);
        shop.right(SYNC, "SYNC: OK");
        shop
    }

    fn dir(&self, repo: &str) -> PathBuf {
        self.b.at("ws").join(repo)
    }

    fn head(&self, repo: &str) -> String {
        git(&self.dir(repo), &["rev-parse", "HEAD"])
    }

    fn written(&self) -> String {
        fs::read_to_string(self.b.at("ws/workspace.toml")).unwrap()
    }

    fn right(&self, args: &[&str], last: &str) {
        let ran = self.b.run(args);
        assert_eq!((ran.code, ran.out.lines().last()), (0, Some(last)), "{}", ran.out);
    }

    fn wrong(&self, args: &[&str], says: &str) {
        let before = self.written();
        let ran = self.b.run(args);
        assert_eq!(ran.code, 1, "{args:?}: {}", ran.out);
        let mut errors = ran.out.lines().filter(|l| l.starts_with("ERROR: "));
        assert!(errors.any(|e| e.contains(says)), "{says:?} in {}", ran.out);
        assert_eq!(self.written(), before);
    }

    fn update(&self, repo: &str) {
        let origin = self.b.path("origin");
        let dir = self.dir(repo);
        let instead = format!("url.file://{origin}/.insteadOf={OURS}");
        git(&dir, &["-c", &instead, "fetch", "-q", "origin", "main"]);
        git(&dir, &["merge", "-q", "--ff-only", "FETCH_HEAD"]);
    }
}

#[test]
fn the_sources_are_cloned_whole_at_their_pins_when_asked_for() {
    let shop = Shop::new("sources-cloned");
    shop.right(&["sync"], "SYNC: OK");
    assert!(!shop.dir("mlibc").exists());
    shop.right(&["pin", "--check"], "PIN: CHECK OK");
    shop.wrong(CHECK, "toolchain is not cloned");
    fs::rename(shop.b.at("origin/backtrace"), shop.b.at("hidden")).unwrap();
    shop.wrong(SYNC, "library/backtrace and src/tools/cargo");
    assert!(!shop.dir("compiler").exists());
    assert_eq!(fs::read_dir(shop.b.at("ws/target/runs")).unwrap().count(), 0);
    fs::rename(shop.b.at("hidden"), shop.b.at("origin/backtrace")).unwrap();
    shop.right(SYNC, "SYNC: OK");
    shop.right(CHECK, "PIN: CHECK OK");
    assert_eq!(fs::read_dir(shop.b.at("ws/target/runs")).unwrap().count(), 0);
    for repo in ["toolchain", "llvm-project", "mlibc", "compiler"] {
        assert!(
            shop.whole.contains(&format!("commit = \"{}\"\n", shop.head(repo))),
            "{repo}"
        );
        assert_eq!(git(&shop.dir(repo), &["symbolic-ref", "--short", "HEAD"]), "main");
    }
    for path in ["library/backtrace", "src/tools/cargo"] {
        let pinned = git(&shop.dir("compiler"), &["rev-parse", &format!("HEAD:{path}")]);
        assert_eq!(shop.head(&format!("compiler/{path}")), pinned);
    }
}

#[test]
fn rusts_own_sources_are_checked_out_where_rust_pins_them() {
    let shop = Shop::cloned("sources-modules");
    let (compiler, cargo) = (shop.dir("compiler"), shop.dir("compiler/src/tools/cargo"));
    git(&compiler, &["submodule", "deinit", "-q", "--", "library/backtrace"]);
    shop.wrong(CHECK, "compiler/library/backtrace must be checked out");
    let origin = format!("url.file://{}/.insteadOf={OURS}", shop.b.path("origin"));
    let update = ["-c", &origin, "submodule", "update", "-q", "--init", "--"];
    git(&compiler, &[&update[..], &["library/backtrace"]].concat());
    shop.right(CHECK, "PIN: CHECK OK");
    git(&cargo, &["-c", &origin, "fetch", "-q", "origin", "main"]);
    git(&cargo, &["checkout", "-q", "--detach", "FETCH_HEAD"]);
    shop.wrong(PIN, "compiler has modified or untracked files");
    shop.wrong(CHECK, "cargo is at ");
    assert_eq!(fs::read_to_string(cargo.join("file")).unwrap(), "newer\n");
    git(&compiler, &[&update[..], &["src/tools/cargo"]].concat());
    fs::write(cargo.join("untracked"), "").unwrap();
    shop.wrong(CHECK, "compiler has modified or untracked files");
    fs::remove_file(cargo.join("untracked")).unwrap();
    shop.right(CHECK, "PIN: CHECK OK");
}

#[test]
fn the_pins_of_the_sources_follow_their_mains_and_only_together() {
    let shop = Shop::cloned("sources-pinned");
    shop.right(PIN, "PIN: unchanged");
    let file = shop.dir("mlibc").join("file");
    fs::write(&file, "changed\n").unwrap();
    shop.wrong(CHECK, "mlibc has modified");
    git(&shop.dir("mlibc"), &["restore", "--", "file"]);
    shop.update("mlibc");
    shop.wrong(CHECK, "mlibc is at ");
    shop.right(PIN, "PIN: mlibc");
    shop.right(CHECK, "PIN: CHECK OK");
    assert!(shop.written().contains(&shop.head("mlibc")));
    shop.update("llvm-project");
    shop.wrong(PIN, "compiler/src/llvm-project does not match the pin of llvm-project");
    git(&shop.dir("toolchain"), &["branch", "-m", "main", "other"]);
    shop.wrong(PIN, "toolchain has no main");
}
