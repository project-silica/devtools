use crate::bench::{Bench, git};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const FILE: &str = "ws/workspace.toml";
const CLONED: [&str; 3] = ["spec", "idl", ".github"];

struct Shop(Bench);

fn commit(dir: &Path, text: &str) {
    fs::write(dir.join("f"), format!("{text}\n")).unwrap();
    git(dir, &["add", "f"]);
    git(dir, &["commit", "-qm", text]);
}

impl Shop {
    fn new(name: &str) -> Shop {
        let shop = Shop(Bench::new(name));
        let mut rests = Vec::new();
        for repo in CLONED {
            shop.create(repo);
            let first = git(&shop.dir(repo), &["rev-parse", "HEAD~1"]);
            rests.push((repo, format!("commit = \"{first}\"\nneeds = []\n")));
        }
        rests.push(("later", "group = \"products\"\n".into()));
        let repos: Vec<(&str, &str)> = rests.iter().map(|(r, t)| (*r, t.as_str())).collect();
        shop.0.lists(&repos);
        shop
    }

    fn dir(&self, repo: &str) -> PathBuf {
        self.0.at("ws").join(repo)
    }

    fn create(&self, repo: &str) {
        let dir = self.dir(repo);
        fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q"]);
        commit(&dir, &format!("{repo} one"));
        commit(&dir, &format!("{repo} two"));
    }

    fn main(&self, repo: &str) -> String {
        git(&self.dir(repo), &["rev-parse", "refs/heads/main"])
    }

    fn text(&self) -> String {
        fs::read_to_string(self.0.at(FILE)).unwrap()
    }

    fn pinned(&self, repo: &str) -> String {
        let text = self.text();
        let section = text.split_once(&format!("[repos.\"{repo}\"]\n")).unwrap().1;
        let commit = section.lines().find_map(|l| l.strip_prefix("commit = \"")).unwrap();
        commit.trim_end_matches('"').to_string()
    }

    fn right(&self, args: &[&str], last: &str) {
        let ran = self.0.run(&[&["pin"], args].concat());
        assert_eq!((ran.code, ran.out.lines().last()), (0, Some(last)), "{}", ran.out);
    }

    fn wrong(&self, args: &[&str], code: i32, says: &[&str]) {
        let before = self.text();
        let ran = self.0.run(&[&["pin"], args].concat());
        assert_eq!(ran.code, code, "{}", ran.out);
        let errors: Vec<&str> = ran.out.lines().filter(|l| l.starts_with("ERROR: pin: ")).collect();
        assert_eq!(errors.len(), says.len(), "{}", ran.out);
        for (error, says) in errors.iter().zip(says) {
            assert!(error.contains(says), "{says:?} in {error}");
        }
        assert!(!ran.out.contains("CHECK OK"), "{}", ran.out);
        assert_eq!(self.text(), before, "the pins changed on an error");
    }
}

#[test]
fn every_cloned_repository_is_pinned_at_its_main_and_nothing_else_changes() {
    let shop = Shop::new("pin-all");
    let before = shop.text();
    let olds = CLONED.map(|r| shop.pinned(r));
    fs::set_permissions(shop.0.at(FILE), fs::Permissions::from_mode(0o664)).unwrap();
    git(&shop.dir("idl"), &["checkout", "-q", "-b", "side"]);
    commit(&shop.dir("idl"), "side");
    shop.right(&[], "PIN: spec idl .github");
    let mut after = shop.text();
    for (repo, old) in CLONED.iter().zip(olds) {
        assert_eq!(shop.pinned(repo), shop.main(repo), "{repo}");
        after = after.replace(&shop.main(repo), &old);
    }
    assert_eq!(after, before);
    assert_eq!(shop.pinned("later"), "0".repeat(40));
    let mode = fs::metadata(shop.0.at(FILE)).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o664);
    shop.right(&[], "PIN: unchanged");
    git(&shop.dir("idl"), &["checkout", "-q", "main"]);
    commit(&shop.dir("idl"), "three");
    shop.right(&[], "PIN: idl");
}

#[test]
fn a_group_is_pinned_when_it_is_asked_for() {
    let shop = Shop::new("pin-group");
    shop.create("later");
    shop.right(&[], "PIN: spec idl .github");
    assert_eq!(shop.pinned("later"), "0".repeat(40));
    shop.wrong(&["--check", "--group", "products"], 1, &["later is at "]);
    shop.right(&["--group", "products"], "PIN: later");
    assert_eq!(shop.pinned("later"), shop.main("later"));
    shop.right(&["--group", "products", "--group", "core", "--check"], "PIN: CHECK OK");
}

#[test]
fn a_pin_that_cannot_be_made_changes_nothing() {
    let shop = Shop::new("pin-refused");
    git(&shop.dir("idl"), &["branch", "-m", "main", "other"]);
    shop.wrong(&[], 1, &["idl has no main"]);
    git(&shop.dir("idl"), &["branch", "-m", "other", "main"]);
    let good = shop.text();
    shop.0.write(FILE, &good.replace(&shop.pinned("idl"), "none"));
    shop.wrong(&[], 2, &["idl needs one whole commit"]);
}

#[test]
fn arguments_it_does_not_know_are_refused() {
    let shop = Shop::new("pin-arguments");
    for args in [
        &["--bogus"][..],
        &["--check", "extra"],
        &["--check", "--check"],
        &["--group"],
        &["--group", "mine"],
        &["--group", "core", "--group", "core"],
        &[""],
    ] {
        shop.wrong(args, 2, &["usage: dev pin [--check]"]);
    }
}

#[test]
fn a_check_names_each_clone_that_is_not_its_pin() {
    let shop = Shop::new("pin-check");
    let (spec, idl) = (shop.dir("spec"), shop.dir("idl"));
    shop.right(&[], "PIN: spec idl .github");
    git(&spec, &["checkout", "-q", "--detach", &shop.pinned("spec")]);
    shop.right(&["--check"], "PIN: CHECK OK");
    commit(&idl, "five");
    let (head, pin) = (shop.main("idl"), shop.pinned("idl"));
    shop.wrong(
        &["--check"],
        1,
        &[&format!("idl is at {}, pinned {}", &head[..12], &pin[..12])],
    );
    git(&idl, &["reset", "-q", "--hard", "HEAD~1"]);
    fs::write(spec.join("f"), "changed\n").unwrap();
    fs::write(shop.dir(".github").join("untracked"), "u\n").unwrap();
    shop.wrong(&["--check"], 1, &["spec has modified", ".github has modified"]);
    git(&spec, &["checkout", "-q", "--", "f"]);
    fs::remove_file(shop.dir(".github").join("untracked")).unwrap();
    let index = idl.join(".git/index");
    let whole = fs::read(&index).unwrap();
    fs::write(&index, "broken").unwrap();
    shop.wrong(&["--check"], 1, &["cannot inspect idl"]);
    fs::write(&index, whole).unwrap();
    fs::rename(&idl, shop.0.at("idl.away")).unwrap();
    shop.wrong(&["--check"], 1, &["idl is not cloned"]);
    fs::create_dir(&idl).unwrap();
    git(&idl, &["init", "-q"]);
    shop.wrong(&["--check"], 1, &["idl is at , pinned "]);
}
