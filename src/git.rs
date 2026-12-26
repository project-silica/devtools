use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn answer(out: std::io::Result<Output>) -> Option<String> {
    let out = out.ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim_end_matches('\n').to_string())
}

pub fn ask(dir: &Path, program: &str, args: &[&str]) -> Option<String> {
    answer(Command::new(program).args(args).current_dir(dir).output())
}

pub fn quiet(dir: &Path, args: &[&str]) -> Option<String> {
    ask(dir, "git", args)
}

pub fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let mut git = Command::new("git");
    git.args(args).current_dir(dir).stderr(Stdio::inherit());
    answer(git.output())
}

pub fn own(dir: &Path) -> bool {
    dir.join(".git").exists() && git(dir, &["rev-parse", "--show-toplevel"]).is_some_and(|top| Path::new(&top) == dir)
}

pub fn names(dir: &Path, only: &[String]) -> Result<Vec<String>, String> {
    let list = ["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--"];
    let out = Command::new("git").args(list).args(only).current_dir(dir).output();
    let out = out.map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{}: {}", dir.display(), why.trim()));
    }
    let names = String::from_utf8(out.stdout).map_err(|e| format!("a file's name: {e}"))?;
    let mut names: Vec<String> = names.split_terminator('\0').map(String::from).collect();
    names.sort();
    names.dedup();
    Ok(names)
}

pub fn listed(dir: &Path, only: &[String]) -> Result<Vec<String>, String> {
    let mut names = names(dir, only)?;
    names.retain(|name| fs::symlink_metadata(dir.join(name)).is_ok_and(|m| m.is_file()));
    Ok(names)
}
