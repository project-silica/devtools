use crate::bench::{Bench, Ran, git, rust_homes};
use std::fs;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};

const PATCH: &str = "ws/target/cargo-patch.toml";
const HOOK: &str = "hooks/post-checkout";

struct Shop {
    b: Bench,
    alpha: String,
    dot: String,
    later: String,
}

fn commit(dir: &Path, what: &str) -> String {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-qm", what]);
    git(dir, &["rev-parse", "HEAD"])
}

fn remote(b: &Bench, name: &str, package: Option<&str>) -> String {
    let at = format!("remotes/{name}");
    b.write(&format!("{at}/README.md"), &format!("# {name}\n"));
    if let Some(package) = package {
        let manifest = format!("[package]\nname = \"{package}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
        b.write(&format!("{at}/Cargo.toml"), &manifest);
        b.write(&format!("{at}/src/lib.rs"), "\n");
    }
    git(&b.at(&at), &["init", "-q"]);
    let pin = commit(&b.at(&at), "first");
    b.write(&format!("{at}/second.txt"), "second\n");
    commit(&b.at(&at), "second");
    pin
}

impl Shop {
    fn new(name: &str) -> Shop {
        let mut b = Bench::new(name);
        b.env = rust_homes();
        b.write(".gitconfig", "[protocol \"file\"]\nallow = always\n");
        let alpha = remote(&b, "alpha", Some("alpha-crate"));
        let dot = remote(&b, ".dot", None);
        let later = remote(&b, "later", Some("later-crate"));
        let shop = Shop { b, alpha, dot, later };
        shop.manifest(&shop.dot);
        shop.b.write("ws/.gitignore", "/alpha/\n/.dot/\n/later/\n/target\n");
        git(&shop.b.at("ws"), &["init", "-q"]);
        commit(&shop.b.at("ws"), "workshop");
        shop
    }

    fn synced(name: &str) -> Shop {
        let shop = Shop::new(name);
        shop.right(&[]);
        shop
    }

    fn manifest(&self, dot: &str) {
        let rest = |repo: &str, group: &str, pin: &str, publishes: &str| {
            let url = self.url(repo);
            format!("group = \"{group}\"\ncommit = \"{pin}\"\nurl = \"{url}\"\npublishes = [{publishes}]\n")
        };
        let alpha = rest("alpha", "core", &self.alpha, "\"alpha-crate\"");
        let dot = rest(".dot", "core", dot, "");
        let later = rest("later", "products", &self.later, "\"later-crate\"");
        self.b.lists(&[("alpha", &alpha), (".dot", &dot), ("later", &later)]);
    }

    fn url(&self, repo: &str) -> String {
        format!("file://{}/{repo}", self.b.path("remotes"))
    }

    fn at(&self, repo: &str) -> PathBuf {
        self.b.at("ws").join(repo)
    }

    fn head(&self, repo: &str) -> String {
        git(&self.at(repo), &["rev-parse", "HEAD"])
    }

    fn has(&self, repo: &str, pin: &str) -> bool {
        git(&self.at(repo), &["cat-file", "--batch-all-objects", "--batch-check"]).contains(pin)
    }

    fn right(&self, args: &[&str]) -> Ran {
        let ran = self.b.run(&[&["sync"], args].concat());
        assert_eq!((ran.code, ran.out.lines().last()), (0, Some("SYNC: OK")), "{}", ran.out);
        assert!(!ran.out.contains("ERROR:"), "{}", ran.out);
        ran
    }

    fn wrong(&self, args: &[&str], code: i32, says: &str) {
        let ran = self.b.run(&[&["sync"], args].concat());
        let errors: Vec<&str> = ran.out.lines().filter(|l| l.starts_with("ERROR:")).collect();
        assert_eq!((ran.code, errors.len()), (code, 1), "{}", ran.out);
        assert!(errors[0].contains(says), "{says:?} in {}", errors[0]);
        assert!(!ran.out.contains("SYNC: OK"), "{}", ran.out);
    }

    fn no_leftovers(&self) {
        assert_eq!(fs::read_dir(self.b.at("ws/target/runs")).unwrap().count(), 0);
    }
}

#[test]
fn a_fresh_workshop_gets_each_repository_at_its_pin() {
    let shop = Shop::new("sync-fresh");
    let ran = shop.right(&[]);
    for repo in ["alpha", ".dot"] {
        let line = format!("sync: HEAD {repo} {}", shop.head(repo));
        assert!(ran.out.lines().any(|l| l == line), "{line:?} in {}", ran.out);
    }
    let workshop = format!("sync: HEAD workshop {}", git(&shop.b.at("ws"), &["rev-parse", "HEAD"]));
    assert!(ran.out.lines().any(|l| l == workshop), "{}", ran.out);
    assert!(
        ran.out
            .contains(&format!("sync: cloned alpha at {}\n", &shop.alpha[..12]))
    );
    assert!(!ran.out.contains("later"), "{}", ran.out);
    assert_eq!(
        (shop.head("alpha"), shop.head(".dot")),
        (shop.alpha.clone(), shop.dot.clone())
    );
    assert_eq!(git(&shop.at("alpha"), &["symbolic-ref", "--short", "HEAD"]), "main");
    assert_eq!(git(&shop.at("alpha"), &["status", "--porcelain"]), "");
    assert!(shop.at("alpha").join("README.md").is_file());
    assert!(!shop.at("later").exists());
    let patch = format!(
        "[patch.\"{}\"]\nalpha-crate = {{ path = \"{}\" }}\n",
        shop.url("alpha"),
        shop.b.path("ws/alpha")
    );
    assert_eq!(fs::read_to_string(shop.b.at(PATCH)).unwrap(), patch);
    shop.no_leftovers();
}

#[test]
fn a_clone_that_is_there_is_left_as_it_is() {
    let shop = Shop::synced("sync-again");
    let alpha = shop.at("alpha");
    fs::write(alpha.join("local.txt"), "mine\n").unwrap();
    let mine = commit(&alpha, "local");
    fs::write(alpha.join("README.md"), "dirty\n").unwrap();
    git(&shop.at(".dot"), &["checkout", "-q", "-b", "topic"]);
    let ran = shop.right(&[]);
    assert!(
        ran.out.contains(&format!("sync: HEAD alpha {mine} modified\n")),
        "{}",
        ran.out
    );
    assert!(!ran.out.contains("cloned"), "{}", ran.out);
    assert_eq!(shop.head("alpha"), mine);
    assert!(alpha.join("local.txt").is_file());
    assert_eq!(fs::read_to_string(alpha.join("README.md")).unwrap(), "dirty\n");
    assert_eq!(git(&shop.at(".dot"), &["symbolic-ref", "--short", "HEAD"]), "topic");
}

#[test]
fn a_clone_without_its_pin_is_named_and_kept() {
    let shop = Shop::synced("sync-lonely");
    fs::remove_dir_all(shop.at(".dot")).unwrap();
    fs::create_dir(shop.at(".dot")).unwrap();
    git(&shop.at(".dot"), &["init", "-q"]);
    fs::write(shop.at(".dot").join("f"), "l\n").unwrap();
    let lonely = commit(&shop.at(".dot"), "l");
    shop.wrong(&[], 1, &format!(".dot lacks pinned commit {}", shop.dot));
    assert_eq!(shop.head(".dot"), lonely);
}

#[test]
fn a_clone_that_fails_leaves_nothing_and_holds_up_no_other() {
    let shop = Shop::new("sync-fails");
    shop.manifest("0123456789012345678901234567890123456789");
    shop.wrong(&[], 1, "cannot clone .dot from file://");
    assert!(!shop.at(".dot").exists());
    assert_eq!(shop.head("alpha"), shop.alpha);
    assert!(fs::read_to_string(shop.b.at(PATCH)).unwrap().contains("alpha-crate"));
    shop.no_leftovers();
    shop.manifest(&shop.dot);
    fs::rename(shop.b.at("remotes/.dot"), shop.b.at("away")).unwrap();
    shop.wrong(&[], 1, "cannot clone .dot from file://");
    assert!(!shop.at(".dot").exists());
    shop.no_leftovers();
}

#[test]
fn what_is_no_clone_is_never_written_over() {
    let shop = Shop::synced("sync-in-the-way");
    let dot = shop.at(".dot");
    let says = "exists and is not a clone of .dot; move it away";
    fs::remove_dir_all(&dot).unwrap();
    shop.b.write("ws/.dot/notes.txt", "precious");
    shop.wrong(&[], 1, says);
    assert_eq!(fs::read_to_string(dot.join("notes.txt")).unwrap(), "precious");
    fs::remove_dir_all(&dot).unwrap();
    fs::write(&dot, "a file").unwrap();
    shop.wrong(&[], 1, says);
    assert_eq!(fs::read_to_string(&dot).unwrap(), "a file");
    fs::remove_file(&dot).unwrap();
    symlink("nowhere", &dot).unwrap();
    shop.wrong(&[], 1, says);
    fs::remove_file(&dot).unwrap();
    fs::create_dir(&dot).unwrap();
    shop.right(&[]);
    assert_eq!(shop.head(".dot"), shop.dot);
}

#[test]
fn files_that_appear_while_it_clones_are_kept() {
    let shop = Shop::synced("sync-raced");
    let config = format!(
        "[core]\nhooksPath = {}\n[protocol \"file\"]\nallow = always\n",
        shop.b.path("hooks")
    );
    shop.b.write(".gitconfig", &config);
    for code in [1, 0] {
        fs::remove_dir_all(shop.at(".dot")).unwrap();
        let dot = shop.b.path("ws/.dot");
        let hook = format!("mkdir -p '{dot}'\necho concurrent >'{dot}/notes.txt'\nexit {code}\n");
        shop.b.script(HOOK, &hook);
        shop.wrong(&[], 1, "cannot clone .dot");
        assert_eq!(
            fs::read_to_string(shop.at(".dot").join("notes.txt")).unwrap(),
            "concurrent\n"
        );
        assert!(!shop.at(".dot").join(".git").exists());
        shop.no_leftovers();
    }
}

#[test]
fn a_repository_comes_with_its_group() {
    let shop = Shop::synced("sync-group");
    shop.right(&["--group", "products"]);
    assert_eq!(shop.head("later"), shop.later);
    let patch = fs::read_to_string(shop.b.at(PATCH)).unwrap();
    for (name, repo) in [("alpha-crate", "alpha"), ("later-crate", "later")] {
        let line = format!("{name} = {{ path = \"{}\" }}\n", shop.at(repo).display());
        assert!(patch.contains(&line), "{line:?} in {patch}");
    }
}

#[test]
fn only_an_update_fetches_and_it_moves_nothing() {
    let shop = Shop::synced("sync-update");
    shop.b.write("remotes/alpha/third.txt", "third\n");
    let third = commit(&shop.b.at("remotes/alpha"), "third");
    shop.right(&[]);
    assert!(!shop.has("alpha", &third));
    shop.right(&["--update"]);
    assert!(shop.has("alpha", &third));
    assert_eq!(shop.head("alpha"), shop.alpha);
    fs::rename(shop.b.at("remotes/alpha"), shop.b.at("away")).unwrap();
    let ran = shop.right(&["--update"]);
    assert!(ran.out.contains("SKIP: sync: cannot fetch alpha"), "{}", ran.out);
}

#[test]
fn a_crate_cargo_cannot_read_is_named() {
    let shop = Shop::synced("sync-unread");
    shop.b.write("ws/alpha/Cargo.toml", "[package\n");
    let ran = shop.right(&[]);
    assert!(ran.out.contains("SKIP: sync: cargo cannot read alpha"), "{}", ran.out);
    assert_eq!(fs::read_to_string(shop.b.at(PATCH)).unwrap(), "");
}

#[test]
fn the_build_directory_may_be_on_another_disk() {
    let shop = Shop::new("sync-disk");
    let far = PathBuf::from(format!("/dev/shm/silica-sync-{}", std::process::id()));
    fs::create_dir(&far).unwrap();
    symlink(&far, shop.at("target")).unwrap();
    fs::create_dir(shop.at(".dot")).unwrap();
    let disk = |dir: &Path| fs::metadata(dir).unwrap().dev();
    let apart = disk(&far) != disk(&shop.b.at("ws"));
    let ran = shop.b.run(&["sync"]);
    fs::remove_dir_all(&far).unwrap();
    assert!(apart, "both are on one disk");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert_eq!(
        (shop.head("alpha"), shop.head(".dot")),
        (shop.alpha.clone(), shop.dot.clone())
    );
}

#[test]
fn an_argument_it_does_not_know_is_refused() {
    let shop = Shop::new("sync-arguments");
    for args in [&["--bogus"][..], &["--update", "--update"], &["--group", "mine"], &[""]] {
        shop.wrong(args, 2, "usage: dev sync [--update]");
    }
    assert!(!shop.at("alpha").exists());
}

#[test]
fn a_clone_of_another_repository_is_refused_and_one_off_its_pin_is_named() {
    let shop = Shop::synced("sync-origin");
    let alpha = shop.at("alpha");
    commit_file(&alpha);
    let ran = shop.b.run(&["sync"]);
    assert!(ran.code == 0 && ran.out.contains("sync: alpha is at "), "{}", ran.out);
    git(&alpha, &["remote", "set-url", "origin", &shop.url("later")]);
    shop.wrong(&[], 1, "alpha comes from ");
}

fn commit_file(dir: &Path) {
    fs::write(dir.join("moved"), "m\n").unwrap();
    commit(dir, "moved");
}

#[test]
fn a_named_branch_is_taken_where_a_repository_has_it_and_the_pin_where_not() {
    let shop = Shop::new("sync-branch");
    let remote = shop.b.at("remotes/alpha");
    git(&remote, &["checkout", "-qb", "topic"]);
    shop.b.write("remotes/alpha/topic.txt", "topic\n");
    let topic = commit(&remote, "topic");
    git(&remote, &["tag", "only-a-tag"]);
    let ran = shop.right(&["--branch", "topic"]);
    let says = format!("sync: cloned alpha at {} from its branch topic\n", &topic[..12]);
    assert!(ran.out.contains(&says), "{}", ran.out);
    assert_eq!((shop.head("alpha"), shop.head(".dot")), (topic, shop.dot.clone()));
    assert_eq!(git(&shop.at("alpha"), &["branch", "--show-current"]), "topic");
    for none in ["main", "opic", "only-a-tag", ""] {
        fs::remove_dir_all(shop.at("alpha")).unwrap();
        shop.right(&["--branch", none]);
        assert_eq!(shop.head("alpha"), shop.alpha, "{none:?}");
    }
    shop.right(&["--branch", "topic"]);
    assert_eq!(shop.head("alpha"), shop.alpha);
}

#[test]
fn a_branch_that_cannot_be_asked_about_is_no_missing_branch() {
    let shop = Shop::new("sync-branch-unasked");
    let refs = shop.b.at("remotes/alpha/.git/HEAD");
    let kept = fs::read(&refs).unwrap();
    fs::remove_file(&refs).unwrap();
    shop.wrong(&["--branch", "topic"], 1, "cannot ask alpha for its branch topic");
    assert!(!shop.at("alpha").exists());
    fs::write(&refs, kept).unwrap();
    for wrong in [
        &["--branch"][..],
        &["--branch", "a", "--branch", "b"],
        &["--branch", "-x"],
    ] {
        shop.wrong(wrong, 2, "usage: dev sync");
    }
    shop.no_leftovers();
}

#[test]
fn a_repository_by_name_comes_with_what_it_needs_and_nothing_else() {
    let shop = Shop::new("sync-alone");
    let listed = fs::read_to_string(shop.b.at("ws/workspace.toml")).unwrap();
    let needs = listed.replace(
        "publishes = [\"later-crate\"]",
        "publishes = [\"later-crate\"]\nneeds = [\"alpha\"]",
    );
    assert_ne!(listed, needs);
    shop.b.write("ws/workspace.toml", &needs);
    shop.right(&["alpha"]);
    assert_eq!(shop.head("alpha"), shop.alpha);
    assert!(!shop.at(".dot").exists() && !shop.at("later").exists());
    fs::remove_dir_all(shop.at("alpha")).unwrap();
    shop.right(&["--branch", "topic", "later"]);
    assert_eq!(
        (shop.head("alpha"), shop.head("later")),
        (shop.alpha.clone(), shop.later.clone())
    );
    assert!(!shop.at(".dot").exists());
    shop.wrong(&["beta"], 2, "beta is no repository of the workspace");
    shop.wrong(&["alpha", "--group", "core"], 2, "a repository or a group, not both");
}

#[test]
fn a_repository_is_cloned_where_the_workspace_says() {
    let shop = Shop::new("sync-path");
    let text = fs::read_to_string(shop.b.at("ws/workspace.toml")).unwrap();
    let said = "[repos.\".dot\"]\n";
    assert!(text.contains(said), "{text}");
    shop.b.write(
        "ws/workspace.toml",
        &text.replace(said, &format!("{said}path = \"dot\"\n")),
    );
    shop.right(&[]);
    assert_eq!(shop.head("dot"), shop.dot);
    assert!(!shop.at(".dot").exists());
    let deps = shop.b.run(&["landed"]);
    assert!(
        deps.out.contains(".dot") && !deps.out.contains("does not list"),
        "{}",
        deps.out
    );
}

#[test]
fn a_repository_that_offers_no_crate_is_not_fetched_for_another() {
    let shop = Shop::new("sync-offers");
    let listed = fs::read_to_string(shop.b.at("ws/workspace.toml")).unwrap();
    let needs = listed.replace(
        "publishes = [\"later-crate\"]",
        "publishes = [\"later-crate\"]\nneeds = [\".dot\"]",
    );
    let needs = needs.replace("publishes = []", "publishes = []\nneeds = [\"alpha\"]");
    assert_eq!(needs.matches("needs").count(), 2, "{needs}");
    shop.b.write("ws/workspace.toml", &needs);
    shop.right(&["later"]);
    assert!(!shop.at(".dot").exists(), "nothing of it can be used");
    assert_eq!(shop.head("alpha"), shop.alpha, "what it needs may offer some");
    shop.right(&[".dot"]);
    assert_eq!(shop.head(".dot"), shop.dot);
}

#[test]
fn a_module_that_is_missing_is_checked_out_and_one_that_is_there_is_left() {
    let mut shop = Shop::new("sync-modules");
    let alpha = shop.b.at("remotes/alpha");
    git(&alpha, &["submodule", "add", "-q", &shop.url("later"), "parts/later"]);
    git(&alpha.join("parts/later"), &["checkout", "-q", &shop.later]);
    git(&alpha, &["submodule", "add", "-q", &shop.url(".dot"), "parts/unwanted"]);
    shop.alpha = commit(&alpha, "modules");
    shop.manifest(&shop.dot);
    let listed = fs::read_to_string(shop.b.at("ws/workspace.toml")).unwrap();
    let crates = "publishes = [\"alpha-crate\"]\n";
    let more = format!("{crates}modules = [\"parts/later\"]\n");
    shop.b.write("ws/workspace.toml", &listed.replace(crates, &more));
    let url = shop.url("alpha");
    git(&shop.b.at("ws"), &["clone", "-q", &url, "alpha"]);
    let module = shop.at("alpha").join("parts/later");
    assert_eq!(fs::read_dir(&module).unwrap().count(), 0);
    shop.right(&["alpha"]);
    assert_eq!(git(&module, &["rev-parse", "HEAD"]), shop.later);
    assert_eq!(
        fs::read_dir(shop.at("alpha").join("parts/unwanted")).unwrap().count(),
        0
    );
    commit_file(&module);
    let moved = git(&module, &["rev-parse", "HEAD"]);
    shop.right(&["alpha"]);
    assert_eq!(git(&module, &["rev-parse", "HEAD"]), moved);
}

#[test]
fn a_fork_comes_with_the_commit_of_its_upstream_it_stands_on() {
    let mut b = Bench::new("sync-fork");
    b.env = rust_homes();
    b.write(".gitconfig", "[protocol \"file\"]\nallow = always\n");
    let base = remote(&b, "fork", None);
    let from = b.at("remotes/fork");
    git(&from, &["config", "uploadpack.allowAnySHA1InWant", "true"]);
    b.write("remotes/fork/ours/a.txt", "a\n");
    let pin = commit(&from, "ours");
    let url = format!("file://{}", from.display());
    let more = "upstream = \"https://x.invalid/fork\"\nowned = [\"ours\"]\n";
    let list = |base: &str| {
        let entry = format!("commit = \"{pin}\"\nurl = \"{url}\"\nbase = \"{base}\"\n{more}");
        b.lists(&[("fork", &entry)]);
    };
    list(&base);
    let clone = b.at("ws/fork");
    let holds = |commit: &str| {
        let mut ask = std::process::Command::new("git");
        let ask = ask.args(["cat-file", "-e", commit]).current_dir(&clone);
        ask.output().unwrap().status.success()
    };
    for way in ["cloned by it", "cloned before"] {
        let ran = b.run(&["sync", "fork"]);
        assert_eq!(ran.code, 0, "{way}: {}", ran.out);
        assert_eq!(git(&clone, &["rev-parse", "HEAD"]), pin, "{way}");
        assert!(holds(&base), "{way}: {}", ran.out);
        assert!(!holds(&format!("{pin}^")), "{way}: its history came with it");
        fs::remove_dir_all(&clone).unwrap();
        git(&b.at("ws"), &["clone", "-q", "--depth=1", &url, "fork"]);
        assert!(!holds(&base));
    }
    list(&"1".repeat(40));
    let ran = b.run(&["sync", "fork"]);
    let says = "SKIP: sync: cannot fetch 111111111111, the commit fork stands on\n";
    assert!(ran.code == 0 && ran.out.contains(says), "{}", ran.out);
}

#[test]
fn a_fork_at_the_branch_that_was_asked_for_needs_no_pin() {
    let mut b = Bench::new("sync-fork-branch");
    b.env = rust_homes();
    b.write(".gitconfig", "[protocol \"file\"]\nallow = always\n");
    let pin = remote(&b, "fork", None);
    let from = b.at("remotes/fork");
    git(&from, &["config", "uploadpack.allowAnySHA1InWant", "true"]);
    git(&from, &["checkout", "-qb", "topic"]);
    b.write("remotes/fork/a.txt", "a\n");
    let head = commit(&from, "topic");
    let url = format!("file://{}", from.display());
    let entry = format!("commit = \"{pin}\"\nurl = \"{url}\"\nupstream = \"https://x.invalid/fork\"\n");
    b.lists(&[("fork", &entry)]);
    for way in ["cloned by it", "cloned before"] {
        let ran = b.run(&["sync", "--branch", "topic", "fork"]);
        assert_eq!(ran.code, 0, "{way}: {}", ran.out);
        assert_eq!(git(&b.at("ws/fork"), &["rev-parse", "HEAD"]), head, "{way}");
    }
    for asked in [&["sync", "fork"][..], &["sync", "--branch", "other", "fork"]] {
        let ran = b.run(asked);
        let says = format!("ERROR: sync: fork lacks pinned commit {pin}\n");
        assert!(ran.code == 1 && ran.out.contains(&says), "{}", ran.out);
    }
}
