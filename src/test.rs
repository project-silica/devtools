use crate::cargo::metadata;
use crate::git::quiet;
use crate::guests::{Package, declared};
use crate::json::Json;
use crate::workspace::{Repo, Workspace};
use crate::{Done, Stop, check_deps, check_docs, check_protocols, check_unsafe, rules, stop};
use std::env;
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

const USAGE: &str = "usage: dev test [repository] | dev test --guest [NAME...|all] [option...]";
const GUESTS: &str = "guests";

struct Crates {
    dir: PathBuf,
    target: PathBuf,
    hosted: bool,
    again: Vec<(String, String)>,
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
    let manifest = dir.join("Cargo.toml");
    if !manifest.is_file() {
        return stop(format!("{} has no Cargo.toml in {}", repo.name, dir.display()));
    }
    let all = metadata(&dir, &manifest).ok_or_else(|| format!("cargo cannot read {}", manifest.display()))?;
    let target = match env::var_os("CARGO_TARGET_DIR") {
        Some(target) => env::current_dir().map_err(|e| e.to_string())?.join(target),
        None => workspace.cache(&workspace.out()?, &repo.name).join("target"),
    };
    let crates = Crates::new(dir, target, &all);
    let began = Instant::now();
    let name = std::slice::from_ref(&repo.name);
    let mut good = kept(rules::run(name)) & kept(check_deps::run(name));
    if repo.upstream.is_none() {
        good &= kept(check_docs::run(name));
        let bad = check_unsafe::unlisted(&workspace, repo)?;
        bad.iter().for_each(|b| println!("ERROR: test: {b}"));
        good &= bad.is_empty();
    }
    if published(repo, &crates.dir) {
        good &= kept(check_protocols::run(&[]));
    }
    good &= declarations(&workspace, repo)?;
    good &= crates.cargo("fmt", &["fmt", "--check"], None)?.is_some();
    let targets: &[&str] = if crates.hosted {
        &["--all-targets"]
    } else {
        &["--lib", "--tests", "--examples"]
    };
    let lint = [&["clippy", "--locked"], targets, &["--", "-D", "warnings"]].concat();
    good &= crates.cargo("clippy", &lint, None)?.is_some();
    let mut passed = 0;
    let mut tests = vec![(vec!["test", "--locked", "--no-fail-fast"], None)];
    for (name, cpu) in &crates.again {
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
        let said = crates.cargo("test", test, *cpu)?;
        good &= said.is_some();
        passed += said.as_deref().map_or(0, count);
    }
    if !good {
        println!("TEST: FAILED ({})", repo.name);
        return Err(Stop::Failed);
    }
    if passed == 0 {
        return stop(format!("{} has no test", repo.name));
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
    run.arg(GUESTS).args(args).env("SILICA_WS", &workspace.root);
    let why = run.exec();
    stop(format!(
        "{} does not start: {why} (the repository it is in must be cloned: dev sync)",
        runner.display()
    ))
}

fn declarations(workspace: &Workspace, repo: &Repo) -> Result<bool, Stop> {
    let mut all = Package::all(&repo.name, &workspace.dir(repo))?;
    if !all.iter().any(Package::declares) {
        return Ok(true);
    }
    let below = workspace.manifest.below(&repo.name);
    let below = workspace.cloned().filter(|(r, _)| below.contains(r.name.as_str()));
    for (repo, dir) in below.filter(|(_, dir)| dir.join("Cargo.toml").is_file()) {
        all.extend(Package::all(&repo.name, &dir)?);
    }
    let faults = declared(&all).err().unwrap_or_default();
    faults.iter().for_each(|f| println!("ERROR: test: {f}"));
    Ok(faults.is_empty())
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
    fn new(dir: PathBuf, target: PathBuf, all: &Json) -> Crates {
        let names = |key: &str| -> Vec<String> {
            let ids = all.list(key).iter();
            ids.filter_map(|i| word(i).map(String::from)).collect()
        };
        let default = Some(names("workspace_default_members")).filter(|d| !d.is_empty());
        let default = default.unwrap_or_else(|| names("workspace_members"));
        let tested = |p: &&Json| p.text("id").is_some_and(|id| default.iter().any(|d| d == id));
        let packages: Vec<&Json> = all.list("packages").iter().filter(tested).collect();
        let elsewhere = |t: &Json| {
            let program = t.list("kind").iter().any(|k| word(k) == Some("bin"));
            program && t.get("test") == Some(&Json::Bool(false))
        };
        let hosted = !packages.iter().any(|p| p.list("targets").iter().any(elsewhere));
        let again = |p: &&Json| {
            let cpu = p.get("metadata")?.get("silica")?.text("test-also-for")?;
            Some((p.text("name")?.to_string(), cpu.to_string()))
        };
        let again = packages.iter().filter_map(again).collect();
        Crates {
            dir,
            target,
            hosted,
            again,
        }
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
