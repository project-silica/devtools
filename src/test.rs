use crate::cargo::metadata;
use crate::git::{listed, quiet};
use crate::json::Json;
use crate::rules::theirs;
use crate::workspace::{Repo, Workspace};
use crate::{Done, Stop, check_deps, check_docs, check_protocols, check_target_purity, check_unsafe, rules, stop};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

const USAGE: &str = "usage: dev test [repository]";

struct Crates {
    name: String,
    dir: PathBuf,
    target: PathBuf,
    linted: &'static [&'static str],
    tested: bool,
    again: Vec<(String, String)>,
}

pub fn run(args: &[String]) -> Done {
    let workspace = Workspace::find()?;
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

fn ours(repo: &Repo, dir: &Path) -> Result<Vec<String>, String> {
    if repo.upstream.is_none() {
        return Ok(vec![String::new()]);
    }
    let files = listed(dir, &repo.ours())?.into_iter().filter(|f| !theirs(f));
    Ok(files
        .filter_map(|f| f.strip_suffix("/Cargo.lock").map(String::from))
        .collect())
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
            &["--tests"]
        } else if elsewhere(&["bin"]) {
            &["--lib", "--tests"]
        } else {
            &["--all-targets"]
        };
        let tested = !targets().all(|t| untested(&t));
        let again = |p: &&Json| {
            let cpu = p.get("metadata")?.get("silica")?.text("test-also-for")?;
            Some((p.text("name")?.to_string(), cpu.to_string()))
        };
        let again = packages.iter().filter_map(again).collect();
        Ok(Crates {
            name,
            dir,
            target: target.into(),
            linted,
            tested,
            again,
        })
    }

    fn test(&self) -> Result<Option<usize>, Stop> {
        let mut good = self.cargo("fmt", &["fmt", "--check"], None)?.is_some();
        if !self.tested {
            println!("SKIP: test: nothing of {} is built for this machine", self.name);
            return Ok(good.then_some(0));
        }
        let lint = [&["clippy", "--locked"], self.linted, &["--", "-D", "warnings"]].concat();
        good &= self.cargo("clippy", &lint, None)?.is_some();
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
        let began = Instant::now();
        let mut cargo = Command::new("cargo");
        cargo.args(args).current_dir(&self.dir);
        cargo
            .env("CARGO_TARGET_DIR", &self.target)
            .env("CARGO_TERM_COLOR", "never");
        if let Some(cpu) = cpu {
            cargo.env("RUSTFLAGS", format!("-Ctarget-cpu={cpu}"));
        }
        let out = cargo.output().map_err(|e| format!("cannot run cargo: {e}"))?;
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        let step = cpu.map_or(step.to_string(), |c| format!("{step} for {c}"));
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
