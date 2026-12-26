use crate::files::{entries, name};
use crate::git::quiet;
use crate::{Done, Stop, groups, sha256, stop};
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

pub const FILE: &str = "workspace.toml";
pub const GROUPS: [&str; 3] = ["core", "products", "toolchain"];
const HOME: &str = "https://github.com/project-silica";
const NAMED: &str = ":(icase)*silica*";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Repo {
    pub name: String,
    pub path: String,
    pub group: String,
    pub commit: String,
    pub url: String,
    pub needs: Vec<String>,
    pub publishes: Vec<String>,
    pub apart: Vec<String>,
    pub tests_with: Vec<String>,
    pub upstream: Option<String>,
    pub base: Option<String>,
    pub owned: Vec<String>,
    pub taken: Vec<String>,
    pub interpreter: Vec<String>,
    pub modules: Vec<String>,
    pub links: Vec<String>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Manifest {
    pub settings: Vec<(String, String)>,
    pub repos: Vec<Repo>,
}

pub struct Workspace {
    pub root: PathBuf,
    pub manifest: Manifest,
}

pub struct Out {
    pub dir: PathBuf,
    pub scratch: PathBuf,
}

pub fn is_commit(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn heading(line: &str) -> Option<&str> {
    let name = line.strip_prefix("[repos.")?.strip_suffix(']')?;
    Some(name.strip_prefix('"').and_then(|n| n.strip_suffix('"')).unwrap_or(name))
}

fn text(value: &str) -> Option<String> {
    let inner = value.strip_prefix('"')?.strip_suffix('"')?;
    (!inner.contains(['"', '\\'])).then(|| inner.to_string())
}

fn list(value: &str) -> Option<Vec<String>> {
    let inner = value.strip_prefix('[')?.strip_suffix(']')?.trim();
    let inner = inner.strip_suffix(',').unwrap_or(inner);
    if inner.is_empty() {
        return Some(Vec::new());
    }
    inner.split(',').map(|part| text(part.trim())).collect()
}

pub fn plain_name(name: &str) -> bool {
    let letter = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b);
    !name.is_empty() && name != "." && name != ".." && name.bytes().all(letter)
}

fn inner_path(path: &str) -> bool {
    !path.is_empty() && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

impl Repo {
    fn set(&mut self, key: &str, value: &str) -> Option<()> {
        let empty = |held: &[String]| held.is_empty().then_some(());
        match key {
            "group" => self.group = self.group.is_empty().then(|| text(value))??,
            "commit" => self.commit = self.commit.is_empty().then(|| text(value))??,
            "path" => self.path = self.path.is_empty().then(|| text(value))??,
            "url" => self.url = self.url.is_empty().then(|| text(value))??,
            "upstream" => self.upstream = Some(self.upstream.is_none().then(|| text(value))??),
            "base" => self.base = Some(self.base.is_none().then(|| text(value))??),
            _ => {
                let held = match key {
                    "needs" => &mut self.needs,
                    "publishes" => &mut self.publishes,
                    "apart" => &mut self.apart,
                    "tests_with" => &mut self.tests_with,
                    "owned" => &mut self.owned,
                    "taken" => &mut self.taken,
                    "interpreter" => &mut self.interpreter,
                    "modules" => &mut self.modules,
                    "links" => &mut self.links,
                    _ => return None,
                };
                empty(held)?;
                *held = list(value)?;
            }
        }
        Some(())
    }

    pub fn place(&self) -> &str {
        if self.path.is_empty() { &self.name } else { &self.path }
    }

    pub fn ours(&self) -> Vec<String> {
        let named = self.upstream.iter().map(|_| NAMED.to_string());
        named.chain(self.owned.iter().cloned()).collect()
    }

    fn fault(&self) -> Option<String> {
        let name = &self.name;
        if !plain_name(name) {
            return Some(format!("{name:?} is no name of a repository"));
        }
        if !self.path.is_empty() && !plain_name(&self.path) {
            return Some(format!("{name} cannot be cloned at {:?}", self.path));
        }
        if !GROUPS.contains(&self.group.as_str()) {
            return Some(format!("{name} is in no group (one of {})", GROUPS.join(", ")));
        }
        if !is_commit(&self.commit) {
            return Some(format!("{name} needs one whole commit"));
        }
        let fork = [&self.owned, &self.taken].iter().any(|p| !p.is_empty()) || self.base.is_some();
        if self.upstream.is_none() && fork {
            return Some(format!(
                "{name} is no fork: all its files are ours (owned, taken, base)"
            ));
        }
        if self.base.as_ref().is_some_and(|b| !is_commit(b)) {
            return Some(format!("{name} stands on one whole commit of its upstream (base)"));
        }
        let paths = [&self.owned, &self.taken, &self.interpreter, &self.modules, &self.links];
        let mut paths = paths.into_iter().flatten();
        paths
            .find(|p| !inner_path(p))
            .map(|p| format!("{name} names {p:?}, which is no path inside it"))
    }
}

impl Manifest {
    pub fn parse(text_of: &str) -> Result<Manifest, String> {
        let mut manifest = Manifest::default();
        let mut lines = (1..).zip(text_of.lines());
        while let Some((number, line)) = lines.next() {
            let line = line.trim();
            let wrong = |what: &str| format!("{FILE}:{number}: {what}: {line}");
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') {
                let name = heading(line).ok_or_else(|| wrong("no repository's heading"))?;
                if manifest.repos.iter().any(|r| r.name == name) {
                    return Err(wrong("listed twice"));
                }
                manifest.repos.push(Repo {
                    name: name.into(),
                    ..Repo::default()
                });
                continue;
            }
            let (key, value) = line.split_once('=').ok_or_else(|| wrong("no setting"))?;
            let (key, mut value) = (key.trim(), value.trim().to_string());
            while value.starts_with('[') && !value.ends_with(']') {
                let (_, more) = lines.next().ok_or_else(|| wrong("a list without its end"))?;
                value.push_str(more.trim());
            }
            if manifest.repos.is_empty() && manifest.setting(key).is_some() {
                return Err(wrong("set twice"));
            }
            match manifest.repos.last_mut() {
                Some(repo) => repo.set(key, &value).ok_or_else(|| wrong("not understood"))?,
                None => {
                    let value = text(&value).ok_or_else(|| wrong("not understood"))?;
                    manifest.settings.push((key.into(), value));
                }
            }
        }
        manifest.check()?;
        for repo in manifest.repos.iter_mut().filter(|r| r.url.is_empty()) {
            repo.url = format!("{HOME}/{}", repo.name);
        }
        Ok(manifest)
    }

    fn check(&self) -> Result<(), String> {
        if self.repos.is_empty() {
            return Err(format!("{FILE} lists no repository"));
        }
        if let Some(fault) = self.repos.iter().find_map(Repo::fault) {
            return Err(format!("{FILE}: {fault}"));
        }
        for repo in &self.repos {
            let name = &repo.name;
            let taken = |r: &&Repo| r.name != *name && r.place() == repo.place();
            if let Some(other) = self.repos.iter().find(taken) {
                return Err(format!("{FILE}: {name} and {} are cloned at one path", other.name));
            }
            if let Some(other) = repo.needs.iter().find(|n| self.repo(n).is_none()) {
                return Err(format!("{FILE}: {name} needs {other}, which is not listed"));
            }
            if self.below(name).contains(name.as_str()) {
                return Err(format!("{FILE}: {name} needs itself, through what it needs"));
            }
            if let Some(link) = repo.links.iter().find(|l| self.repo(last(l)).is_none()) {
                return Err(format!("{FILE}: {name} links {link}, which is not listed"));
            }
        }
        Ok(())
    }

    pub fn repo(&self, name: &str) -> Option<&Repo> {
        self.repos.iter().find(|r| r.name == name)
    }

    pub fn setting(&self, key: &str) -> Option<&str> {
        self.settings.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    pub fn below(&self, name: &str) -> BTreeSet<&str> {
        let mut found = BTreeSet::new();
        let mut open: Vec<&str> = vec![name];
        while let Some(next) = open.pop() {
            for need in self.repo(next).into_iter().flat_map(|r| &r.needs) {
                if found.insert(need.as_str()) {
                    open.push(need);
                }
            }
        }
        found
    }
}

pub fn last(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub fn with_pins(text: &str, pins: &[(String, String)]) -> String {
    let (mut new, mut repo) = (String::new(), None);
    for line in text.split_inclusive('\n') {
        let bare = line.trim();
        if bare.starts_with('[') && heading(bare).is_some() {
            repo = heading(bare);
        }
        let commit = bare.split_once('=').is_some_and(|(key, _)| key.trim() == "commit");
        let pin = pins.iter().find(|(name, _)| commit && Some(name.as_str()) == repo);
        match pin {
            Some((_, pin)) => new.push_str(&format!("commit = \"{pin}\"\n")),
            None => new.push_str(line),
        }
    }
    new
}

pub fn whole(dir: &Path) -> bool {
    quiet(dir, &["config", "--get", "core.sparseCheckout"]).as_deref() != Some("true")
}

impl Workspace {
    pub fn find() -> Result<Workspace, String> {
        let root = match env::var_os("SILICA_WS").filter(|v| !v.is_empty()) {
            Some(dir) => fs::canonicalize(&dir).map_err(|e| format!("SILICA_WS: {}: {e}", dir.display()))?,
            None => {
                let here = env::current_dir().map_err(|e| format!("the current directory: {e}"))?;
                let above = here.ancestors().find(|d| d.join(FILE).is_file());
                let none = || format!("no {FILE} in {} or above it", here.display());
                above.ok_or_else(none)?.to_path_buf()
            }
        };
        let file = root.join(FILE);
        let text = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let manifest = Manifest::parse(&text)?;
        Ok(Workspace { root, manifest })
    }

    pub fn dir(&self, repo: &Repo) -> PathBuf {
        self.root.join(repo.place())
    }

    pub fn only(&self, args: &[String]) -> Option<&Repo> {
        let [name] = args else { return None };
        self.manifest.repo(name)
    }

    pub fn unlisted(&self) -> Vec<String> {
        let dirs = entries(&self.root).into_iter().filter(|d| d.join(".git").exists());
        let names = dirs.map(|d| name(&d));
        names
            .filter(|n| !self.manifest.repos.iter().any(|r| r.place() == n))
            .collect()
    }

    pub fn cloned(&self) -> impl Iterator<Item = (&Repo, PathBuf)> {
        let all = self.manifest.repos.iter().map(|r| (r, self.dir(r)));
        all.filter(|(_, dir)| dir.join(".git").exists())
    }

    pub fn bare(&self) -> impl Iterator<Item = &str> {
        let repos = self.manifest.repos.iter().map(|r| (r, self.dir(r)));
        let bare = repos.filter(|(_, d)| !d.join(".git").exists() && !entries(d).is_empty());
        bare.map(|(r, _)| r.name.as_str())
    }

    pub fn judged(&self, groups: &[String]) -> Result<Vec<(&Repo, PathBuf)>, String> {
        let wanted: Vec<&str> = self.of(groups).iter().map(|r| r.name.as_str()).collect();
        if let Some(bare) = self.bare().find(|n| wanted.contains(n)) {
            return Err(format!("{bare} is there and is no repository"));
        }
        let found: Vec<_> = self
            .cloned()
            .filter(|(r, _)| wanted.contains(&r.name.as_str()))
            .collect();
        if found.is_empty() {
            return Err("none of the repositories asked for is cloned".into());
        }
        Ok(found)
    }

    pub fn asked(&self, args: &[String], usage: &str) -> Result<Vec<&Repo>, Stop> {
        if let Some(repo) = self.only(args) {
            return Ok(vec![repo]);
        }
        let groups = groups(args, &[], usage)?.1;
        let wanted = |(r, dir): &(&Repo, PathBuf)| (groups.is_empty() || groups.contains(&r.group)) && whole(dir);
        Ok(self.cloned().filter(wanted).map(|(r, _)| r).collect())
    }

    pub fn of(&self, groups: &[String]) -> Vec<&Repo> {
        let wanted = |r: &&Repo| groups.contains(&r.group) || groups.is_empty() && r.group == GROUPS[0];
        self.manifest.repos.iter().filter(wanted).collect()
    }

    pub fn setting(&self, key: &str) -> &str {
        self.manifest.setting(key).unwrap_or_default()
    }

    pub fn out(&self) -> Result<Out, String> {
        let mut dir = self.root.join("target");
        if !writable(&dir) {
            let base = env::var_os("TMPDIR")
                .or_else(|| env::var_os("XDG_CACHE_HOME"))
                .map(PathBuf::from);
            let base = base.or_else(|| env::var_os("HOME").map(|h| Path::new(&h).join(".cache")));
            dir = base.ok_or("no directory to build in: set TMPDIR")?.join("silica");
        }
        for part in ["logs", "runs", "cache"] {
            let part = dir.join(part);
            fs::create_dir_all(&part).map_err(|e| format!("cannot create {}: {e}", part.display()))?;
        }
        let scratch = env::var_os("TMPDIR").map_or_else(|| dir.join("tmp"), PathBuf::from);
        fs::create_dir_all(&scratch).map_err(|e| format!("cannot create {}: {e}", scratch.display()))?;
        Ok(Out { dir, scratch })
    }

    pub fn cache(&self, out: &Out, repo: &str) -> PathBuf {
        let sum = sha256::hex(self.root.join(repo).as_os_str().as_encoded_bytes());
        out.dir.join("cache").join(format!("{repo}-{}", &sum[..16]))
    }
}

fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".writable-{}", std::process::id()));
    fs::create_dir_all(dir).is_ok() && fs::write(&probe, b"").is_ok() && fs::remove_file(&probe).is_ok()
}

pub fn get(args: &[String]) -> Done {
    let [what] = args else {
        return stop("usage: dev get root|repos|<setting>|<repository>");
    };
    let workspace = Workspace::find()?;
    match what.as_str() {
        "root" => println!("{}", workspace.root.display()),
        "repos" => workspace.manifest.repos.iter().for_each(|r| println!("{}", r.name)),
        _ => {
            let commit = workspace.manifest.repo(what).map(|r| r.commit.as_str());
            match commit.or(workspace.manifest.setting(what)) {
                Some(value) => println!("{value}"),
                None => return stop(format!("the workspace has no {what}")),
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Manifest, NAMED, with_pins};

    const PIN: &str = "0123456789abcdef0123456789abcdef01234567";

    fn listed(rest: &str) -> String {
        format!("[repos.a]\ngroup = \"core\"\ncommit = \"{PIN}\"\n{rest}")
    }

    fn refused(text: &str, says: &str) {
        let error = Manifest::parse(text).unwrap_err();
        assert!(error.contains(says), "{says:?} in {error}");
    }

    #[test]
    fn a_manifest_is_read_whole() {
        let more = "needs = [\n  \"a\",\n]\nupstream = \"https://x.invalid\"\nowned = [\"src/b\", \"c\"]\n";
        let text = format!(
            "nightly = \"n\"\n\n{}\n[repos.\".b\"]\ngroup = \"products\"\ncommit = \"{PIN}\"\n{more}",
            listed("publishes = [\"x\"]\n")
        );
        let read = Manifest::parse(&text).unwrap();
        assert_eq!((read.setting("nightly"), read.setting("no")), (Some("n"), None));
        let (a, b) = (read.repo("a").unwrap(), read.repo(".b").unwrap());
        assert_eq!(
            (a.url.as_str(), &a.publishes[..]),
            (
                concat!("https://github.com/project-", "silica/a"),
                &["x".to_string()][..]
            )
        );
        assert_eq!((b.needs.len(), b.owned.len()), (1, 2));
        assert_eq!(read.below(".b").into_iter().collect::<Vec<_>>(), ["a"]);
    }

    #[test]
    fn what_a_manifest_may_not_say_is_refused_by_name() {
        refused("", "lists no repository");
        refused("[package]\n", "no repository's heading");
        refused(&listed("color = \"red\"\n"), "not understood");
        refused(&listed("group = \"core\"\n"), "not understood");
        refused(&listed("needs = [\"b\"]\n"), "needs b, which is not listed");
        refused(&listed("needs = [\"a\"]\n"), "needs itself");
        for path in ["..", "x/y", "/x", "X"] {
            refused(&listed(&format!("path = \"{path}\"\n")), "cannot be cloned at");
        }
        let other = listed("path = \"a\"\n").replace("repos.a", "repos.b");
        refused(&format!("{}{other}", listed("")), "are cloned at one path");
        refused(&listed("needs = [\"a\"\n"), "a list without its end");
        refused(&listed("# why\n"), "no setting");
        refused(&listed("owned = [\"x\"]\n"), "is no fork");
        refused(&listed("taken = [\"x\"]\n"), "is no fork");
        refused(&listed(&format!("base = \"{PIN}\"\n")), "is no fork");
        refused(
            &listed("upstream = \"u\"\nbase = \"main\"\n"),
            "one whole commit of its upstream",
        );
        refused(&listed("interpreter = [\"../x\"]\n"), "no path inside it");
        refused(&listed("links = [\"src/b\"]\n"), "links src/b");
        refused(&format!("{0}{0}", listed("")), "listed twice");
        refused(&listed("").replace(PIN, "main"), "one whole commit");
        refused(&listed("").replace("core", "mine"), "in no group");
        refused(&listed("").replace("repos.a", "repos.../a"), "no name of a repository");
        refused(&format!("n = \"a\"\nn = \"b\"\n{}", listed("")), "set twice");
    }

    #[test]
    fn a_fork_is_ours_where_it_says_so_and_never_whole() {
        let ours = |rest: &str| Manifest::parse(&listed(rest)).unwrap().repos[0].ours();
        let fork = "upstream = \"u\"\n";
        assert_eq!(ours(fork), [NAMED]);
        assert_eq!(ours(&format!("{fork}owned = [\"x\"]\n")), [NAMED, "x"]);
        assert!(ours("").is_empty(), "of a repository of ours every file is");
    }

    #[test]
    fn only_the_named_pins_change() {
        let two = format!(
            "{}\n{}",
            listed("needs = []\n"),
            listed("").replace("repos.a", "repos.\".b\"")
        );
        let new = "f".repeat(40);
        let after = with_pins(&two, &[(".b".into(), new.clone())]);
        let (first, second) = after.split_once("\n\n").unwrap();
        assert!(
            first.contains(PIN) && second.contains(&new) && !second.contains(PIN),
            "{after}"
        );
        assert_eq!(after.replace(&new, PIN), two);
    }
}
