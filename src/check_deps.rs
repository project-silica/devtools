use crate::cargo::metadata;
use crate::files::{entries, name, under, walk};
use crate::git::{listed, quiet};
use crate::json::Json;
use crate::rules::theirs;
use crate::sha256;
use crate::workspace::{Repo, Workspace};
use crate::{Done, Stop, stop};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;

const LAW: &str = "(not allowed: spec/SPEC.md section 4, Dependencies)";

struct Repos<'a> {
    workspace: &'a Workspace,
    dirs: Vec<(&'a Repo, PathBuf)>,
    tops: Vec<(String, BTreeSet<String>)>,
}

pub fn run(args: &[String]) -> Done {
    if let Some(arg) = args.first() {
        println!("usage: dev check-deps");
        return stop(format!("unknown argument: {arg}"));
    }
    let workspace = Workspace::find()?;
    let real = |(r, d): (_, PathBuf)| Some((r, fs::canonicalize(d).ok()?));
    let dirs: Vec<(&Repo, PathBuf)> = workspace.cloned().filter_map(real).collect();
    let mut tops: Vec<_> = dirs.iter().map(|(r, d)| (r.name.clone(), top(d))).collect();
    if tops.iter().any(|(name, _)| name == "os") {
        tops.push(("tools".into(), top(&workspace.root.join("tools"))));
    }
    let repos = Repos {
        workspace: &workspace,
        dirs,
        tops,
    };
    let mut lines = repos.unlisted();
    let looked: Vec<Vec<String>> = thread::scope(|s| {
        let repos = &repos;
        let looks: Vec<_> = repos
            .dirs
            .iter()
            .map(|(repo, dir)| s.spawn(move || repos.check(repo, dir)))
            .collect();
        let look = |l: thread::ScopedJoinHandle<Vec<String>>| {
            l.join()
                .unwrap_or_else(|_| vec!["ERROR: check-deps: a check stopped".into()])
        };
        looks.into_iter().map(look).collect()
    });
    lines.extend(looked.concat());
    lines.iter().for_each(|l| println!("{l}"));
    if lines.iter().any(|l| l.starts_with("ERROR")) {
        return Err(Stop::Failed);
    }
    println!("CHECK-DEPS: OK");
    Ok(())
}

fn top(dir: &Path) -> BTreeSet<String> {
    match quiet(dir, &["ls-files", "--cached"]) {
        Some(files) => files
            .lines()
            .filter_map(|f| f.split('/').next())
            .map(String::from)
            .collect(),
        None => BTreeSet::new(),
    }
}

fn plain_url(url: &str) -> String {
    let url = url.strip_prefix("git+").unwrap_or(url).to_lowercase();
    let url = url.split(['?', '#']).next().unwrap_or("");
    let url = url.split_once("://").map_or(url, |(_, rest)| rest);
    let url = url.split_once('@').map_or(url, |(_, rest)| rest);
    let url = url.strip_prefix("www.").unwrap_or(url).trim_end_matches('/');
    url.strip_suffix(".git")
        .unwrap_or(url)
        .trim_end_matches('/')
        .to_string()
}

fn called<'a>(line: &'a str, repo: &str, top: &BTreeSet<String>) -> Option<&'a str> {
    let part = |b: u8| b.is_ascii_alphanumeric() || b"_.-".contains(&b);
    let bytes = line.as_bytes();
    for (at, _) in line.match_indices(repo) {
        let from = at + repo.len();
        if bytes.get(from) != Some(&b'/') {
            continue;
        }
        let end = from + 1 + bytes[from + 1..].iter().take_while(|b| part(**b)).count();
        let before = &line[..at];
        let up = before.strip_suffix('/').is_some_and(|b| {
            b.ends_with("..") || b.ends_with('}') || b.rsplit(|c: char| !part(c as u8)).next().is_some_and(is_root)
        });
        let starts = up || !before.ends_with(|c: char| c == '/' || c == '$' || c.is_ascii() && part(c as u8));
        let first = line[from + 1..end].trim_end_matches('.');
        if starts && top.contains(first) && (repo != "tools" || up) {
            return Some(&line[at..from + 1 + first.len()]);
        }
    }
    None
}

fn is_root(name: &str) -> bool {
    [
        "WS",
        "ws",
        "ROOT",
        "root",
        "WORKSHOP",
        "workshop",
        "SILICA_WS",
        "SILICA_ROOT",
    ]
    .contains(&name)
}

fn error(what: String) -> String {
    format!("ERROR: check-deps: {what}")
}

impl Repos<'_> {
    fn unlisted(&self) -> Vec<String> {
        let mut found = entries(&self.workspace.root);
        found.retain(|d| d.join(".git").exists());
        let names = found.iter().map(|d| name(d));
        let strays = names.filter(|n| self.workspace.manifest.repo(n).is_none());
        strays
            .map(|n| error(format!("{n} is a repository workspace.toml does not list")))
            .collect()
    }

    fn of_url(&self, url: &str) -> Option<String> {
        let url = plain_url(url);
        let mut repos = self.workspace.manifest.repos.iter();
        let ours = || {
            let name = url.strip_prefix("github.com/project-silica/")?.split('/').next()?;
            Some(name.to_string())
        };
        repos
            .find(|r| plain_url(&r.url) == url)
            .map(|r| r.name.clone())
            .or_else(ours)
    }

    fn check(&self, repo: &Repo, dir: &Path) -> Vec<String> {
        let mut said = if repo.upstream.is_none() {
            vendored(&repo.name, dir)
        } else {
            Vec::new()
        };
        said.extend(self.calls(repo, dir));
        let root = dir.join("Cargo.toml");
        let mut manifests = match listed(dir, &repo.owned) {
            Ok(files) => files,
            Err(why) => return vec![error(format!("{}: {why}", repo.name))],
        };
        manifests.retain(|f| f.ends_with("Cargo.toml") && !theirs(f));
        let mut manifests: Vec<PathBuf> = manifests.iter().map(|f| dir.join(f)).collect();
        manifests.sort_by_key(|m| *m != root);
        let mut seen = HashSet::new();
        for manifest in manifests {
            if seen.contains(&manifest) {
                continue;
            }
            let Some(packages) = metadata(dir, &manifest) else {
                if manifest == root {
                    said.push(error(format!("{}: cargo metadata failed", repo.name)));
                } else {
                    let (name, file) = (&repo.name, under(&manifest, dir).display());
                    said.push(format!("WARNING: check-deps: {name}: cannot read {file}, skipped"));
                }
                continue;
            };
            for package in packages.list("packages") {
                seen.extend(package.text("manifest_path").map(PathBuf::from));
                let from = package.text("name").unwrap_or("?");
                let judged = package.list("dependencies").iter();
                said.extend(judged.filter_map(|d| self.judge(repo, dir, from, d)).map(error));
            }
        }
        said
    }

    fn calls(&self, repo: &Repo, dir: &Path) -> Vec<String> {
        let below = self.workspace.manifest.below(&repo.name);
        let known = |name: &str| name == repo.name || below.contains(name) || name == "tools" && below.contains("os");
        let mut above: Vec<_> = self.tops.iter().filter(|(name, _)| !known(name)).cloned().collect();
        let own = top(&dir.join("tools"));
        above
            .iter_mut()
            .filter(|(name, _)| name == "tools")
            .for_each(|(_, top)| top.retain(|t| !own.contains(t)));
        let mut said = Vec::new();
        for file in listed(dir, &repo.owned).unwrap_or_default() {
            if theirs(&file) || file.ends_with(".lock") {
                continue;
            }
            let Ok(text) = String::from_utf8(fs::read(dir.join(&file)).unwrap_or_default()) else {
                continue;
            };
            for (number, line) in (1..).zip(text.lines()) {
                let what = above.iter().find_map(|(name, top)| called(line, name, top));
                said.extend(what.map(|what| {
                    let place = format!("{}/{file}:{number}", repo.name);
                    error(format!(
                        "{place} reaches {what}, which {} does not need {LAW}",
                        repo.name
                    ))
                }));
            }
        }
        said
    }

    fn judge(&self, repo: &Repo, dir: &Path, package: &str, dependency: &Json) -> Option<String> {
        let (from, name) = (&repo.name, dependency.text("name").unwrap_or("?"));
        if repo.apart.iter().any(|a| a == name) && dependency.text("path").is_some() {
            return Some(format!(
                "{from}/{package} depends on {name}, which is for programs only {LAW}"
            ));
        }
        let to = if let Some(path) = dependency.text("path") {
            let path = fs::canonicalize(path).unwrap_or_else(|_| PathBuf::from(path));
            if path.starts_with(dir) {
                return None;
            }
            match self.dirs.iter().find(|(_, d)| path.starts_with(d)) {
                Some((to, _)) => to.name.clone(),
                None => {
                    let place = "leaves the repository for a place that is no repository of the workspace";
                    let path = path.display();
                    return Some(format!("{from}/{package}: path dependency {name} {place} ({path})"));
                }
            }
        } else {
            self.of_url(dependency.text("source")?.strip_prefix("git+")?)?
        };
        let offered = self.workspace.manifest.repo(&to);
        if !repo.needs.contains(&to) {
            return Some(format!(
                "{from}/{package} depends on {to}/{name}, and {from} does not need {to} {LAW}"
            ));
        }
        let published = offered.is_some_and(|r| r.publishes.iter().any(|p| p == name));
        (!published).then(|| format!("{from}/{package} depends on {to}/{name}, which {to} keeps private {LAW}"))
    }
}

fn value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    line.strip_prefix(key)?.strip_prefix(" = \"")?.strip_suffix('"')
}

fn vendored(repo: &str, dir: &Path) -> Vec<String> {
    let mut said = Vec::new();
    let mut locks = Vec::new();
    walk(
        dir,
        &|n| ![".git", "target", "vendor", "node_modules"].contains(&n),
        &mut |f| {
            if f.ends_with("Cargo.lock") {
                locks.push(f.to_path_buf());
            }
        },
    );
    if locks.is_empty() {
        return said;
    }
    let mut known = HashSet::new();
    for lock in &locks {
        let text = fs::read_to_string(lock).unwrap_or_default();
        for package in text.split("[[package]]").skip(1) {
            let field = |key| package.lines().find_map(|l| value(l, key));
            match field("checksum") {
                Some(sum) => known.extend([sum.to_string()]),
                None if field("source").is_some_and(|s| s.starts_with("registry")) => {
                    let (lock, name) = (under(lock, dir).display(), field("name").unwrap_or("?"));
                    said.push(error(format!("{repo}: {lock}: \"{name}\" has no checksum")));
                }
                None => {}
            }
        }
    }
    let mut crates = Vec::new();
    walk(dir, &|n| ![".git", "target", "node_modules"].contains(&n), &mut |f| {
        if f.ends_with(".cargo-checksum.json") && f.iter().any(|p| p == "vendor") {
            crates.extend(f.parent().map(Path::to_path_buf));
        }
    });
    for vendored in crates {
        said.extend(
            published(&vendored, &known)
                .into_iter()
                .map(|(file, what)| error(format!("{repo}: {} {what}", under(&file, dir).display()))),
        );
    }
    said
}

fn published(dir: &Path, known: &HashSet<String>) -> Vec<(PathBuf, String)> {
    let mut bad = Vec::new();
    let list = dir.join(".cargo-checksum.json");
    let listed = fs::read_to_string(&list)
        .ok()
        .and_then(|t| Json::parse(&t))
        .unwrap_or(Json::Null);
    let sum = listed.text("package").unwrap_or("-");
    if !known.contains(sum) {
        bad.push((
            dir.to_path_buf(),
            format!("is not a package any Cargo.lock names (checksum: {sum})"),
        ));
    }
    let mut files = BTreeSet::new();
    walk(dir, &|_| true, &mut |f| files.extend([f.to_path_buf()]));
    files.remove(&list);
    let sums: HashMap<PathBuf, &Json> = match listed.get("files") {
        Some(Json::Map(all)) => all.iter().map(|(name, sum)| (dir.join(name), sum)).collect(),
        _ => HashMap::new(),
    };
    if sums.is_empty() {
        for file in files.into_iter().filter(|f| !f.ends_with("Cargo.toml")) {
            let text = String::from_utf8_lossy(&fs::read(&file).unwrap_or_default()).into_owned();
            if text
                .lines()
                .any(|l| !l.split("//").next().unwrap_or("").trim().is_empty())
            {
                bad.push((file, "is code in a crate that lists no files".into()));
            }
        }
        return bad;
    }
    files.extend(sums.keys().cloned());
    for file in files {
        let sum = fs::read(&file).ok().map(|bytes| Json::Text(sha256::hex(&bytes)));
        if sum.is_none() || sum.as_ref() != sums.get(&file).copied() {
            bad.push((file, "is not the published file".into()));
        }
    }
    bad
}

#[cfg(test)]
mod tests {
    use super::called;

    #[test]
    fn a_call_names_another_repository_and_something_in_it() {
        let top = |all: &[&str]| all.iter().map(ToString::to_string).collect();
        let image = top(&["tools", "manifest.toml"]);
        for (line, what) in [
            ("\"$WS/image/tools/build.sh\"", "image/tools"),
            ("run ../image/tools/x", "image/tools"),
            ("${WS}/image/manifest.toml.", "image/manifest.toml"),
            ("join(\"image/tools/lib\")", "image/tools"),
        ] {
            assert_eq!(called(line, "image", &image), Some(what), "{line}");
        }
        for line in [
            "std/image/tools",
            "oldimage/tools",
            "image/other",
            "image tools",
            "src/image/tools",
            "https://x/image/tools",
        ] {
            assert_eq!(called(line, "image", &image), None, "{line}");
        }
        let tools = top(&["make.sh"]);
        assert_eq!(called("../tools/make.sh", "tools", &tools), Some("tools/make.sh"));
        assert_eq!(called("./tools/make.sh", "tools", &tools), None);
    }
}
