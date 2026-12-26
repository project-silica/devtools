use crate::files::replace;
use crate::git::{git, own, quiet};
use crate::landed::hidden;
use crate::workspace::{FILE, Repo, Workspace, last, with_pins};
use crate::{Done, Stop, groups, stop};
use std::fs;
use std::path::Path;

const USAGE: &str = "usage: dev pin [--check] [--group core|products|toolchain]...";
const MAIN: [&str; 3] = ["rev-parse", "--verify", "refs/heads/main"];
const PUBLISHED: &str = "refs/remotes/origin/main";

pub fn run(args: &[String]) -> Done {
    let (flags, groups) = groups(args, &["--check"], USAGE)?;
    let workspace = Workspace::find()?;
    let repos = workspace.of(&groups);
    if flags.is_empty() {
        pin(&workspace, &repos)
    } else {
        check(&workspace, &repos)
    }
}

fn published(dir: &Path, main: &str) -> bool {
    quiet(dir, &["merge-base", "--is-ancestor", main, PUBLISHED]).is_some()
}

pub fn short(pin: &str) -> &str {
    pin.get(..12).unwrap_or(pin)
}

fn changes(dir: &Path) -> Option<String> {
    git(
        dir,
        &[
            "status",
            "--porcelain",
            "--untracked-files=all",
            "--ignore-submodules=none",
        ],
    )
}

fn unclean(name: &str, dir: &Path) -> Option<String> {
    let Some(hidden) = hidden(dir) else {
        return Some(format!("cannot inspect {name}"));
    };
    if let Some(file) = hidden.first() {
        return Some(format!("{name}: {file} is hidden from git status"));
    }
    match changes(dir) {
        None => Some(format!("cannot inspect {name}")),
        Some(changes) => (!changes.is_empty()).then(|| format!("{name} has modified or untracked files")),
    }
}

fn failed(wrong: &[String]) -> Done {
    wrong.iter().for_each(|w| println!("ERROR: pin: {w}"));
    Err(Stop::Failed)
}

fn check(workspace: &Workspace, repos: &[&Repo]) -> Done {
    let wrong: Vec<String> = repos.iter().flat_map(|r| faults(workspace, r)).collect();
    if !wrong.is_empty() {
        return failed(&wrong);
    }
    println!("PIN: CHECK OK");
    Ok(())
}

pub fn faults(workspace: &Workspace, repo: &Repo) -> Vec<String> {
    let (name, dir) = (&repo.name, workspace.dir(repo));
    if !dir.join(".git").exists() {
        return vec![format!("{name} is not cloned")];
    }
    if !own(&dir) {
        return vec![format!("{name} is not its own checkout")];
    }
    let mut wrong = Vec::new();
    let head = git(&dir, &["rev-parse", "-q", "--verify", "HEAD"]).unwrap_or_default();
    if head != repo.commit {
        wrong.push(format!("{name} is at {}, pinned {}", short(&head), short(&repo.commit)));
    }
    let known = head == repo.commit && quiet(&dir, &["rev-parse", "--verify", PUBLISHED]).is_some();
    if known && !published(&dir, &repo.commit) {
        wrong.push(format!("{name}'s pin {} is not on its main", short(&repo.commit)));
    }
    wrong.extend(unclean(name, &dir));
    let pin = |to: &str| workspace.manifest.repo(to).map(|r| r.commit.clone());
    wrong.extend(links(repo, &dir, &pin));
    wrong
}

fn links(repo: &Repo, dir: &Path, pin: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    let name = &repo.name;
    let mut wrong = Vec::new();
    for path in repo.links.iter().chain(&repo.modules) {
        let line = git(dir, &["ls-tree", "HEAD", "--", path]).unwrap_or_default();
        let link = line.strip_prefix("160000 commit ").and_then(|l| l.split_once('\t'));
        let Some((want, _)) = link.filter(|(_, at)| at == path) else {
            wrong.push(format!("{name}/{path} is not a gitlink"));
            continue;
        };
        if repo.links.contains(path) && pin(last(path)).as_deref() != Some(want) {
            wrong.push(format!("{name}/{path} does not match the pin of {}", last(path)));
        }
        let module = dir.join(path);
        let there = || git(&module, &["rev-parse", "--verify", "HEAD"]);
        if repo.modules.contains(path) && (!own(&module) || there().as_deref() != Some(want)) {
            wrong.push(format!("{name}/{path} must be checked out at {want}"));
        }
    }
    wrong.dedup();
    wrong
}

fn pin(workspace: &Workspace, repos: &[&Repo]) -> Done {
    let (mut pins, mut wrong) = (Vec::new(), Vec::new());
    for repo in repos {
        let (name, dir) = (&repo.name, workspace.dir(repo));
        if !dir.join(".git").exists() {
            continue;
        }
        match quiet(&dir, &MAIN) {
            Some(main) if main != repo.commit && !published(&dir, &main) => {
                wrong.push(format!(
                    "{name}'s main {} is not published (push it, or fetch origin)",
                    short(&main)
                ));
            }
            Some(main) => pins.push((name.clone(), main)),
            None => wrong.push(format!("{name} has no main")),
        }
    }
    let pin = |to: &str| {
        let new = pins.iter().find(|(name, _)| name == to).map(|(_, pin)| pin.clone());
        new.or_else(|| workspace.manifest.repo(to).map(|r| r.commit.clone()))
    };
    for repo in repos.iter().filter(|r| !r.links.is_empty()) {
        let dir = workspace.dir(repo);
        if dir.join(".git").exists() {
            wrong.extend(unclean(&repo.name, &dir));
            wrong.extend(links(repo, &dir, &pin));
        }
    }
    if !wrong.is_empty() {
        return failed(&wrong);
    }
    let old = |name: &str| workspace.manifest.repo(name).map(|r| r.commit.as_str());
    pins.retain(|(name, pin)| old(name) != Some(pin));
    if pins.is_empty() {
        println!("PIN: unchanged");
        return Ok(());
    }
    let file = workspace.root.join(FILE);
    let text = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let new = with_pins(&text, &pins);
    let kept = crate::workspace::Manifest::parse(&new)?;
    if pins
        .iter()
        .any(|(name, pin)| kept.repo(name).is_none_or(|r| r.commit != *pin))
    {
        return stop(format!("cannot set the pins in {FILE}"));
    }
    replace(&file, &new)?;
    let moved: Vec<&str> = pins.iter().map(|(name, _)| name.as_str()).collect();
    println!("PIN: {}", moved.join(" "));
    Ok(())
}
