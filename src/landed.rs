use crate::git::{ask, quiet as git};
use crate::workspace::Workspace;
use crate::{Done, Stop, stop};
use std::fs;
use std::path::Path;
use std::thread;

pub fn run(args: &[String]) -> Done {
    let remote = match args {
        [] => false,
        [one] if one == "--remote" => true,
        _ => return stop("usage: dev landed [--remote]"),
    };
    let workspace = Workspace::find()?;
    let mut places = vec![("workshop", workspace.root.clone())];
    places.extend(workspace.cloned().map(|(r, dir)| (r.name.as_str(), dir)));
    places.retain(|(_, dir)| dir.join(".git").exists());
    let found: Vec<(&str, Vec<String>)> = thread::scope(|s| {
        let looks: Vec<_> = places
            .iter()
            .map(|(name, dir)| (*name, s.spawn(move || look(dir, remote))))
            .collect();
        looks
            .into_iter()
            .map(|(name, look)| {
                (
                    name,
                    look.join().unwrap_or_else(|_| vec!["could not be looked at".into()]),
                )
            })
            .collect()
    });
    let unlisted = workspace.unlisted();
    let mut landed = true;
    for (repo, all) in &found {
        for one in all {
            println!("UNLANDED: {repo}: {one}");
            landed = false;
        }
    }
    for name in unlisted {
        println!("UNLANDED: {name}: is a repository workspace.toml does not list");
        landed = false;
    }
    if !landed {
        return Err(Stop::Failed);
    }
    println!("LANDED: every repository is on main, pushed, with no other branch or worktree");
    Ok(())
}

fn look(dir: &Path, remote: bool) -> Vec<String> {
    let mut found = Vec::new();
    if remote {
        let fetch = [
            "-c",
            "protocol.allow=always",
            "fetch",
            "--quiet",
            "--prune",
            "origin",
            "+refs/heads/*:refs/remotes/origin/*",
        ];
        if git(dir, &fetch).is_none() {
            found.push("cannot fetch origin".into());
        }
    }
    let on = git(dir, &["symbolic-ref", "-q", "--short", "HEAD"]).unwrap_or_else(|| "a detached commit".into());
    if on != "main" {
        found.push(format!("is on {on}, not main"));
    }
    let mut unanswered = Vec::new();
    let mut refs = |under: &str| {
        let named = git(
            dir,
            &[
                "for-each-ref",
                "--format=%(refname)%09%(objectname:short) %(subject)",
                under,
            ],
        );
        let named = named.unwrap_or_else(|| {
            unanswered.push(format!("cannot list {under}"));
            String::new()
        });
        let prefix = format!("{under}/");
        let one = |l: &str| {
            l.split_once('\t')
                .map(|(name, at)| (name.trim_start_matches(&prefix).to_string(), at.to_string()))
        };
        named.lines().filter_map(one).collect::<Vec<_>>()
    };
    for (branch, at) in refs("refs/heads").into_iter().filter(|(b, _)| b != "main") {
        found.push(format!("branch {branch} ({})", at.chars().take(72).collect::<String>()));
    }
    for (branch, _) in refs("refs/remotes/origin")
        .into_iter()
        .filter(|(b, _)| b != "main" && b != "HEAD")
    {
        found.push(format!("remote branch {branch}"));
    }
    let top = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    found.append(&mut unanswered);
    let trees = git(dir, &["worktree", "list", "--porcelain"]);
    if trees.is_none() {
        found.push("cannot list worktrees".into());
    }
    for tree in trees.unwrap_or_default().lines() {
        if let Some(tree) = tree.strip_prefix("worktree ").filter(|t| Path::new(t) != top) {
            found.push(format!("worktree {tree}"));
        }
    }
    let counts = git(
        dir,
        &[
            "rev-list",
            "--left-right",
            "--count",
            "refs/heads/main...refs/remotes/origin/main",
        ],
    );
    match counts.as_deref().and_then(|c| c.split_once('\t')) {
        Some((ahead, behind)) => {
            if ahead != "0" {
                found.push(format!("main has {ahead} commits origin/main lacks"));
            }
            if behind != "0" {
                found.push(format!("main is behind origin/main by {behind} commit(s)"));
            }
        }
        None => found.push("cannot compare main with origin/main".into()),
    }
    match git(dir, &["status", "--porcelain", "--untracked-files=all"]) {
        None => found.push("cannot inspect working tree".into()),
        Some(changes) if !changes.is_empty() => {
            found.push(format!("{} modified or untracked files", changes.lines().count()));
        }
        Some(_) => {}
    }
    let stashes = git(dir, &["stash", "list", "--format=%cs %gs"]);
    if stashes.is_none() {
        found.push("cannot list stashes".into());
    }
    for kept in stashes.unwrap_or_default().lines() {
        found.push(format!("stash of {}", kept.chars().take(72).collect::<String>()));
    }
    match hidden(dir) {
        None => found.push("cannot list files".into()),
        Some(files) => found.extend(files.iter().map(|f| format!("{f} is hidden from git status"))),
    }
    if remote {
        match pull_requests(dir) {
            None => found.push("cannot list open pull requests".into()),
            Some(open) => found.extend(open),
        }
    }
    found
}

pub fn hidden(dir: &Path) -> Option<Vec<String>> {
    let listed = git(dir, &["ls-files", "-v"])?;
    let files = listed.lines().filter_map(|l| l.split_once(' '));
    let hidden = files.filter(|(tag, file)| {
        tag.starts_with(|c: char| c.is_ascii_lowercase()) || *tag == "S" && fs::symlink_metadata(dir.join(file)).is_ok()
    });
    Some(hidden.map(|(_, file)| file.to_string()).collect())
}

fn pull_requests(dir: &Path) -> Option<Vec<String>> {
    let url = git(dir, &["remote", "get-url", "origin"])?;
    let row = ".[] | [.number, .headRefName, .title] | @tsv";
    let list = [
        "pr",
        "list",
        "--repo",
        &url,
        "--state",
        "open",
        "--limit",
        "1000",
        "--json",
        "number,headRefName,title",
    ];
    let open = ask(dir, "gh", &[&list[..], &["--jq", row]].concat())?;
    let one = |l: &str| {
        let mut f = l.splitn(3, '\t');
        Some(format!(
            "open pull request #{} ({}): {}",
            f.next()?,
            f.next()?,
            f.next()?
        ))
    };
    Some(open.lines().filter_map(one).collect())
}
