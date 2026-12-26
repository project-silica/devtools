use crate::check_deps::plain;
use crate::files::{under, walk};
use crate::git::listed;
use crate::rules::theirs;
use crate::workspace::{Workspace, plain_name};
use crate::{Done, Stop, stop};
use std::fs;
use std::path::{Path, PathBuf};

const TABLE: &str = "spec/UNSAFE_MODULES.md";

pub fn run(args: &[String]) -> Done {
    let workspace = Workspace::find()?;
    let bad = match (args, workspace.only(args)) {
        ([], _) => everywhere(&workspace)?,
        (_, Some(repo)) => references(&workspace, &repo.name, &workspace.dir(repo), &repo.ours()),
        _ => {
            return stop(format!(
                "{} is not understood here (usage: dev check-docs [repository])",
                args.join(" ")
            ));
        }
    };
    bad.iter().for_each(|b| println!("ERROR: check-docs: {b}"));
    if !bad.is_empty() {
        return Err(Stop::Failed);
    }
    println!("CHECK-DOCS: OK");
    Ok(())
}

fn everywhere(workspace: &Workspace) -> Result<Vec<String>, Stop> {
    let root = &workspace.root;
    let mut bad = unsafe_modules(root);
    bad.extend(unsafe_paths(workspace));
    bad.extend(copied_sources(root));
    bad.extend(references(workspace, "workshop", root, &[]));
    for repo in workspace.asked(&[], "")? {
        bad.extend(references(workspace, &repo.name, &workspace.dir(repo), &repo.ours()));
    }
    Ok(bad)
}

fn elsewhere(workspace: &Workspace, path: &Path) -> bool {
    let to = plain(path);
    let name = under(&to, &workspace.root).iter().next().unwrap_or_default();
    let repo = workspace.manifest.repos.iter().find(|r| name == r.place());
    repo.is_some_and(|r| !workspace.dir(r).join(".git").exists())
}

fn cells(line: &str) -> Vec<&str> {
    line.split('|').skip(1).map(str::trim).collect()
}

fn unsafe_modules(root: &Path) -> Vec<String> {
    let file = "spec/UNSAFE_MODULES.md";
    let Ok(text) = fs::read_to_string(root.join(file)) else {
        return vec![format!("{file}: missing machine-parsed unsafe allowlist")];
    };
    let row = |l: &str| l.starts_with('|') && cells(l).len() > 1;
    let heading = |l: &str| row(l) && cells(l)[..2] == ["Repo", "Path"];
    let ruler = |l: &str| {
        row(l)
            && cells(l)[..2]
                .iter()
                .all(|c| !c.is_empty() && c.bytes().all(|b| b == b'-'))
    };
    if !text.lines().any(heading) || !text.lines().any(ruler) {
        return vec![format!(
            "{file}: missing markdown table header/separator (| Repo | Path | ...)"
        )];
    }
    let mut bad = Vec::new();
    for (number, line) in (1..)
        .zip(text.lines())
        .filter(|(_, l)| l.starts_with('|') && !heading(l) && !ruler(l))
    {
        let cells = cells(line);
        if cells.len() < 4 {
            bad.push(format!("{file}: line {number}: expected 3 table columns"));
            continue;
        }
        let (repo, path) = (cells[0], cells[1]);
        if !plain_name(repo) {
            bad.push(format!("{file}: line {number}: invalid repo name \"{repo}\""));
        }
        if path.split('`').nth(1).is_none_or(str::is_empty) || path.matches('`').count() < 2 {
            bad.push(format!("{file}: line {number}: missing backticked path in \"{path}\""));
        }
    }
    bad
}

fn copied_sources(root: &Path) -> Vec<String> {
    let mut bad = Vec::new();
    walk(&root.join("docs"), &|_| true, &mut |doc| {
        if doc.extension().is_none_or(|e| e != "md") {
            return;
        }
        let name = under(doc, root).display();
        let Ok(text) = fs::read_to_string(doc) else {
            bad.push(format!("{name}: cannot be read as text"));
            return;
        };
        let mut open: Option<(usize, &str, String)> = None;
        for (number, line) in (1..).zip(text.lines()) {
            match &mut open {
                None => {
                    let path = line.strip_prefix("```rust file=");
                    open = path.map(|p| (number, p, String::new()));
                }
                Some((start, path, copy)) if line.starts_with("```") => {
                    let source = fs::read_to_string(root.join(*path)).unwrap_or_default();
                    if source.is_empty() {
                        bad.push(format!(
                            "{name}: line {start}: file={path}: no such file (or it is empty)"
                        ));
                    } else if source.trim_end_matches('\n') != copy.trim_end_matches('\n') {
                        let copy = "(copy the file into the doc)";
                        bad.push(format!("{name}: line {start}: the block differs from {path} {copy}"));
                    }
                    open = None;
                }
                Some((_, _, copy)) => {
                    copy.push_str(line);
                    copy.push('\n');
                }
            }
        }
        if let Some((start, path, _)) = open {
            bad.push(format!("{name}: line {start}: the block of {path} never ends"));
        }
    });
    bad
}

fn unsafe_paths(workspace: &Workspace) -> Vec<String> {
    let table = fs::read_to_string(workspace.root.join(TABLE)).unwrap_or_default();
    let mut bad = Vec::new();
    let rows = table.lines().filter(|l| l.starts_with('|')).map(cells);
    for row in rows.filter(|r| r.len() > 2 && r[0] != "Repo" && !r[0].starts_with('-')) {
        let Some(repo) = workspace.manifest.repo(row[0]) else {
            if plain_name(row[0]) {
                bad.push(format!("{TABLE}: {} is no repository of the workspace", row[0]));
            }
            continue;
        };
        let dir = workspace.dir(repo);
        let files = if dir.join(".git").exists() {
            listed(&dir, &[]).ok()
        } else {
            None
        };
        let Some(files) = files else { continue };
        for path in row[1].split('`').skip(1).step_by(2) {
            if !files.iter().any(|f| f.starts_with(path)) {
                bad.push(format!("{TABLE}: {} has no {path}", row[0]));
            }
        }
    }
    bad
}

fn links(line: &str) -> Vec<&str> {
    let targets = line.split("](").skip(1).filter_map(|l| l.split([')', ' ', '#']).next());
    targets.filter(|t| !t.is_empty() && !t.contains(':')).collect()
}

fn tools(line: &str) -> Vec<&str> {
    let part = |c: char| c.is_ascii_alphanumeric() || "_-".contains(c);
    let mut named = Vec::new();
    for (at, start) in line.match_indices("tools/") {
        let rest = &line[at + start.len()..];
        let end = rest.find(|c| !part(c)).unwrap_or(rest.len());
        let before = line[..at].strip_suffix("./").unwrap_or(&line[..at]);
        let whole = !before.ends_with(|c: char| part(c) || "/.$}".contains(c));
        if whole && end > 0 && rest[end..].starts_with(".sh") {
            named.push(&line[at..at + start.len() + end + 3]);
        }
    }
    named
}

fn documents_named(line: &str) -> Vec<&str> {
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let bytes = line.as_bytes();
    let mut named = Vec::new();
    for (at, _) in ["spec/", "docs/"].iter().flat_map(|d| line.match_indices(d)) {
        let stem = at + 5;
        let end = stem + bytes[stem..].iter().take_while(|b| word(**b) || **b == b'-').count();
        let kind = ["md", "toml"]
            .iter()
            .find(|k| line[end..].strip_prefix('.').is_some_and(|r| r.starts_with(**k)));
        let Some(kind) = kind else { continue };
        let after = end + 1 + kind.len();
        let whole = end > stem && (at == 0 || !word(bytes[at - 1])) && bytes.get(after).is_none_or(|b| !word(*b));
        if whole {
            named.push(&line[at..after]);
        }
    }
    named
}

fn references(workspace: &Workspace, repo: &str, dir: &Path, ours: &[String]) -> Vec<String> {
    let root = &workspace.root;
    if !dir.join(".git").exists() {
        return Vec::new();
    }
    let list = match listed(dir, ours) {
        Ok(list) => list,
        Err(why) => return vec![format!("{repo}: git cannot list its files: {why}")],
    };
    let has_tools = root.join("tools").is_dir();
    let mut bad = Vec::new();
    for file in list.iter().filter(|f| !theirs(f)) {
        let path = dir.join(file);
        let (guide, flow) = (file.ends_with(".md"), file.ends_with(".yml"));
        let Ok(bytes) = fs::read(&path) else { continue };
        if bytes.iter().take(8000).any(|b| *b == 0) {
            continue;
        }
        for (number, line) in (1..).zip(String::from_utf8_lossy(&bytes).lines()) {
            for doc in documents_named(line) {
                if !root.join(doc).exists() && !dir.join(doc).exists() {
                    bad.push(format!("{repo}/{file}:{number}: names {doc}, which does not exist"));
                }
            }
            let linked = links(line).into_iter().filter(|_| guide);
            let absent = |to: PathBuf| !to.exists() && !elsewhere(workspace, &to);
            let linked = linked.filter(|l| absent(path.with_file_name("").join(l)));
            let called = tools(line).into_iter().filter(|_| has_tools && (guide || flow));
            let called = called.filter(|t| !root.join(t).exists() && !dir.join(t).exists());
            for gone in linked.chain(called) {
                bad.push(format!("{repo}/{file}:{number}: names {gone}, which does not exist"));
            }
        }
    }
    bad
}

#[cfg(test)]
mod tests {
    use super::documents_named;

    #[test]
    fn a_document_is_named_by_its_whole_path() {
        let line = "see `S/A_b-1.md`, xS/B.md, D/C.toml. D/D.mdx S/.md D/é.md"
            .replace("S/", "spec/")
            .replace("D/", "docs/");
        assert_eq!(
            documents_named(&line),
            [concat!("spec", "/A_b-1.md"), concat!("docs", "/C.toml")]
        );
    }
}
