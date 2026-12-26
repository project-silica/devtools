use crate::files::{entries, name, walk};
use crate::git::listed;
use crate::rules::theirs;
use crate::workspace::{GROUPS, Repo, Workspace};
use crate::{Done, Stop, stop};
use std::fs;
use std::path::Path;

const USAGE: &str = "usage: dev check-target-purity [--group core|products|toolchain]... | [repository]";
const COMPILES: [&str; 5] = [
    "host-tools/src/dev/sdk.rs",
    "tools/lib/build.sh",
    "tools/lib/freestanding.sh",
    "tools/silica-cargo.sh",
    "tools/toolchain.sh",
];
const HEADERS: &str = "sysdeps/silica/include";
const STUBS: [&str; 10] = [
    "libm.a",
    "libpthread.a",
    "librt.a",
    "libdl.a",
    "libutil.a",
    "libresolv.a",
    "libssp.a",
    "libssp_nonshared.a",
    "libstdc++.a",
    "crt0.o",
];

type Rule = (&'static str, fn(&str) -> bool, fn(&str) -> bool);

const RULES: [Rule; 8] = [
    ("poses as Hermit", every, hermit),
    ("poses as no system or a generic one", every, generic),
    ("tells CMake of another system", every, cmake),
    ("defines another system's macro", built, macros),
    ("asks for another system's functions", written, gnu),
    ("builds the compiler's runtime for bare metal", every, bare_metal),
    ("names a path of another system", program, ambient),
    ("fetches while it builds", tool, fetches),
];

fn every(_: &str) -> bool {
    true
}

fn built(file: &str) -> bool {
    !file.starts_with("scripts/")
}

fn written(file: &str) -> bool {
    !theirs(file)
}

fn program(file: &str) -> bool {
    let test = |part: &str| part == "test" || part == "tests";
    written(file) && !tool(file) && !file.starts_with(".github/") && !file.split('/').any(test)
}

fn tool(file: &str) -> bool {
    file.starts_with("tools/")
}

fn any(line: &str, all: &[&str]) -> bool {
    all.iter().any(|one| line.contains(one))
}

fn single_spaced(line: &str) -> String {
    line.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn has_words(line: &str, words: &str) -> bool {
    let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    line.match_indices(words)
        .any(|(at, _)| !part(line[..at].chars().next_back()) && !part(line[at + words.len()..].chars().next()))
}

fn hermit(line: &str) -> bool {
    let bare: String = line.split_whitespace().collect();
    any(&bare, &["\"os\":\"hermit\"", "silica-hosted.json"])
}

fn generic(line: &str) -> bool {
    any(line, &["unknown-none", "generic-gnu"])
}

fn cmake(line: &str) -> bool {
    let line = single_spaced(line);
    ["Generic", "Linux"].iter().any(|system| {
        line.contains(&format!("CMAKE_SYSTEM_NAME={system}"))
            || line.contains(&format!("set(CMAKE_SYSTEM_NAME {system})"))
    })
}

fn macros(line: &str) -> bool {
    let sources = [
        "-D_GNU_SOURCE",
        "-D_DEFAULT_SOURCE",
        "-D_BSD_SOURCE",
        "-D_XOPEN_SOURCE",
        "-D_POSIX_C_SOURCE",
    ];
    any(line, &["-D__linux__", "-D__unix__"]) || any(line, &sources)
}

fn gnu(line: &str) -> bool {
    single_spaced(line).contains("#define _GNU_SOURCE")
}

fn bare_metal(line: &str) -> bool {
    line.contains("COMPILER_RT_BAREMETAL_BUILD")
}

fn ambient(line: &str) -> bool {
    let etc = [
        "hosts",
        "resolv.conf",
        "passwd",
        "group",
        "protocols",
        "services",
        "localtime",
    ];
    let dev = ["urandom", "ptmx", "shm", "tty", "null"];
    let after = |dir: &str, names: &[&str]| {
        line.match_indices(dir)
            .any(|(at, _)| names.iter().any(|n| line[at + dir.len()..].starts_with(n)))
    };
    after("/etc/", &etc) || after("/dev/", &dev) || line.contains("/proc/self")
}

fn fetches(line: &str) -> bool {
    has_words(&single_spaced(line), "git clone") || has_words(line, "curl") || has_words(line, "wget")
}

fn home(line: &str) -> bool {
    line.match_indices("/home/").any(|(at, dir)| {
        let user = &line[at + dir.len()..];
        user.find(|c: char| !(c.is_ascii_alphanumeric() || "._-".contains(c)))
            .is_some_and(|n| n > 0 && user[n..].starts_with('/'))
    })
}

fn impure(repo: &Repo, dir: &Path) -> Result<Vec<String>, String> {
    let mut bad = Vec::new();
    for file in listed(dir, &repo.ours())? {
        if file.split('/').any(|part| part == "vendor") {
            continue;
        }
        let place = format!("{}/{file}", repo.name);
        if repo.name == "kernel" && file.starts_with("targets/") {
            bad.push(format!("{place} describes a target outside the compiler"));
        }
        let compiles = repo.group != GROUPS[0] || repo.name == "os" && COMPILES.contains(&file.as_str());
        let rules: Vec<&Rule> = RULES.iter().filter(|(_, held, _)| compiles && held(&file)).collect();
        let tests = repo.upstream.is_some() && file.split('/').any(|part| part == "test");
        let bytes = fs::read(dir.join(&file)).map_err(|e| format!("{place}: {e}"))?;
        for (number, line) in (1..).zip(String::from_utf8_lossy(&bytes).lines()) {
            let runs = tests && line.contains("RUN: ");
            let found = rules.iter().filter(|(.., wrong)| !runs && wrong(line));
            let found = found.map(|(what, ..)| *what);
            let found = found.chain(home(line).then_some("names somebody's home directory"));
            bad.extend(found.map(|what| format!("{place}:{number} {what}: {}", line.trim())));
        }
    }
    walk(&dir.join(HEADERS), &|_| true, &mut |file| {
        if let Ok(to) = fs::read_link(file) {
            let (file, to) = (file.display(), to.display());
            bad.push(format!("{file} is another system's header: {to}"));
        }
    });
    Ok(bad)
}

fn stubs(root: &Path) -> Vec<String> {
    let built = entries(&root.join("target")).into_iter();
    let sysroots = built.filter(|d| name(d).starts_with("sysroot-"));
    let stubs = sysroots.flat_map(|d| STUBS.map(|s| d.join("lib").join(s)));
    let there = stubs.filter(|s| s.exists());
    there.map(|s| format!("{} is an empty library", s.display())).collect()
}

pub fn run(args: &[String]) -> Done {
    let workspace = Workspace::find()?;
    let asked = workspace.asked(args, USAGE)?;
    if asked.is_empty() {
        return stop("none of the repositories asked for is cloned");
    }
    let mut bad = if args.is_empty() {
        stubs(&workspace.root)
    } else {
        Vec::new()
    };
    for repo in asked {
        bad.extend(impure(repo, &workspace.dir(repo))?);
    }
    bad.iter().for_each(|b| println!("ERROR: check-target-purity: {b}"));
    if !bad.is_empty() {
        return Err(Stop::Failed);
    }
    println!("CHECK-TARGET-PURITY: OK");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_rule_knows_what_it_forbids() {
        type Case = (fn(&str) -> bool, &'static [&'static str], &'static [&'static str]);
        let cases: [Case; 9] = [
            (
                hermit,
                &["\"os\" :  \"hermit\"", "x silica-hosted.json"],
                &["\"os\": \"silica\"", "silica-hosted"],
            ),
            (
                generic,
                &["amd64-unknown-none", "x-generic-gnu"],
                &["projectsilica-silica"],
            ),
            (
                cmake,
                &["-DCMAKE_SYSTEM_NAME=Linux", "set(CMAKE_SYSTEM_NAME   Generic)"],
                &["CMAKE_SYSTEM_NAME=Silica"],
            ),
            (
                macros,
                &["-D__linux__=1", "-D_POSIX_C_SOURCE=2"],
                &["-DX_SOURCE", "_GNU_SOURCE"],
            ),
            (gnu, &["#define   _GNU_SOURCE"], &["#ifdef _GNU_SOURCE"]),
            (bare_metal, &["-DCOMPILER_RT_BAREMETAL_BUILD=ON"], &["COMPILER_RT"]),
            (
                ambient,
                &["open(\"/etc/hosts\")", "/dev/null", "/proc/self/maps"],
                &["/etc/x", "/dev/x hosts"],
            ),
            (
                fetches,
                &["git  clone x", "(curl -f)", "wget"],
                &["libcurl", "curl_easy", "git cloned"],
            ),
            (
                home,
                &[concat!("/home", "/a.b-c/x")],
                &["/home/", "/home/$USER/x", "/home/a"],
            ),
        ];
        for (rule, wrong, right) in cases {
            wrong.iter().for_each(|l| assert!(rule(l), "{l}"));
            right.iter().for_each(|l| assert!(!rule(l), "{l}"));
        }
    }
}
