use crate::cargo::metadata;
use crate::git::{listed, quiet};
use crate::guests::{Package, declared, unheard_words, unread};
use crate::json::Json;
use crate::rules::theirs;
use crate::workspace::{Repo, Workspace};
use crate::{Done, Stop, check_deps, check_docs, check_protocols, check_target_purity, check_unsafe, rules, stop};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

const USAGE: &str = "usage: dev test [repository] | dev test --guest [NAME...|all] [option...]";
const GUESTS: &str = "guests";
const HANDED: &str = "SILICA_CARGO";

struct Crates {
    name: String,
    dir: PathBuf,
    target: PathBuf,
    linted: &'static [&'static str],
    tested: bool,
    again: Vec<(String, String)>,
    silica: BTreeMap<String, Vec<String>>,
}

pub fn run(args: &[String]) -> Done {
    let workspace = Workspace::find()?;
    if let [first, rest @ ..] = args
        && first == "--guest"
    {
        return guests(&workspace, rest);
    }
    let repo = match args {
        [] => here(&workspace)?,
        [name] => match workspace.manifest.repo(name) {
            Some(repo) => repo,
            None => return stop(format!("{name} is no repository of the workspace ({USAGE})")),
        },
        _ => return stop(USAGE),
    };
    let dir = workspace.dir(repo);
    let target = match env::var_os("CARGO_TARGET_DIR") {
        Some(target) => env::current_dir().map_err(|e| e.to_string())?.join(target),
        None => workspace.cache(&workspace.out()?, &repo.name).join("target"),
    };
    let ours = ours(repo, &dir)?;
    let ours = ours.iter().map(|at| Crates::new(repo, &dir, at, &target));
    let ours = ours.collect::<Result<Vec<Crates>, String>>()?;
    let began = Instant::now();
    let name = std::slice::from_ref(&repo.name);
    let mut good = kept(rules::run(name)) & kept(check_deps::run(name)) & kept(check_docs::run(name));
    good &= kept(check_unsafe::run(name)) & kept(check_target_purity::run(name));
    if published(repo, &dir) {
        good &= kept(check_protocols::run(&[]));
    }
    good &= declarations(&workspace, repo)?;
    let (mut passed, mut bare) = (0, None);
    for crates in &ours {
        match crates.test()? {
            Some(0) if crates.tested || repo.upstream.is_none() => bare = Some(&crates.name),
            Some(tests) => passed += tests,
            None => good = false,
        }
    }
    if !good {
        println!("TEST: FAILED ({})", repo.name);
        return Err(Stop::Failed);
    }
    if let Some(bare) = bare {
        return stop(format!("{bare} has no test"));
    }
    println!(
        "TEST: OK ({}: {passed} tests, {} s)",
        repo.name,
        began.elapsed().as_secs()
    );
    Ok(())
}

fn guests(workspace: &Workspace, args: &[String]) -> Done {
    let runner = workspace.setting(GUESTS);
    if runner.is_empty() {
        return stop(format!(
            "the workspace names no runner of guest tests ({GUESTS} = \"..\")"
        ));
    }
    let runner = workspace.root.join(runner);
    let mut run = Command::new(&runner);
    let why = become_it(run.args(args).env("SILICA_WS", &workspace.root));
    stop(format!(
        "{} does not start: {why} (the repository it is in must be cloned: dev sync)",
        runner.display()
    ))
}

#[cfg(unix)]
fn become_it(run: &mut Command) -> io::Error {
    std::os::unix::process::CommandExt::exec(run)
}

#[cfg(not(unix))]
fn become_it(_: &mut Command) -> io::Error {
    io::ErrorKind::Unsupported.into()
}

fn declarations(workspace: &Workspace, repo: &Repo) -> Result<bool, Stop> {
    let dir = workspace.dir(repo);
    let mut all = Vec::new();
    if repo.upstream.is_none() && dir.join("Cargo.toml").is_file() {
        all = Package::all(&repo.name, &dir)?;
    }
    let mut faults = unread(&repo.name, &dir, &all);
    if all.iter().any(Package::declares) {
        let below = workspace.manifest.below(&repo.name);
        let below = workspace.cloned().filter(|(r, _)| below.contains(r.name.as_str()));
        let ours = below.filter(|(r, dir)| r.upstream.is_none() && dir.join("Cargo.toml").is_file());
        for (repo, dir) in ours {
            all.extend(Package::all(&repo.name, &dir)?);
        }
    }
    match declared(&all) {
        Ok(tests) => faults.extend(unheard_words(&tests, &all)),
        Err(more) => faults.extend(more),
    }
    faults.iter().for_each(|f| println!("ERROR: test: {f}"));
    Ok(faults.is_empty())
}

fn ours(repo: &Repo, dir: &Path) -> Result<Vec<String>, String> {
    if repo.upstream.is_none() {
        return Ok(vec![String::new()]);
    }
    let files = listed(dir, &repo.ours())?.into_iter().filter(|f| !theirs(f));
    let locked = files.filter_map(|f| f.strip_suffix("/Cargo.lock").map(String::from));
    Ok(locked.filter(|d| dir.join(d).join("Cargo.toml").is_file()).collect())
}

fn kept(check: Done) -> bool {
    if let Err(Stop::Because(why)) = &check {
        println!("ERROR: test: {why}");
    }
    check.is_ok()
}

fn published(repo: &Repo, dir: &Path) -> bool {
    let ours = dir.join(check_protocols::PROTOCOLS).is_dir();
    let pinned = ["ls-tree", &repo.commit, "--", check_protocols::PROTOCOLS];
    repo.name == check_protocols::REPO && (ours || quiet(dir, &pinned).is_some_and(|l| !l.is_empty()))
}

fn here(workspace: &Workspace) -> Result<&Repo, Stop> {
    let at = env::current_dir().map_err(|e| format!("the current directory: {e}"))?;
    let inside = |(_, dir): &(&Repo, PathBuf)| fs::canonicalize(dir).is_ok_and(|d| at.starts_with(d));
    let found = workspace.cloned().find(inside);
    found.map_or_else(
        || {
            stop(format!(
                "{} is in no repository of the workspace ({USAGE})",
                at.display()
            ))
        },
        |(repo, _)| Ok(repo),
    )
}

fn word(json: &Json) -> Option<&str> {
    match json {
        Json::Text(text) => Some(text),
        _ => None,
    }
}

fn count(said: &str) -> usize {
    let result = |l: &str| {
        l.strip_prefix("test result: ok. ")?
            .split(' ')
            .next()?
            .parse::<usize>()
            .ok()
    };
    said.lines().filter_map(result).sum()
}

fn has(cpu: &str) -> Result<bool, Stop> {
    if cpu != "x86-64-v3" {
        return stop(format!("no processor is known as {cpu:?}"));
    }
    #[cfg(target_arch = "x86_64")]
    let known = is_x86_feature_detected!("avx2");
    #[cfg(not(target_arch = "x86_64"))]
    let known = false;
    Ok(known)
}

impl Crates {
    fn new(repo: &Repo, root: &Path, at: &str, target: &Path) -> Result<Crates, String> {
        let name = format!("{}/{at}", repo.name).trim_end_matches('/').to_string();
        let dir = root.join(at);
        let manifest = dir.join("Cargo.toml");
        if !manifest.is_file() {
            return Err(format!("{name} has no Cargo.toml in {}", dir.display()));
        }
        let all = metadata(&dir, &manifest).ok_or_else(|| format!("cargo cannot read {}", manifest.display()))?;
        let names = |key: &str| -> Vec<String> {
            let ids = all.list(key).iter();
            ids.filter_map(|i| word(i).map(String::from)).collect()
        };
        let default = Some(names("workspace_default_members")).filter(|d| !d.is_empty());
        let default = default.unwrap_or_else(|| names("workspace_members"));
        let tested = |p: &&Json| p.text("id").is_some_and(|id| default.iter().any(|d| d == id));
        let packages: Vec<&Json> = all.list("packages").iter().filter(tested).collect();
        let targets = || packages.iter().flat_map(|p| p.list("targets"));
        let of = |t: &Json, kinds: &[&str]| t.list("kind").iter().filter_map(word).any(|k| kinds.contains(&k));
        let untested = |t: &&Json| t.get("test") == Some(&Json::Bool(false));
        let elsewhere = |kinds: &[&str]| targets().filter(untested).any(|t| of(t, kinds));
        let linted: &[&str] = if elsewhere(&["lib", "rlib", "staticlib", "cdylib"]) {
            &["--tests", "--examples"]
        } else if elsewhere(&["bin"]) {
            &["--lib", "--tests", "--examples"]
        } else {
            &["--all-targets"]
        };
        let tested = !targets().all(|t| untested(&t));
        let says = packages.iter().filter_map(|p| {
            let silica = p.get("metadata")?.get("silica")?;
            Some((p.text("name")?.to_string(), silica))
        });
        let (mut again, mut silica) = (Vec::new(), BTreeMap::<_, Vec<_>>::new());
        for (name, says) in says {
            for target in says.list("targets").iter().filter_map(word) {
                silica.entry(target.to_string()).or_default().push(name.clone());
            }
            again.extend(says.text("test-also-for").map(|cpu| (name, cpu.to_string())));
        }
        Ok(Crates {
            name,
            dir,
            target: target.into(),
            linted,
            tested,
            again,
            silica,
        })
    }

    fn test(&self) -> Result<Option<usize>, Stop> {
        let formatted = self.cargo("fmt", &["fmt", "--check"], None)?.is_some();
        let passed = if self.tested {
            self.here()?
        } else {
            println!("SKIP: test: nothing of {} is built for this machine", self.name);
            Some(0)
        };
        let built = self.for_silica()?;
        Ok(passed.filter(|_| formatted && built))
    }

    fn for_silica(&self) -> Result<bool, Stop> {
        let mut good = true;
        for (target, packages) in &self.silica {
            let Some(cargo) = env::var_os(HANDED) else {
                let name = &self.name;
                println!("SKIP: test: {name} for {target}: {HANDED} names no cargo that builds for it");
                continue;
            };
            let named: Vec<&str> = packages.iter().flat_map(|p| ["-p", p]).collect();
            let all = [&["--locked", "--release", "--target", target][..], &named].concat();
            let lint = [&["clippy"], &all[..], &["--", "-D", "warnings"]].concat();
            for (step, args) in [("clippy", lint), ("build", [&["build"], &all[..]].concat())] {
                let step = format!("{step} for {target}");
                good &= self.run(Command::new(&cargo), &step, &args)?.is_some();
            }
        }
        Ok(good)
    }

    fn here(&self) -> Result<Option<usize>, Stop> {
        let lint = [&["clippy", "--locked"], self.linted, &["--", "-D", "warnings"]].concat();
        let mut good = self.cargo("clippy", &lint, None)?.is_some();
        let mut passed = 0;
        let mut tests = vec![(vec!["test", "--locked", "--no-fail-fast"], None)];
        for (name, cpu) in &self.again {
            if has(cpu)? {
                tests.push((
                    vec!["test", "--locked", "--no-fail-fast", "-p", name],
                    Some(cpu.as_str()),
                ));
            } else {
                println!("SKIP: test: {name} for {cpu}: this processor is older");
            }
        }
        for (test, cpu) in &tests {
            let said = self.cargo("test", test, *cpu)?;
            good &= said.is_some();
            passed += said.as_deref().map_or(0, count);
        }
        Ok(good.then_some(passed))
    }

    fn cargo(&self, step: &str, args: &[&str], cpu: Option<&str>) -> Result<Option<String>, Stop> {
        let mut cargo = Command::new("cargo");
        let Some(cpu) = cpu else {
            return self.run(cargo, step, args);
        };
        cargo.env("RUSTFLAGS", format!("-Ctarget-cpu={cpu}"));
        self.run(cargo, &format!("{step} for {cpu}"), args)
    }

    fn run(&self, mut cargo: Command, step: &str, args: &[&str]) -> Result<Option<String>, Stop> {
        let began = Instant::now();
        cargo.args(args).current_dir(&self.dir);
        cargo
            .env("CARGO_TARGET_DIR", &self.target)
            .env("CARGO_TERM_COLOR", "never");
        let out = cargo.output().map_err(|e| format!("cannot run cargo: {e}"))?;
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        if out.status.success() {
            println!("test: {step} ok ({} s)", began.elapsed().as_secs());
            return Ok(Some(said));
        }
        let told = String::from_utf8_lossy(&out.stderr).into_owned();
        print!("{}", what_failed(&said, &told));
        println!("ERROR: test: cargo {} failed", args.join(" "));
        Ok(None)
    }
}

fn what_failed(said: &str, told: &str) -> String {
    let noise = |l: &&str| {
        let words = [
            "Compiling",
            "Checking",
            "Finished",
            "Running",
            "Doc-tests",
            "Executable",
        ];
        let word = l.trim_start().split(' ').next().unwrap_or("");
        !(words.contains(&word) && l.starts_with(' ')) && !(l.starts_with("test ") && l.ends_with("... ok"))
    };
    let mut kept = String::new();
    for line in told.lines().chain(said.lines()).filter(noise) {
        kept.push_str(line);
        kept.push('\n');
    }
    kept
}
