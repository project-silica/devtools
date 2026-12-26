use crate::bench::{Bench, Ran, git};
use std::fs;
use std::path::Path;

fn publish(dir: &Path, what: &str) {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-qm", what]);
    git(dir, &["push", "-q", "origin", "main"]);
}

fn repo(b: &Bench, name: &str, at: &str) {
    let (origin, dir) = (b.path(&format!("origin/{name}.git")), b.at(at));
    git(&b.dir, &["init", "-q", "--bare", "-b", "main", &origin]);
    fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["remote", "add", "origin", &origin]);
    fs::write(dir.join("f"), name).unwrap();
    publish(&dir, name);
}

fn workshop(name: &str) -> Bench {
    let b = Bench::new(name);
    b.write("ws/.gitignore", "idl\nos\n");
    repo(&b, "workshop", "ws");
    repo(&b, "idl", "ws/idl");
    repo(&b, "os", "ws/os");
    b
}

fn only(ran: &Ran, line: &str) {
    assert_eq!(ran.code, 1, "{}", ran.out);
    let begins = ran.out.lines().filter(|l| l.starts_with(line)).count();
    assert_eq!(begins, 1, "{line:?} in {}", ran.out);
}

fn all_landed(ran: &Ran) {
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert!(
        ran.out.starts_with("LANDED: ") && !ran.out.contains("UNLANDED"),
        "{}",
        ran.out
    );
}

#[test]
fn everything_on_main_has_landed_and_an_unknown_option_is_refused() {
    let b = workshop("landed-clean");
    all_landed(&b.run(&["landed"]));
    all_landed(&b.run(&["landed"]));
    assert_eq!(b.run(&["landed", "--bogus"]).code, 2);
}

#[test]
fn branches_and_worktrees_are_named() {
    let b = workshop("landed-branches");
    let idl = b.at("ws/idl");
    git(&idl, &["branch", "side"]);
    only(&b.run(&["landed"]), "UNLANDED: idl: branch side (");
    git(&idl, &["push", "-q", "origin", "side"]);
    git(&idl, &["branch", "-q", "-D", "side"]);
    only(&b.run(&["landed"]), "UNLANDED: idl: remote branch side");
    git(&idl, &["push", "-q", "origin", ":side"]);
    let tree = b.path("wt");
    git(&idl, &["worktree", "add", "-q", "--detach", &tree, "HEAD"]);
    only(&b.run(&["landed"]), &format!("UNLANDED: idl: worktree {tree}"));
    git(&idl, &["worktree", "remove", "--force", &tree]);
    let ws = b.at("ws");
    git(&ws, &["checkout", "-q", "-b", "work"]);
    let ran = b.run(&["landed"]);
    only(&ran, "UNLANDED: workshop: is on work, not main");
    only(&ran, "UNLANDED: workshop: branch work (");
    git(&ws, &["checkout", "-q", "main"]);
    git(&ws, &["branch", "-q", "-D", "work"]);
    all_landed(&b.run(&["landed"]));
}

#[test]
fn work_not_committed_not_pushed_or_not_pulled_is_named() {
    let b = workshop("landed-work");
    let idl = b.at("ws/idl");
    b.write("ws/idl/f", "more");
    only(&b.run(&["landed"]), "UNLANDED: idl: 1 modified or untracked files");
    git(&idl, &["commit", "-qam", "more"]);
    only(
        &b.run(&["landed"]),
        "UNLANDED: idl: main has 1 commits origin/main lacks",
    );
    git(&idl, &["push", "-q", "origin", "main"]);
    git(&b.dir, &["clone", "-q", &b.path("origin/idl.git"), "peer"]);
    b.write("peer/f", "next");
    publish(&b.at("peer"), "next");
    git(&idl, &["fetch", "-q", "origin"]);
    only(
        &b.run(&["landed"]),
        "UNLANDED: idl: main is behind origin/main by 1 commit",
    );
    git(&idl, &["merge", "-q", "--ff-only", "origin/main"]);
    b.write("ws/os/left.txt", "stray");
    only(&b.run(&["landed"]), "UNLANDED: os: 1 modified or untracked files");
    fs::remove_file(b.at("ws/os/left.txt")).unwrap();
    all_landed(&b.run(&["landed"]));
}

#[test]
fn open_pull_requests_are_named_and_a_failed_question_hides_no_other() {
    let mut b = workshop("landed-pulls");
    let gh = "case \"$PWD\" in\n*/idl) exit 1 ;;\n*/os) printf '42\\topen-branch\\tA pending change\\n' ;;\nesac\n";
    b.script("bin/gh", gh);
    b.env.push((
        "PATH".into(),
        format!("{}:{}", b.path("bin"), std::env::var("PATH").unwrap()),
    ));
    let ran = b.run(&["landed", "--remote"]);
    only(&ran, "UNLANDED: idl: cannot list open pull requests");
    only(
        &ran,
        "UNLANDED: os: open pull request #42 (open-branch): A pending change",
    );
}

#[test]
fn work_put_away_hidden_or_kept_in_a_repository_nobody_lists_is_named() {
    let b = workshop("landed-forgotten");
    let idl = b.at("ws/idl");
    b.write("ws/idl/f", "later");
    git(&idl, &["stash", "-q"]);
    only(&b.run(&["landed"]), "UNLANDED: idl: stash of ");
    git(&idl, &["stash", "drop", "-q"]);
    git(&idl, &["update-index", "--assume-unchanged", "f"]);
    only(&b.run(&["landed"]), "UNLANDED: idl: f is hidden from git status");
    git(&idl, &["update-index", "--no-assume-unchanged", "f"]);
    all_landed(&b.run(&["landed"]));
    b.write("ws/.git/info/exclude", "stray\n");
    git(&b.dir, &["init", "-q", "ws/stray"]);
    only(
        &b.run(&["landed"]),
        "UNLANDED: stray: is a repository workspace.toml does not list",
    );
}

#[test]
fn a_question_git_does_not_answer_is_not_a_no() {
    let mut b = workshop("landed-broken");
    let broken = "case \" $* \" in *\" $BROKEN \"*) exit 1 ;; esac\nPATH=${PATH#*:} exec git \"$@\"\n";
    b.script("bin/git", broken);
    let path = format!("{}:{}", b.path("bin"), std::env::var("PATH").unwrap());
    b.env = vec![("PATH".into(), path), ("BROKEN".into(), "nothing".into())];
    all_landed(&b.run(&["landed"]));
    let asked = [
        "symbolic-ref",
        "refs/heads",
        "refs/remotes/origin",
        "worktree",
        "rev-list",
        "status",
        "stash",
        "ls-files",
    ];
    let believed: Vec<&str> = asked
        .into_iter()
        .filter(|question| {
            b.env[1].1 = question.to_string();
            b.run(&["landed"]).code != 1
        })
        .collect();
    assert!(believed.is_empty(), "taken for a no: {believed:?}");
}
