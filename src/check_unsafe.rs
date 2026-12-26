use crate::git::listed;
use crate::rules::{theirs, without_strings};
use crate::workspace::Workspace;
use crate::{Done, Stop, groups};
use std::fs;

const TABLE: &str = "spec/UNSAFE_MODULES.md";
const USAGE: &str = "usage: dev check-unsafe [--group core|products|toolchain]...";

pub fn run(args: &[String]) -> Done {
    let (_, groups) = groups(args, &[], USAGE)?;
    let workspace = Workspace::find()?;
    let table = fs::read_to_string(workspace.root.join(TABLE)).map_err(|e| format!("{TABLE}: {e}"))?;
    let mut bad = Vec::new();
    for (repo, dir) in workspace.cloned_of(&groups) {
        if repo.upstream.is_some() {
            continue;
        }
        let allowed = allowed(&table, &repo.name);
        for file in listed(&dir, &[])?.iter().filter(|f| f.ends_with(".rs") && !theirs(f)) {
            let text = fs::read(dir.join(file)).map_err(|e| format!("{file}: {e}"))?;
            let used = is_unsafe(&String::from_utf8_lossy(&text));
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

fn is_unsafe(text: &str) -> bool {
    let code = without_strings(text);
    code.match_indices("unsafe").any(|(at, word)| {
        let part = |c: char| c == '_' || c.is_alphanumeric();
        let (before, after) = (&code[..at], &code[at + word.len()..]);
        if before.ends_with(part) || after.starts_with(part) {
            return false;
        }
        let next = after.trim_start();
        let next = next
            .strip_prefix("extern")
            .map_or(next, |n| n.trim_start().trim_start_matches('"').trim_start());
        !next.strip_prefix("fn").is_some_and(|n| !n.starts_with(part))
    })
}

#[cfg(test)]
mod tests {
    use super::{allowed, is_unsafe};

    #[test]
    fn a_block_or_an_impl_is_unsafe_and_a_signature_is_not() {
        for code in [
            "@ { a() }",
            "let b = @{c};",
            "a / @ { b }",
            "p(\"//\"); @\n{ b }",
            "p('\"'); @ { b }",
            "@ impl Send for D {}",
            "@ extern \"C\" { }",
            "#[@(no_mangle)]",
        ] {
            assert!(is_unsafe(&code.replace('@', "unsafe")), "{code}");
        }
        for code in [
            "unsafe fn a() {}",
            "type A = unsafe extern \"C\" fn();",
            "\"unsafe { }\"",
            "r#\"unsafe { \" }\"#",
            "forbid(unsafe_code)",
        ] {
            assert!(!is_unsafe(code), "{code}");
        }
    }

    #[test]
    fn a_repository_has_the_paths_of_its_own_rows() {
        let table = "| Repo | Path | Why |\n| --- | --- | --- |\n| a | `x/`, `y.rs` | z `no` |\n| b | `w` | v |\n";
        assert_eq!((allowed(table, "a"), allowed(table, "c")), (vec!["x/", "y.rs"], vec![]));
    }
}
