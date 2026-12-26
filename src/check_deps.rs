use crate::cargo::metadata;
use crate::files::{under, walk};
use crate::git::{listed, quiet};
use crate::json::Json;
use crate::rules::theirs;
use crate::sha256;
use crate::workspace::{Repo, Workspace};
use crate::{Done, Stop, stop};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::thread;

const LAW: &str = "(not allowed: spec/SPEC.md section 4, Dependencies)";
const OPEN: &str = "spec/OPEN_WORK.toml";
const USAGE: &str = "usage: dev check-deps [--group core|products|toolchain]... | [repository]";

struct Repos<'a> {
    crates: Vec<String>,
    open: Vec<Open>,
    workspace: &'a Workspace,
    dirs: Vec<(&'a Repo, PathBuf)>,
    tops: Vec<Place>,
}

#[derive(Clone)]
struct Place {
    name: String,
    at: String,
    top: Option<BTreeSet<String>>,
}

struct Open {
    repo: String,
    name: String,
    item: String,
}

pub fn run(args: &[String]) -> Done {
    let workspace = Workspace::find()?;
    let one = workspace.only(args);
    let wanted = workspace.asked(args, USAGE)?;
    let real = |(r, d): (_, PathBuf)| Some((r, fs::canonicalize(d).ok()?));
    let dirs: Vec<(&Repo, PathBuf)> = workspace.cloned().filter_map(real).collect();
    let place = |r: &Repo| Place {
        name: r.name.clone(),
        at: r.place().into(),
        top: dirs.iter().find(|(d, _)| d.name == r.name).map(|(_, dir)| top(dir)),
    };
    let mut tops: Vec<Place> = workspace.manifest.repos.iter().map(place).collect();
    tops.push(Place {
        name: "tools".into(),
        at: "tools".into(),
        top: Some(top(&workspace.root.join("tools"))),
    });
    let repos = Repos {
        crates: allowed_crates(&workspace.root),
        open: open_crates(&workspace.root),
        workspace: &workspace,
        dirs,
        tops,
    };
    let mut lines = if one.is_some() { Vec::new() } else { repos.unlisted() };
    let looked: Vec<Vec<String>> = thread::scope(|s| {
        let repos = &repos;
        let looks: Vec<_> = repos
            .dirs
            .iter()
            .filter(|(repo, _)| wanted.iter().any(|w| w.name == repo.name))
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
    let judged: Vec<&str> = wanted
        .iter()
        .map(|r| r.name.as_str())
        .filter(|n| repos.dirs.iter().any(|(r, _)| r.name == *n))
        .collect();
    if judged.is_empty() {
        return stop("none of the repositories asked for is cloned");
    }
    println!("CHECK-DEPS: OK ({})", judged.join(" "));
    Ok(())
}

fn top(dir: &Path) -> BTreeSet<String> {
    match quiet(dir, &["ls-files", "--cached", "--others", "--exclude-standard"]) {
        Some(files) => files
            .lines()
            .filter_map(|f| f.split('/').next())
            .map(String::from)
            .collect(),
        None => BTreeSet::new(),
    }
}

pub fn plain_url(url: &str) -> String {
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

fn allowed_crates(root: &Path) -> Vec<String> {
    let text = fs::read_to_string(root.join("spec/SPEC.md")).unwrap_or_default();
    let mut lines = text.lines().skip_while(|l| !l.contains("external crate allowlist"));
    lines.next();
    let rows = lines.take_while(|l| l.starts_with("  - "));
    rows.flat_map(|l| l.split('`').skip(1).step_by(2))
        .map(String::from)
        .collect()
}

fn open_crates(root: &Path) -> Vec<Open> {
    let text = fs::read_to_string(root.join(OPEN)).unwrap_or_default();
    let items = text.split("[[item]]\n").skip(1);
    let asked = items.filter(|i| i.lines().any(|l| l == "owner_decision_needed = true"));
    let crates = |item: &str| {
        let field = |key| item.lines().find_map(|l| value(l, key)).unwrap_or("?").to_string();
        let names = item.lines().find_map(|l| l.strip_prefix("crates = [")).unwrap_or("");
        let open = |name: &str| Open {
            repo: field("repo"),
            name: name.into(),
            item: field("id"),
        };
        names.split('"').skip(1).step_by(2).map(open).collect::<Vec<_>>()
    };
    asked.flat_map(crates).collect()
}

fn called<'a>(line: &'a str, repo: &str, top: Option<&BTreeSet<String>>) -> Option<&'a str> {
    let part = |b: u8| b.is_ascii_alphanumeric() || b"_.-".contains(&b);
    let named = |text: &str| text.ends_with(|c: char| c == '/' || c == '$' || c.is_ascii() && part(c as u8));
    let bytes = line.as_bytes();
    let mut whole = None;
    for (at, _) in line.match_indices(repo) {
        let (before, from) = (&line[..at], at + repo.len());
        let above = before
            .strip_suffix('/')
            .map(|b| b.strip_suffix('"').unwrap_or(b))
            .unwrap_or("");
        let (held, word) = above
            .strip_suffix('}')
            .unwrap_or(above)
            .rsplit_once(|c: char| !part(c as u8))
            .unwrap_or(("", above));
        let climbs =
            above.ends_with("..") || is_root(word) && (above.ends_with('}') || line[held.len()..].starts_with('$'));
        let slash = bytes.get(from) == Some(&b'/');
        let next = from + usize::from(slash);
        let end = next + bytes[next..].iter().take_while(|b| part(**b)).count();
        if end == next && climbs && repo != "tools" {
            whole = Some(&line[at..from]);
        }
        if end == next || !slash {
            continue;
        }
        let up = climbs || is_root(word) || above.ends_with('}');
        let starts = up || !named(before.strip_suffix("./").unwrap_or(before));
        let first = line[from + 1..end].trim_end_matches('.');
        let there = top.map_or(up && !first.is_empty(), |t| t.contains(first));
        if starts && there && (repo != "tools" || up) {
            return Some(&line[at..from + 1 + first.len()]);
        }
    }
    whole
}

fn linked<'a>(line: &'a str, file: &str, known: &dyn Fn(&str) -> bool) -> Option<&'a str> {
    const OURS: &str = "project-silica/";
    if file.ends_with(".md") || file.ends_with("Cargo.toml") {
        return None;
    }
    line.match_indices(OURS).find_map(|(at, _)| {
        let name = &line[at + OURS.len()..];
        let end = name.find(|c: char| !(c.is_ascii_alphanumeric() || "_.-".contains(c)));
        let name = name[..end.unwrap_or(name.len())]
            .trim_end_matches(".git")
            .trim_end_matches('.');
        let before = line[..at].trim_end_matches(['"', '\'', ' ']);
        let step = |key| file.starts_with(".github/") && before.ends_with(key);
        let taken = before.ends_with("github.com/") || step("repository:") || step("uses:") && name != ".github";
        (taken && !name.is_empty() && !known(name)).then(|| &line[at..at + OURS.len() + name.len()])
    })
}

pub fn plain(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            part => out.push(part),
        }
    }
    out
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
        let strays = self.workspace.unlisted().into_iter();
        let strays = strays.map(|n| error(format!("{n} is a repository workspace.toml does not list")));
        strays
            .chain(
                self.workspace
                    .bare()
                    .map(|n| error(format!("{n} is there and is no repository"))),
            )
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
        let mut manifests = match listed(dir, &repo.ours()) {
            Ok(files) => files,
            Err(why) => return vec![error(format!("{}: {why}", repo.name))],
        };
        manifests.retain(|f| f.ends_with("Cargo.toml") && !theirs(f));
        let mut manifests: Vec<PathBuf> = manifests.iter().map(|f| dir.join(f)).collect();
        manifests.sort_by_key(|m| *m != root);
        let (mut seen, mut used) = (HashSet::new(), HashSet::new());
        for manifest in manifests {
            if seen.contains(&manifest) {
                continue;
            }
            let Some(packages) = metadata(dir, &manifest) else {
                if manifest == root {
                    said.push(error(format!("{}: cargo metadata failed", repo.name)));
                } else {
                    let (name, file) = (&repo.name, under(&manifest, dir).display());
                    said.push(error(format!("{name}: cargo cannot read {file}")));
                }
                continue;
            };
            for package in packages.list("packages") {
                seen.extend(package.text("manifest_path").map(PathBuf::from));
                let from = package.text("name").unwrap_or("?");
                for dependency in package.list("dependencies") {
                    said.extend(self.judge(repo, dir, from, dependency).map(error));
                    said.extend(self.external(repo, from, dependency));
                    used.extend(dependency.text("name").map(String::from));
                }
            }
        }
        let waits = self
            .open
            .iter()
            .filter(|o| o.repo == repo.name && !used.contains(&o.name));
        let gone = |o: &Open| {
            format!(
                "{} does not use {}, which {OPEN} ({}) says it does",
                o.repo, o.name, o.item
            )
        };
        said.extend(waits.map(gone).map(error));
        said
    }

    fn calls(&self, repo: &Repo, dir: &Path) -> Vec<String> {
        let below = self.workspace.manifest.below(&repo.name);
        let known = |name: &str| name == repo.name || below.contains(name) || name == "tools" && below.contains("os");
        let mut above: Vec<Place> = self.tops.iter().filter(|p| !known(&p.name)).cloned().collect();
        let own = top(&dir.join("tools"));
        let tools = above.iter_mut().filter(|p| p.name == "tools");
        tools.for_each(|p| p.top.iter_mut().for_each(|t| t.retain(|t| !own.contains(t))));
        let mut said = Vec::new();
        for file in listed(dir, &repo.ours()).unwrap_or_default() {
            if theirs(&file) || file.ends_with(".lock") {
                continue;
            }
            let Ok(bytes) = fs::read(dir.join(&file)) else {
                said.push(error(format!("cannot read {}/{file}", repo.name)));
                continue;
            };
            if bytes.iter().take(8000).any(|b| *b == 0) {
                continue;
            }
            let text = String::from_utf8_lossy(&bytes);
            let place = format!("{}/{file}", repo.name);
            if file.ends_with(".rs") || file.ends_with("Cargo.toml") {
                said.extend(self.reaches(repo, dir, &file, &text));
            }
            let mut dependencies = false;
            for (number, line) in (1..).zip(text.lines()) {
                if file.ends_with("Cargo.toml") && line.starts_with('[') {
                    dependencies = line.contains("dependencies");
                }
                let line = if dependencies { judged(line) } else { line.into() };
                let what = above.iter().find_map(|p| called(&line, &p.at, p.top.as_ref()));
                let what = what.or_else(|| linked(&line, &file, &known));
                said.extend(what.map(|what| {
                    error(format!(
                        "{place}:{number} reaches {what}, which {} does not need {LAW}",
                        repo.name
                    ))
                }));
            }
        }
        said
    }

    fn reaches(&self, repo: &Repo, dir: &Path, file: &str, text: &str) -> Vec<String> {
        let toml = file.ends_with(".toml");
        let mut said = Vec::new();
        let mut table = "";
        for (number, line) in (1..).zip(text.lines()) {
            if line.starts_with('[') {
                table = line;
            }
            let starts: &[&str] = if toml {
                let patches = table.starts_with("[patch") || table.starts_with("[replace");
                if patches { &["path = \""] } else { &[] }
            } else {
                &["#[path = \"", "include!(\"", "include_str!(\"", "include_bytes!(\""]
            };
            for start in starts {
                for (_, rest) in line.match_indices(start).map(|(at, s)| line.split_at(at + s.len())) {
                    let path = rest.split('"').next().unwrap_or("");
                    let to = plain(&dir.join(file).with_file_name("").join(path));
                    if to.starts_with(dir) || !path.starts_with("..") {
                        continue;
                    }
                    if toml && self.offers(repo, &to) {
                        continue;
                    }
                    let place = format!("{}/{file}:{number}", repo.name);
                    said.push(error(format!(
                        "{place} takes {path}, which no repository it needs publishes {LAW}"
                    )));
                }
            }
        }
        said
    }

    fn offers(&self, repo: &Repo, to: &Path) -> bool {
        let Some((from, _)) = self.dirs.iter().find(|(_, d)| to.starts_with(d)) else {
            let root = fs::canonicalize(&self.workspace.root).unwrap_or_default();
            let name = under(to, &root).iter().next().unwrap_or_default().to_string_lossy();
            return repo.needs.iter().any(|n| *n == name);
        };
        let text = fs::read_to_string(to.join("Cargo.toml")).unwrap_or_default();
        let package = text.split("[package]").nth(1).unwrap_or("");
        let name = package.lines().find_map(|l| value(l, "name")).unwrap_or("");
        repo.needs.contains(&from.name) && from.publishes.iter().any(|p| p == name)
    }

    fn external(&self, repo: &Repo, package: &str, dependency: &Json) -> Option<String> {
        let (from, name) = (&repo.name, dependency.text("name").unwrap_or("?"));
        let source = dependency
            .text("source")
            .filter(|_| dependency.text("path").is_none())?;
        if source.starts_with("git+") || repo.upstream.is_some() || self.crates.iter().any(|c| c == name) {
            return None;
        }
        let what = format!("{from}/{package} depends on the external crate {name}, which");
        let waits = self.open.iter().find(|o| o.repo == *from && o.name == name);
        Some(match waits {
            Some(open) => format!("OPEN: check-deps: {what} waits for the owner ({OPEN}: {})", open.item),
            None => error(format!("{what} spec/SPEC.md section 4 does not allow")),
        })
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
            let url = dependency.text("source")?.strip_prefix("git+")?;
            match self.of_url(url) {
                Some(to) => to,
                None if repo.upstream.is_some() => return None,
                None => {
                    return Some(format!(
                        "{from}/{package} depends on {name} from {url}, which is no repository of the workspace {LAW}"
                    ));
                }
            }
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

fn judged(line: &str) -> String {
    let mut parts = line.split("path = \"");
    let mut rest = parts.next().unwrap_or("").to_string();
    parts.for_each(|p| rest.push_str(p.split_once('"').map_or("", |(_, after)| after)));
    rest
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
    let mut known = HashSet::new();
    for lock in &locks {
        let Ok(text) = fs::read_to_string(lock) else {
            said.push(error(format!("{repo}: cannot read {}", under(lock, dir).display())));
            continue;
        };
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
            let Ok(bytes) = fs::read(&file) else {
                bad.push((file, "cannot be read".into()));
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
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
            assert_eq!(called(line, "image", Some(&image)), Some(what), "{line}");
        }
        for line in [
            "std/image/tools",
            "oldimage/tools",
            "image/other",
            "image tools",
            "src/image/tools",
            "https://x/image/tools",
        ] {
            assert_eq!(called(line, "image", Some(&image)), None, "{line}");
        }
        let tools = top(&["make.sh"]);
        assert_eq!(called("../tools/make.sh", "tools", Some(&tools)), Some("tools/make.sh"));
        assert_eq!(called("./tools/make.sh", "tools", Some(&tools)), None);
    }
}
