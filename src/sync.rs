use crate::cargo::metadata;
use crate::check_deps::plain_url;
use crate::files::{Scratch, entries, put, replace};
use crate::git::{git, quiet};
use crate::pin::{faults, short};
use crate::workspace::{Out, Repo, Workspace, whole as whole_tree};
use crate::{Done, Stop, groups};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

const USAGE: &str = "usage: dev sync [--update] [--branch NAME] [--group core|products|toolchain]... | [repository]...";
const ANY_REMOTE: [&str; 2] = ["-c", "protocol.allow=always"];
const NOTHING_BEHIND: [&str; 4] = ["-c", "maintenance.autoDetach=false", "-c", "gc.autoDetach=false"];

fn branch(args: &[String]) -> Result<(Option<&str>, Vec<String>), String> {
    let Some(at) = args.iter().position(|a| a == "--branch") else {
        return Ok((None, args.to_vec()));
    };
    let name = args.get(at + 1).filter(|n| !n.starts_with('-')).ok_or(USAGE)?;
    let rest = [&args[..at], &args[at + 2..]].concat();
    Ok((Some(name.as_str()).filter(|n| !["", "main"].contains(n)), rest))
}

fn named(args: &[String]) -> (Vec<String>, Vec<String>) {
    let value = |i: usize| i > 0 && args[i - 1] == "--group";
    let mut parts = (Vec::new(), Vec::new());
    for (i, arg) in args.iter().enumerate() {
        let name = !arg.is_empty() && !arg.starts_with('-') && !value(i);
        if name { &mut parts.0 } else { &mut parts.1 }.push(arg.clone());
    }
    parts
}

fn chosen<'a>(workspace: &'a Workspace, names: &[String], groups: &[String]) -> Result<Vec<&'a Repo>, String> {
    if names.is_empty() {
        return Ok(workspace.of(groups));
    }
    if !groups.is_empty() {
        return Err(format!("a repository or a group, not both ({USAGE})"));
    }
    let mut wanted = BTreeSet::new();
    for name in names {
        let repo = workspace.manifest.repo(name);
        let repo = repo.ok_or_else(|| format!("{name} is no repository of the workspace ({USAGE})"))?;
        wanted.insert(repo.name.as_str());
        let below = workspace.manifest.below(name).into_iter();
        wanted.extend(below.filter(|n| workspace.manifest.repo(n).is_some_and(|r| !r.publishes.is_empty())));
    }
    let all = workspace.manifest.repos.iter();
    Ok(all.filter(|r| wanted.contains(r.name.as_str())).collect())
}

pub fn run(args: &[String]) -> Done {
    let (branch, rest) = branch(args)?;
    let (names, rest) = named(&rest);
    let (flags, groups) = groups(&rest, &["--update"], USAGE)?;
    let workspace = Workspace::find()?;
    let out = workspace.out()?;
    let mut good = true;
    for repo in chosen(&workspace, &names, &groups)? {
        if let Err(why) = clone(&workspace, &out, repo, branch, !flags.is_empty()) {
            println!("ERROR: sync: {why}");
            good = false;
        }
    }
    if out.dir == workspace.root.join("target") {
        replace(&out.dir.join("cargo-patch.toml"), &cargo_patch(&workspace))?;
        println!("sync: wrote target/cargo-patch.toml");
    }
    if !good {
        return Err(Stop::Failed);
    }
    say_heads(&workspace)?;
    println!("SYNC: OK");
    Ok(())
}

struct Wanted<'a> {
    commit: String,
    branch: Option<&'a str>,
}

fn wanted<'a>(workspace: &Workspace, repo: &Repo, branch: Option<&'a str>) -> Result<Wanted<'a>, String> {
    if let Some(name) = branch {
        let head = format!("refs/heads/{name}");
        let ask = [&ANY_REMOTE[..], &["ls-remote", &repo.url, &head]].concat();
        let said = git(&workspace.root, &ask);
        let said = said.ok_or_else(|| format!("cannot ask {} for its branch {name}", repo.name))?;
        let mut lines = said.lines().filter_map(|l| l.split_once('\t'));
        if let Some((commit, _)) = lines.find(|(_, r)| *r == head) {
            let commit = commit.to_string();
            return Ok(Wanted { commit, branch });
        }
    }
    let commit = repo.commit.clone();
    Ok(Wanted { commit, branch: None })
}

fn clone(workspace: &Workspace, out: &Out, repo: &Repo, branch: Option<&str>, update: bool) -> Result<(), String> {
    let (name, url, pin) = (&repo.name, &repo.url, &repo.commit);
    let dir = workspace.dir(repo);
    if dir.join(".git").exists() {
        if update && quiet(&dir, &[&ANY_REMOTE[..], &["fetch", "--quiet", url]].concat()).is_none() {
            println!("SKIP: sync: cannot fetch {name} (no network?)");
        }
        let on = quiet(&dir, &["symbolic-ref", "-q", "--short", "HEAD"]);
        let asked = branch.is_some() && on.as_deref() == branch;
        if !asked && quiet(&dir, &["cat-file", "-e", &format!("{pin}^{{commit}}")]).is_none() {
            return Err(format!("{name} lacks pinned commit {pin}"));
        }
        let origin = quiet(&dir, &["config", "--get", "remote.origin.url"]).unwrap_or_default();
        if plain_url(&origin) != plain_url(url) {
            return Err(format!("{name} comes from {origin:?}, not {url}"));
        }
        let head = quiet(&dir, &["rev-parse", "HEAD"]).unwrap_or_default();
        if head != *pin {
            println!(
                "sync: {name} is at {}, not its pin {} (left as it is)",
                short(&head),
                short(pin)
            );
        }
        stands(repo, &dir);
        return modules(repo, &dir);
    }
    let taken = fs::symlink_metadata(&dir).is_ok_and(|m| !m.is_dir());
    if taken || !entries(&dir).is_empty() {
        let dir = dir.display();
        return Err(format!("{dir} exists and is not a clone of {name}; move it away"));
    }
    let want = wanted(workspace, repo, branch)?;
    let stage = Scratch::new(&out.dir.join("runs"), &format!("checkout-{name}"))?;
    let cannot = || format!("cannot clone {name} from {url} at {}", want.commit);
    if repo.upstream.is_some() {
        shallow(repo, &want, &stage.0).ok_or_else(cannot)?;
    } else {
        whole(repo, &want, &stage.0).ok_or_else(cannot)?;
    }
    stands(repo, &stage.0);
    modules(repo, &stage.0)?;
    if !put(&stage.0, &dir) {
        return Err(cannot());
    }
    if repo.upstream.is_some()
        && want.branch.is_none()
        && let Some(wrong) = faults(workspace, repo).into_iter().next()
    {
        return Err(wrong);
    }
    let from = want.branch.map_or(String::new(), |b| format!(" from its branch {b}"));
    println!("sync: cloned {name} at {}{from}", short(&want.commit));
    Ok(())
}

fn stands(repo: &Repo, dir: &Path) {
    let Some(base) = repo.base.as_ref().filter(|_| whole_tree(dir)) else {
        return;
    };
    if quiet(dir, &["cat-file", "-e", &format!("{base}^{{commit}}")]).is_some() {
        return;
    }
    let shallow = quiet(dir, &["rev-parse", "--is-shallow-repository"]).as_deref() == Some("true");
    let depth: &[&str] = if shallow { &["--depth=1"] } else { &[] };
    let fetch = [&["fetch", "-q", "--no-tags"], depth, &[&repo.url, base]].concat();
    if quiet(dir, &[&NOTHING_BEHIND[..], &ANY_REMOTE, &fetch].concat()).is_none() {
        println!(
            "SKIP: sync: cannot fetch {}, the commit {} stands on",
            short(base),
            repo.name
        );
    }
}

fn modules(repo: &Repo, dir: &Path) -> Result<(), String> {
    let absent = repo.modules.iter().filter(|m| entries(&dir.join(m)).is_empty());
    let absent: Vec<&str> = absent.map(String::as_str).collect();
    if absent.is_empty() {
        return Ok(());
    }
    let update = ["submodule", "update", "-q", "--init", "--checkout", "--depth=1", "--"];
    let done = git(dir, &[&NOTHING_BEHIND[..], &update, &absent].concat());
    let cannot = || format!("cannot check out {}'s pinned {}", repo.name, absent.join(" and "));
    done.map(|_| ()).ok_or_else(cannot)
}

fn whole(repo: &Repo, want: &Wanted, stage: &Path) -> Option<()> {
    let clone = ["clone", "--quiet", "--no-checkout", &repo.url, "."];
    quiet(stage, &[&ANY_REMOTE[..], &clone].concat())?;
    quiet(
        stage,
        &["checkout", "--quiet", "-B", want.branch.unwrap_or("main"), &want.commit],
    )?;
    Some(())
}

fn shallow(repo: &Repo, want: &Wanted, stage: &Path) -> Option<()> {
    let steps: [&[&str]; 4] = [
        &["init", "-q", "-b", "main"],
        &["remote", "add", "origin", &repo.url],
        &["fetch", "-q", "--no-tags", "--depth=1", "origin", &want.commit],
        &["checkout", "-q", "-B", want.branch.unwrap_or("main"), &want.commit],
    ];
    for step in steps {
        git(stage, &[&NOTHING_BEHIND[..], &ANY_REMOTE, step].concat())?;
    }
    Some(())
}

fn cargo_patch(workspace: &Workspace) -> String {
    let mut text = String::new();
    for (repo, dir) in workspace.cloned().filter(|(r, _)| !r.publishes.is_empty()) {
        let manifest = dir.join("Cargo.toml");
        if !manifest.is_file() {
            continue;
        }
        let Some(all) = metadata(&dir, &manifest) else {
            let name = &repo.name;
            println!("SKIP: sync: cargo cannot read {name}, so target/cargo-patch.toml leaves it out");
            continue;
        };
        text.push_str(&format!("[patch.\"{}\"]\n", repo.url));
        for package in all.list("packages") {
            let Some(name) = package.text("name").filter(|n| repo.publishes.iter().any(|p| p == n)) else {
                continue;
            };
            if let Some(at) = package.text("manifest_path") {
                let at = Path::new(at).parent().unwrap_or(&dir).display();
                text.push_str(&format!("{name} = {{ path = \"{at}\" }}\n"));
            }
        }
    }
    text
}

fn say_heads(workspace: &Workspace) -> Result<(), String> {
    let mut places = vec![("workshop", workspace.root.clone())];
    places.extend(workspace.cloned().map(|(r, dir)| (r.name.as_str(), dir)));
    for (repo, dir) in places.iter().filter(|(_, dir)| dir.join(".git").exists()) {
        let head = git(dir, &["rev-parse", "--verify", "HEAD"]).ok_or(format!("cannot identify {repo}"))?;
        let status = ["status", "--porcelain", "--untracked-files=normal"];
        let changes = git(dir, &status).ok_or(format!("cannot inspect {repo}"))?;
        let modified = if changes.is_empty() { "" } else { " modified" };
        println!("sync: HEAD {repo} {head}{modified}");
    }
    Ok(())
}
