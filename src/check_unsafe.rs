use crate::git::listed;
use crate::rules::theirs;
use crate::workspace::Workspace;
use crate::{Done, Stop, stop};
use std::fs;

const TABLE: &str = "spec/UNSAFE_MODULES.md";

pub fn run(args: &[String]) -> Done {
    if let Some(arg) = args.first() {
        return stop(format!("unknown argument: {arg} (usage: dev check-unsafe)"));
    }
    let workspace = Workspace::find()?;
    let table = fs::read_to_string(workspace.root.join(TABLE)).map_err(|e| format!("{TABLE}: {e}"))?;
    let mut bad = Vec::new();
    for (repo, dir) in workspace.cloned().filter(|(r, _)| r.upstream.is_none()) {
        let allowed = allowed(&table, &repo.name);
        for file in listed(&dir, &[])?.iter().filter(|f| f.ends_with(".rs") && !theirs(f)) {
            let text = fs::read(dir.join(file)).map_err(|e| format!("{file}: {e}"))?;
            let used = String::from_utf8_lossy(&text).lines().any(is_unsafe);
            if used && !allowed.iter().any(|a| file.starts_with(a)) {
                bad.push(format!("{}/{file}", repo.name));
            }
        }
    }
    if bad.is_empty() {
        println!("CHECK-UNSAFE: OK");
        return Ok(());
    }
    bad.iter()
        .for_each(|b| println!("ERROR: check-unsafe: {b} has unsafe code and is not in {TABLE}"));
    Err(Stop::Failed)
}

fn allowed<'a>(table: &'a str, repo: &str) -> Vec<&'a str> {
    let rows = table.lines().filter_map(|l| {
        let mut cells = l.split('|').skip(1).map(str::trim);
        (cells.next() == Some(repo)).then(|| cells.next().unwrap_or(""))
    });
    rows.flat_map(|paths| paths.split('`').skip(1).step_by(2)).collect()
}

fn is_unsafe(line: &str) -> bool {
    let code = line.split('/').next().unwrap_or("");
    code.match_indices("unsafe").any(|(at, word)| {
        let rest = &code[at + word.len()..];
        rest.trim_start_matches(' ').starts_with('{') || rest.starts_with(" impl")
    })
}

#[cfg(test)]
mod tests {
    use super::{allowed, is_unsafe};

    #[test]
    fn a_block_or_an_impl_is_unsafe_and_a_signature_is_not() {
        for line in ["@ { a() }", "let b = @{c};", "@ impl Send for D {}"] {
            assert!(is_unsafe(&line.replace('@', "unsafe")), "{line}");
        }
        for line in ["unsafe fn a() {}", "a / unsafe { b }", "forbid(unsafe_code)"] {
            assert!(!is_unsafe(line), "{line}");
        }
    }

    #[test]
    fn a_repository_has_the_paths_of_its_own_rows() {
        let table = "| Repo | Path | Why |\n| --- | --- | --- |\n| a | `x/`, `y.rs` | z `no` |\n| b | `w` | v |\n";
        assert_eq!((allowed(table, "a"), allowed(table, "c")), (vec!["x/", "y.rs"], vec![]));
    }
}
