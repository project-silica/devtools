use crate::files::{entries, name};
use crate::git::{listed, quiet};
use crate::workspace::{FILE, Workspace};
use crate::{Done, Stop, groups, stop};
use std::ops::Range;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Rust,
    C,
    Assembly,
    Ir,
    Shell,
    Toml,
    Cmake,
    Yaml,
    Lines,
    Markup,
}

const DATA: [&str; 9] = [
    "acceptable",
    "bin",
    "diff",
    "elf",
    "invalid",
    "json",
    "lock",
    "patch",
    "valid",
];
const UNREAD: [&str; 4] = ["Makefile", "GNUmakefile", "Dockerfile", "Containerfile"];

enum Reads {
    As(Kind),
    Data,
    Unknown,
}

fn kind(path: &str, text: &str) -> Reads {
    let name = path.rsplit('/').next().unwrap_or(path);
    let name = name.strip_suffix(".in").unwrap_or(name);
    if name == "CMakeLists.txt" {
        return Reads::As(Kind::Cmake);
    }
    let Some((_, extension)) = name.rsplit_once('.') else {
        let first = text.lines().next().unwrap_or("");
        return match first.strip_prefix("#!") {
            Some(run) if run.split([' ', '/']).any(|w| ["sh", "bash", "dash"].contains(&w)) => Reads::As(Kind::Shell),
            Some(_) => Reads::Unknown,
            None if UNREAD.contains(&name) => Reads::Unknown,
            None => Reads::Data,
        };
    };
    if extension == "s" {
        return Reads::As(Kind::Assembly);
    }
    Reads::As(match extension.to_ascii_lowercase().as_str() {
        "rs" | "idl" => Kind::Rust,
        "gitignore" | "gitattributes" | "gitmodules" | "pins" | "tsv" | "txt" | "pem" | "flags" | "ini" => Kind::Lines,
        "svg" | "html" | "md" | "xml" => Kind::Markup,
        "c" | "h" | "cc" | "cpp" | "hpp" | "inc" | "webidl" | "s" | "ld" => Kind::C,
        "ll" => Kind::Ir,
        "sh" | "bash" | "awk" => Kind::Shell,
        "toml" => Kind::Toml,
        "cmake" => Kind::Cmake,
        "yml" | "yaml" => Kind::Yaml,
        data if DATA.contains(&data) => return Reads::Data,
        _ => return Reads::Unknown,
    })
}

fn line_end(b: &[u8], from: usize) -> usize {
    b[from..].iter().position(|c| *c == b'\n').map_or(b.len(), |n| from + n)
}

fn quoted(b: &[u8], open: usize) -> usize {
    let quote = b[open];
    let mut i = open + 1;
    while i < b.len() && b[i] != quote {
        i += if b[i] == b'\\' { 2 } else { 1 };
    }
    (i + 1).min(b.len())
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80
}

fn raw_string(b: &[u8], i: usize) -> Option<usize> {
    if i > 0 && is_word(b[i - 1]) {
        return None;
    }
    let mut at = i;
    if matches!(b[at], b'b' | b'c') {
        at += 1;
    }
    if b.get(at) != Some(&b'r') {
        return None;
    }
    at += 1;
    let hashes = b[at..].iter().take_while(|c| **c == b'#').count();
    at += hashes;
    if b.get(at) != Some(&b'"') {
        return None;
    }
    at += 1;
    while at < b.len() {
        if b[at] == b'"' && b[at + 1..].iter().take_while(|c| **c == b'#').count() >= hashes {
            return Some(at + 1 + hashes);
        }
        at += 1;
    }
    Some(b.len())
}

fn char_literal(text: &str, i: usize) -> Option<usize> {
    let mut rest = text[i + 1..].chars();
    match rest.next()? {
        '\\' => Some(quoted(text.as_bytes(), i)),
        c => (rest.next() == Some('\'')).then(|| i + 2 + c.len_utf8()),
    }
}

fn attribute(b: &[u8], i: usize) -> usize {
    let blank = |mut at: usize| {
        while matches!(b.get(at), Some(b' ' | b'\t' | b'\n')) {
            at += 1;
        }
        at
    };
    let mut at = blank(i + 1);
    if b.get(at) == Some(&b'!') {
        at = blank(at + 1);
    }
    if b.get(at) != Some(&b'[') {
        return i + 1;
    }
    at = blank(at + 1);
    let conditional = b[at..].starts_with(b"cfg_attr");
    let (mut depth, mut documents) = (1, false);
    while at < b.len() && depth > 0 {
        if b[at..].starts_with(b"doc") && !is_word(b[at - 1]) && b.get(blank(at + 3)) == Some(&b'=') {
            documents = true;
        }
        if !documents && !conditional {
            return i + 1;
        }
        at = match b[at] {
            b'"' => quoted(b, at),
            b'r' => raw_string(b, at).unwrap_or(at + 1),
            c => {
                depth += i32::from(c == b'[') - i32::from(c == b']');
                at + 1
            }
        };
    }
    if documents { at.min(b.len()) } else { i + 1 }
}

fn immediate(b: &[u8], i: usize) -> bool {
    let before = b[..i].iter().rev().find(|c| !b" \t".contains(c)).unwrap_or(&b'\n');
    let number = b.get(i + 1).is_some_and(u8::is_ascii_digit);
    b",[".contains(before) || number && *before != b'\n'
}

fn slashes(text: &str, kind: Kind) -> Vec<Range<usize>> {
    let b = text.as_bytes();
    let rust = kind == Kind::Rust;
    let mut found = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let next = b.get(i + 1).copied();
        match b[i] {
            b'/' if next == Some(b'/') => {
                let end = line_end(b, i);
                found.push(i..end);
                i = end;
            }
            b'/' if next == Some(b'*') => {
                let start = i;
                let mut depth = 1;
                i += 2;
                while i < b.len() && depth > 0 {
                    if b[i..].starts_with(b"*/") {
                        depth -= 1;
                        i += 2;
                    } else if rust && b[i..].starts_with(b"/*") {
                        depth += 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                let i_end = i.min(b.len());
                found.push(start..i_end);
                i = i_end;
            }
            b'#' if rust => {
                let end = attribute(b, i);
                if end > i + 1 {
                    found.push(i..end);
                }
                i = end;
            }
            b'#' if kind == Kind::Assembly && !immediate(b, i) => {
                let end = line_end(b, i);
                found.push(i..end);
                i = end;
            }
            b'"' => i = quoted(b, i),
            b'\'' if rust => i = char_literal(text, i).unwrap_or(i + 1),
            b'\'' if i > 0 && b[i - 1].is_ascii_hexdigit() && next.is_some_and(|c| c.is_ascii_hexdigit()) => i += 1,
            b'\'' => i = quoted(b, i).min(line_end(b, i)),
            b'r' | b'b' | b'c' if rust => i = raw_string(b, i).unwrap_or(i + 1),
            b'R' if !rust && next == Some(b'"') => {
                let open = b[i..].iter().position(|c| *c == b'(').map_or(b.len(), |n| i + n);
                let close = format!("){}\"", &text[(i + 2).min(open)..open]);
                i = text[open..].find(&close).map_or(b.len(), |n| open + n + close.len());
            }
            _ => i += 1,
        }
    }
    found
}

pub fn without_strings(text: &str) -> String {
    let b = text.as_bytes();
    let (mut out, mut i) = (String::with_capacity(text.len()), 0);
    while i < b.len() {
        let end = match b[i] {
            b'"' => Some(quoted(b, i)),
            b'\'' => char_literal(text, i),
            b'r' | b'b' | b'c' => raw_string(b, i),
            _ => None,
        };
        if let Some(end) = end {
            out.push_str("\"\"");
            i = end;
        } else {
            let c = text[i..].chars().next().unwrap_or(' ');
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

struct Shell<'a> {
    text: &'a str,
    b: &'a [u8],
    found: Vec<Range<usize>>,
    documents: Vec<Document>,
    from: usize,
}

struct Document {
    word: String,
    tabs: bool,
    plain: bool,
    command: Range<usize>,
}

fn nameless(path: &str) -> bool {
    !path.starts_with('&') && !path.rsplit('/').next().is_some_and(|name| name.contains('.'))
}

impl Shell<'_> {
    fn expansion(&mut self, i: usize) -> usize {
        match self.b.get(i + 1) {
            Some(b'(') if self.b.get(i + 2) == Some(&b'(') => self.arithmetic(i + 3),
            Some(b'(') => self.commands(i + 2, Some(b')')),
            Some(b'{') => self.parameter(i + 2),
            Some(b'\'') => quoted(self.b, i + 1),
            Some(b'"') => self.double(i + 2),
            Some(_) => i + 2,
            None => i + 1,
        }
    }

    fn arithmetic(&mut self, mut i: usize) -> usize {
        let mut depth = 2;
        while i < self.b.len() && depth > 0 {
            match self.b[i] {
                b'$' => {
                    i = self.expansion(i);
                    continue;
                }
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        i
    }

    fn parameter(&mut self, mut i: usize) -> usize {
        while i < self.b.len() {
            match self.b[i] {
                b'}' => return i + 1,
                b'\\' => i += 2,
                b'$' => i = self.expansion(i),
                b'"' => i = self.double(i + 1),
                b'\'' => i = self.single(i),
                b'`' => i = self.commands(i + 1, Some(b'`')),
                _ => i += 1,
            }
        }
        i
    }

    fn single(&self, i: usize) -> usize {
        self.b[i + 1..]
            .iter()
            .position(|c| *c == b'\'')
            .map_or(self.b.len(), |n| i + 2 + n)
    }

    fn double(&mut self, mut i: usize) -> usize {
        while i < self.b.len() {
            match self.b[i] {
                b'"' => return i + 1,
                b'\\' => i += 2,
                b'$' if matches!(self.b.get(i + 1), Some(b'(' | b'{')) => i = self.expansion(i),
                b'`' => i = self.commands(i + 1, Some(b'`')),
                _ => i += 1,
            }
        }
        i
    }

    fn here(&mut self, mut i: usize) -> usize {
        i += 2;
        let tabs = self.b.get(i) == Some(&b'-');
        i += usize::from(tabs);
        while matches!(self.b.get(i), Some(b' ' | b'\t')) {
            i += 1;
        }
        let start = i;
        while i < self.b.len() && !b" \t\n;&|<>()".contains(&self.b[i]) {
            i = match self.b[i] {
                b'\'' => self.single(i),
                b'"' => quoted(self.b, i),
                _ => i + 1,
            };
        }
        let word = &self.text[start..i];
        let bare: String = word.chars().filter(|c| !"'\"\\".contains(*c)).collect();
        self.documents.push(Document {
            tabs,
            plain: bare.len() < word.len(),
            word: bare,
            command: self.from..line_end(self.b, i),
        });
        i
    }

    fn bodies(&mut self, mut i: usize) -> usize {
        for Document {
            word,
            tabs,
            plain,
            command,
        } in std::mem::take(&mut self.documents)
        {
            let body = i;
            while i < self.b.len() {
                let end = line_end(self.b, i);
                let line = &self.text[i..end];
                let at = i;
                i = (end + 1).min(self.b.len());
                if (if tabs { line.trim_start_matches('\t') } else { line }) == word {
                    self.document(body..at, plain, &self.text[command]);
                    break;
                }
            }
        }
        i
    }

    fn document(&mut self, body: Range<usize>, plain: bool, command: &str) {
        let text = &self.text[body.clone()];
        let to = command.rsplit_once('>').map(|(_, to)| to.trim_start());
        let to = to.and_then(|to| to.split([' ', '\t', '<', '|', ';', '&']).next());
        let to = to.map(|to| to.trim_matches('"')).filter(|to| !to.is_empty());
        let read = match kind(to.unwrap_or(""), text) {
            Reads::As(kind) if to.is_some() || text.starts_with("#!") => comments(kind, text),
            Reads::Unknown | Reads::Data if to.is_some_and(nameless) => hashes(text),
            _ => Vec::new(),
        };
        self.inside(body.start, read);
        let mut i = body.start;
        while !plain && i < body.end {
            i = match self.b[i] {
                b'\\' => i + 2,
                b'$' if self.b.get(i + 1) == Some(&b'(') => self.expansion(i),
                _ => i + 1,
            };
        }
    }

    fn inside(&mut self, at: usize, found: Vec<Range<usize>>) {
        self.found.extend(found.into_iter().map(|r| r.start + at..r.end + at));
    }

    fn program(&mut self, open: usize, end: usize) {
        let text = &self.text[open + 1..end.max(open + 2) - 1];
        if !text.contains('\n') {
            return;
        }
        let words: Vec<&str> = self.text[self.from.min(open)..open].split_whitespace().collect();
        let found = if words.last() == Some(&"-c") {
            shell(text)
        } else if words.iter().any(|w| ["awk", "jq", "perl", "sed"].contains(w)) {
            hashes(text)
        } else {
            return;
        };
        self.inside(open + 1, found);
    }

    fn commands(&mut self, i: usize, end: Option<u8>) -> usize {
        let outer = std::mem::replace(&mut self.from, i);
        let i = self.listed(i, end);
        self.from = outer;
        i
    }

    fn listed(&mut self, mut i: usize, end: Option<u8>) -> usize {
        let (mut depth, mut cases) = (0, 0);
        let mut fresh = true;
        while i < self.b.len() {
            let c = self.b[i];
            if Some(c) == end && depth == 0 && (c != b')' || cases == 0) {
                return i + 1;
            }
            let was_fresh = std::mem::replace(&mut fresh, false);
            match c {
                b'#' if was_fresh => {
                    let stop = line_end(self.b, i);
                    let line = &self.text[i..stop];
                    let stop = if end == Some(b'`') {
                        line.find('`').map_or(stop, |n| i + n)
                    } else {
                        stop
                    };
                    if !(i == 0 && line.starts_with("#!")) {
                        self.found.push(i..stop);
                    }
                    i = stop;
                }
                b'\n' => {
                    i = self.bodies(i + 1);
                    self.from = i;
                    fresh = true;
                }
                b' ' | b'\t' | b';' | b'&' | b'|' | b'>' => {
                    i += 1;
                    if b";&|".contains(&c) {
                        self.from = i;
                    }
                    fresh = true;
                }
                b'<' if self.b[i..].starts_with(b"<<<") => i += 3,
                b'<' if self.b[i..].starts_with(b"<<") => i = self.here(i),
                b'<' => i += 1,
                b'(' if was_fresh && self.b.get(i + 1) == Some(&b'(') => i = self.arithmetic(i + 2),
                b'(' => {
                    depth += 1;
                    i += 1;
                    fresh = true;
                }
                b')' => {
                    if depth > 0 {
                        depth -= 1;
                    }
                    i += 1;
                    fresh = true;
                }
                b'\\' => i += 2,
                b'$' => i = self.expansion(i),
                b'"' => {
                    let open = i;
                    i = self.double(i + 1);
                    self.program(open, i);
                }
                b'\'' => {
                    let open = i;
                    i = self.single(i);
                    self.program(open, i);
                }
                b'`' => i = self.commands(i + 1, Some(b'`')),
                _ if is_word(c) => {
                    let start = i;
                    while i < self.b.len() && is_word(self.b[i]) {
                        i += 1;
                    }
                    let alone = was_fresh && self.b.get(i).is_none_or(|c| b" \t\n;)&|".contains(c));
                    match &self.text[start..i] {
                        "case" if alone => cases += 1,
                        "esac" if alone && cases > 0 => cases -= 1,
                        _ => {}
                    }
                }
                _ => i += 1,
            }
        }
        i
    }
}

fn shell(text: &str) -> Vec<Range<usize>> {
    let mut shell = Shell {
        text,
        b: text.as_bytes(),
        found: Vec::new(),
        documents: Vec::new(),
        from: 0,
    };
    shell.commands(0, None);
    let mut found = shell.found;
    found.sort_by_key(|r| (r.start, r.end));
    found.dedup_by_key(|r| r.start);
    found
}

fn hashes(text: &str) -> Vec<Range<usize>> {
    let b = text.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while at < b.len() {
        let end = line_end(b, at);
        let mut i = at;
        while i < end {
            let first = i == at || b" \t;{}".contains(&b[i - 1]);
            i = match b[i] {
                b'"' => quoted(b, i).min(end),
                b'\\' => i + 2,
                b'#' if first && (i + 1 == end || b" #".contains(&b[i + 1])) => {
                    found.push(i..end);
                    end
                }
                _ => i + 1,
            };
        }
        at = end + 1;
    }
    found
}

fn toml(text: &str, single: bool) -> Vec<Range<usize>> {
    let b = text.as_bytes();
    let mut found = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let triple = |q: &str| {
            text[i..]
                .starts_with(q)
                .then(|| text[i + 3..].find(q).map_or(b.len(), |n| i + n + 6))
        };
        i = match b[i] {
            b'#' => {
                let end = line_end(b, i);
                found.push(i..end);
                end
            }
            b'"' => triple("\"\"\"").unwrap_or_else(|| quoted(b, i)),
            b'\'' if single => triple("'''").unwrap_or_else(|| {
                b[i + 1..]
                    .iter()
                    .position(|c| *c == b'\'')
                    .map_or(b.len(), |n| i + n + 2)
            }),
            _ => i + 1,
        };
    }
    found
}

fn semicolons(text: &str) -> Vec<Range<usize>> {
    let b = text.as_bytes();
    let (mut found, mut i) = (Vec::new(), 0);
    while i < b.len() {
        i = match b[i] {
            b'"' => text[i + 1..].find('"').map_or(b.len(), |n| i + n + 2),
            b';' => {
                let end = line_end(b, i);
                found.push(i..end);
                end
            }
            _ => i + 1,
        };
    }
    found
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn yaml(text: &str) -> Vec<Range<usize>> {
    let b = text.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while at < b.len() {
        let end = line_end(b, at);
        let mut i = at;
        while i < end {
            match b[i] {
                b'#' if i == at || b[i - 1] == b' ' => {
                    found.push(i..end);
                    break;
                }
                q @ (b'"' | b'\'') if i == at || b" [{,(".contains(&b[i - 1]) => {
                    i = b[i + 1..end].iter().position(|c| *c == q).map_or(i + 1, |n| i + n + 2);
                }
                _ => i += 1,
            }
        }
        let code = text[at..i.min(end)].trim_end();
        let next = (end + 1).min(b.len());
        at = next;
        if [": |", ": |-", ": |+", ": >", ": >-"].iter().any(|s| code.ends_with(s)) {
            let key = code.trim_start_matches([' ', '-']);
            let outer = code.len() - key.len();
            let mut stop = next;
            while stop < b.len() {
                let end = line_end(b, stop);
                let line = &text[stop..end];
                if !line.trim().is_empty() && indent(line) <= outer {
                    break;
                }
                stop = (end + 1).min(b.len());
            }
            if key.starts_with("run:") {
                found.extend(
                    shell(&text[next..stop])
                        .into_iter()
                        .map(|r| r.start + next..r.end + next),
                );
            }
            at = stop;
        }
    }
    found
}

fn lines(text: &str) -> Vec<Range<usize>> {
    let mut at = 0;
    let mut found = Vec::new();
    for line in text.split_inclusive('\n') {
        if line.starts_with('#') {
            found.push(at..at + line.trim_end_matches('\n').len());
        }
        at += line.len();
    }
    found
}

fn markup(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(open) = text[at..].find("<!--").map(|n| at + n) {
        at = text[open..].find("-->").map_or(text.len(), |n| open + n + 3);
        found.push(open..at);
    }
    found
}

fn comments(kind: Kind, text: &str) -> Vec<Range<usize>> {
    match kind {
        Kind::Rust | Kind::C | Kind::Assembly => slashes(text, kind),
        Kind::Ir => semicolons(text),
        Kind::Shell => shell(text),
        Kind::Toml => toml(text, true),
        Kind::Cmake => toml(text, false),
        Kind::Yaml => yaml(text),
        Kind::Lines => lines(text),
        Kind::Markup => markup(text),
    }
}

fn strip(text: &str, found: &[Range<usize>]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for r in found {
        out.push_str(&text[at..r.start]);
        let ends_line = text[r.end..].trim_start_matches([' ', '\t']).starts_with('\n');
        let before = out.trim_end_matches([' ', '\t']).len();
        at = r.end;
        if ends_line {
            out.truncate(before);
            at += text[at..].find('\n').unwrap_or(0);
            if out.is_empty() || out.ends_with('\n') {
                at += 1;
                while (out.is_empty() || out.ends_with("\n\n")) && text[at..].starts_with('\n') {
                    at += 1;
                }
            }
        } else if text[r.end..].is_empty() {
            out.truncate(before);
        } else if before == out.len() && !text[r.end..].starts_with([' ', '\t']) {
            out.push(' ');
        }
    }
    out.push_str(&text[at..]);
    out
}

const BANNED: &str = concat!("pyth", "on");
const BANNED_FILES: [&str; 7] = ["py", "pyc", "pyo", "pyw", "pyi", "pyz", "ipynb"];

pub fn theirs(name: &str) -> bool {
    name.split('/').any(|part| part == "vendor" || part == "patches")
}

fn is_script(name: &str) -> bool {
    name.split('/').any(|part| part == "__pycache__")
        || name
            .rsplit_once('.')
            .is_some_and(|(_, e)| BANNED_FILES.contains(&e.to_ascii_lowercase().as_str()))
}

fn mentions(text: &str) -> Vec<Range<usize>> {
    let lower = text.to_ascii_lowercase();
    let b = lower.as_bytes();
    let starts = lower.match_indices(BANNED).map(|(at, _)| at);
    starts
        .map(|at| at..at + BANNED.len())
        .filter(|r| {
            (r.start == 0 || !b[r.start - 1].is_ascii_alphanumeric())
                && b.get(r.end).is_none_or(|c| !c.is_ascii_alphabetic())
        })
        .collect()
}

fn report(name: &str, text: &str, found: &[Range<usize>], said: &mut Vec<String>) {
    let (mut at, mut line) = (0, 1);
    for r in found {
        line += text[at..r.start].matches('\n').count();
        at = r.start;
        let start = text[..at].rfind('\n').map_or(0, |n| n + 1);
        let shown = text[start..].lines().next().unwrap_or("").trim();
        said.push(format!("{name}:{line}: {shown}"));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    Comments,
    Interpreters,
    Strip,
}

const NOTICE: &str = "This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0. \
    If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.";

fn is_notice(comment: &str) -> bool {
    let marks = |w: &&str| !["/*", "*", "*/", "//", "#"].contains(w);
    let words = comment.split_whitespace().filter(marks);
    words.eq(NOTICE.split(' '))
}

const MARKS: &str = "/*#; \t";

fn opening(text: &str, found: &[Range<usize>]) -> usize {
    let line = |r: &Range<usize>| !text[r.clone()].starts_with("/*");
    let next = |w: &&[Range<usize>]| line(&w[0]) && line(&w[1]) && text[w[0].end..w[1].start] == *"\n";
    found
        .first()
        .map_or(0, |_| 1 + found.windows(2).take_while(next).count())
}

fn notice(text: &str, found: &[Range<usize>]) -> Vec<String> {
    let end = opening(text, found).checked_sub(1).map_or(0, |last| found[last].end);
    let lines = text[..end].lines().map(|l| l.replace(|c: char| c.is_ascii_digit(), ""));
    let lines = lines.map(|l| l.trim_matches(|c| MARKS.contains(c)).to_string());
    lines.filter(|l| !l.is_empty()).collect()
}

fn licensed(root: &Path, file: &str, ours: &[String], said: &[String]) -> bool {
    let dir = file.rsplit_once('/').map_or("", |(dir, _)| dir);
    let upstreams = |path: &PathBuf| {
        let other = format!("{dir}/{}", name(path));
        path.is_file() && !ours.iter().any(|o| o == other.trim_start_matches('/'))
    };
    let says_so = |path: PathBuf| {
        let Ok(text) = std::fs::read_to_string(&path) else {
            return false;
        };
        let Reads::As(kind) = kind(&name(&path), &text) else {
            return false;
        };
        let theirs = notice(&text, &comments(kind, &text));
        said.iter().all(|line| theirs.contains(line))
    };
    !said.is_empty() && entries(&root.join(dir)).into_iter().filter(upstreams).any(says_so)
}

const RUNNER: [&str; 4] = ["RUN", "REQUIRES", "UNSUPPORTED", "XFAIL"];
const MATCHER: [&str; 7] = ["", "-NEXT", "-SAME", "-NOT", "-DAG", "-LABEL", "-EMPTY"];

fn directives(text: &str, found: &mut Vec<Range<usize>>) {
    let split = |r: &Range<usize>| {
        text[r.clone()]
            .trim_start_matches(|c| MARKS.contains(c))
            .split_once(':')
    };
    let runs = found.iter().filter_map(split).filter(|(word, _)| *word == "RUN");
    let words: Vec<&str> = runs.flat_map(|(_, command)| command.split_whitespace()).collect();
    if words.is_empty() {
        return;
    }
    let flags = words.iter().filter_map(|w| w.trim_start_matches('-').split_once('='));
    let named = flags.filter(|(flag, _)| ["check-prefix", "check-prefixes"].contains(flag));
    let mut prefixes: Vec<&str> = named.flat_map(|(_, names)| names.split(',')).collect();
    prefixes.push("CHECK");
    let matcher = |word: &str| {
        let rest = prefixes.iter().filter_map(|p| word.strip_prefix(p));
        rest.into_iter().any(|r| MATCHER.contains(&r))
    };
    found.retain(|r| !split(r).is_some_and(|(word, _)| RUNNER.contains(&word) || matcher(word)));
}

fn remarks(root: &Path, file: &str, ours: &[String], kind: Kind, text: &str) -> Vec<Range<usize>> {
    let mut found = comments(kind, text);
    directives(text, &mut found);
    let opens = opening(text, &found);
    if opens > 0 && (is_notice(&text[..found[opens - 1].end]) || licensed(root, file, ours, &notice(text, &found))) {
        found.drain(..opens);
    }
    found
}

pub fn check(rule: Rule, root: &Path, only: &[String], except: &[String]) -> Result<Vec<String>, String> {
    let mut said = Vec::new();
    let ours = listed(root, only)?;
    for name in &ours {
        if rule == Rule::Interpreters && except.contains(name) {
            continue;
        }
        if rule == Rule::Interpreters && is_script(name) {
            said.push(format!("{name}: a script of the banned interpreter"));
            continue;
        }
        if theirs(name) {
            continue;
        }
        let path = root.join(name);
        let bytes = std::fs::read(&path).map_err(|e| format!("{name}: {e}"))?;
        if bytes.is_empty() || bytes.iter().take(8000).any(|b| *b == 0) {
            continue;
        }
        let text = match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(_) if matches!(kind(name, ""), Reads::Data) => continue,
            Err(_) => {
                said.push(format!("{name}: is not UTF-8, so no rule can read it"));
                continue;
            }
        };
        let found = match (rule, kind(name, &text)) {
            (Rule::Interpreters, _) => mentions(&text),
            (_, Reads::As(kind)) if only.is_empty() => comments(kind, &text),
            (_, Reads::As(kind)) => remarks(root, name, &ours, kind, &text),
            (_, Reads::Data) => continue,
            (_, Reads::Unknown) => {
                said.push(format!(
                    "{name}: a kind of file the rules cannot read (teach src/rules.rs)"
                ));
                continue;
            }
        };
        if found.is_empty() {
            continue;
        }
        if rule == Rule::Strip {
            std::fs::write(&path, strip(&text, &found)).map_err(|e| format!("{name}: {e}"))?;
            continue;
        }
        report(name, &text, &found, &mut said);
    }
    Ok(said)
}

impl Rule {
    fn name(self) -> &'static str {
        match self {
            Rule::Comments => "comments",
            Rule::Interpreters => "interpreters",
            Rule::Strip => "strip",
        }
    }
}

fn holds(dir: &Path, path: &str) -> bool {
    let list = [
        "ls-files",
        "--error-unmatch",
        "--cached",
        "--others",
        "--exclude-standard",
        "--",
    ];
    quiet(dir, &[&list[..], &[path]].concat()).is_some()
}

const USAGE: &str = "usage: dev rules [--strip] [--group core|products|toolchain | repository]...";

pub fn run(args: &[String]) -> Done {
    let stripping = args.first().is_some_and(|a| a == "--strip");
    let named = &args[usize::from(stripping)..];
    let workspace = Workspace::find()?;
    let by_group = named.first().is_none_or(|a| a == "--group");
    let mut named = named.to_vec();
    if by_group {
        let (_, groups) = groups(&named, &[], USAGE)?;
        let cloned = workspace.judged(&groups)?;
        named = cloned.iter().map(|(r, _)| r.name.clone()).collect();
        named.extend(workspace.root.join(".git").exists().then(|| "workshop".into()));
    }
    let known = |n: &String| n == "workshop" || workspace.manifest.repo(n).is_some();
    if let Some(other) = named.iter().find(|n| !known(n)) {
        return stop(format!("{other} is no repository of the workspace ({USAGE})"));
    }
    let wanted = |name: &str| named.iter().any(|n| n == name);
    let mut clean = true;
    let mut places = Vec::new();
    if wanted("workshop") && workspace.root.join(".git").exists() {
        places.push(("workshop", workspace.root.clone(), Vec::new(), &[][..]));
    }
    for (repo, dir) in workspace.cloned().filter(|(r, _)| wanted(&r.name)) {
        for gone in repo.owned.iter().filter(|p| !holds(&dir, p)) {
            println!("ERROR: rules: {} has no {gone}, which {FILE} calls ours", repo.name);
            clean = false;
        }
        places.push((&repo.name, dir, repo.ours(), &repo.interpreter));
    }
    if let Some(gone) = named.iter().find(|n| !places.iter().any(|(p, ..)| p == n)) {
        return stop(format!("{gone} is not cloned"));
    }
    let rules: &[Rule] = if stripping {
        &[Rule::Strip]
    } else {
        &[Rule::Comments, Rule::Interpreters]
    };
    for (name, dir, only, except) in &places {
        for rule in rules {
            for line in check(*rule, dir, only, except)? {
                println!("ERROR: rules: {}: {name}/{line}", rule.name());
                clean = false;
            }
        }
    }
    if !clean {
        return Err(Stop::Failed);
    }
    println!("RULES: OK ({} repositories)", places.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn becomes(kind: Kind, before: &str, after: &str) {
        assert_eq!(strip(before, &comments(kind, before)), after);
        assert!(comments(kind, after).is_empty(), "{after:?} still has one");
    }

    #[test]
    fn rust_keeps_no_documentation() {
        becomes(
            Kind::Rust,
            "#![doc = r\"a]\"]\n#[doc(hidden)]\n#[derive(A)]\nb!(#x)\n",
            "#[doc(hidden)]\n#[derive(A)]\nb!(#x)\n",
        );
        becomes(Kind::Rust, "//! a\n// b\n\n/// c\nfn d() {} // e\n", "fn d() {}\n");
        becomes(Kind::Rust, "a(/* b */ c);\n/* d\n e */\nf\n", "a( c);\nf\n");
        becomes(Kind::Rust, "// a\n// SAFETY: b\n// c\nloop {}\n\n// d\n", "loop {}\n\n");
    }

    #[test]
    fn rust_strings_and_characters_are_not_comments() {
        for text in [
            "\"// a\"",
            "r#\"\"// a\"#",
            "br\"\\\" // x".trim_end_matches(" // x"),
            "'\"' + b'/' + '/'",
            "&'a str // b".trim_end_matches(" // b"),
            "\"\\\\\" / 2",
            "'\\'' / '\u{e9}'",
        ] {
            assert!(comments(Kind::Rust, text).is_empty(), "{text}");
        }
        becomes(Kind::Rust, "f::<'a>('\"', x) // b\n", "f::<'a>('\"', x)\n");
        becomes(Kind::Rust, "/* a /* b */ c */d\n", " d\n");
    }

    #[test]
    fn shell_words_quotes_and_documents() {
        becomes(
            Kind::Shell,
            "#!/bin/sh\n# a\nb # c\n# shellcheck disable=SC1\nd\n",
            "#!/bin/sh\nb\nd\n",
        );
        for text in [
            "echo a#b $# ${x#y} ${#z} \"# c\" '# d' \\# $((16#ff))",
            "cat <<'E'\n# a\nE\n",
            "cat <<-E | b\n\t# a\n\tE\n",
            "x=\"$(a '# b')\"",
            "[[ $a == *'#'* ]]",
            "a <<<\"# b\"",
        ] {
            assert!(comments(Kind::Shell, text).is_empty(), "{text}");
        }
        becomes(
            Kind::Shell,
            "x=$(case a in\n  b) c ;; # d\nesac) # e\nf\n",
            "x=$(case a in\n  b) c ;;\nesac)\nf\n",
        );
        becomes(Kind::Shell, "cat <<A; # b\n# c\nA\n# d\n", "cat <<A;\n# c\nA\n");
    }

    #[test]
    fn a_program_or_a_file_inside_a_script_is_read_as_what_it_is() {
        becomes(
            Kind::Shell,
            "awk -v a=b '\n  # c\n  /#/ { print \"# d\" } # e\n' f # g\n",
            "awk -v a=b '\n  /#/ { print \"# d\" }\n' f\n",
        );
        becomes(
            Kind::Shell,
            "x | bash -c '\n  a # b\n  c \"# d\"\n' _ e\n",
            "x | bash -c '\n  a\n  c \"# d\"\n' _ e\n",
        );
        becomes(
            Kind::Shell,
            "cat >\"$a\" <<'E'\n#!/bin/sh\n# b\nc # d\nE\n# e\nf\n",
            "cat >\"$a\" <<'E'\n#!/bin/sh\nc\nE\nf\n",
        );
        becomes(
            Kind::Shell,
            "cat <<E >\"$a/b.toml\"\n# c\nd = \"# e\"\n$(for f in g; do\n  # h\n  i\ndone)\nE\n",
            "cat <<E >\"$a/b.toml\"\nd = \"# e\"\n$(for f in g; do\n  i\ndone)\nE\n",
        );
        becomes(Kind::Shell, "cat >$A <<E\nb\n# c\nE\n", "cat >$A <<E\nb\nE\n");
        for text in [
            "cat >a.md <<E\n# b\nE\n",
            "cat >&2 <<E\n# b\nE\n",
            "cat >a <<'E'\n$(\n# b\nE\n".trim_end_matches("# b\nE\n"),
            "a='b\n# c\n'\n",
            "awk '{ print } # b' c\n",
            "printf '# a\n# b\n'\n",
        ] {
            assert!(comments(Kind::Shell, text).is_empty(), "{text}");
        }
    }

    #[test]
    fn tables_and_workflows() {
        becomes(
            Kind::Toml,
            "# a\n[b] # c\nd = \"#\" # e\nf = '#'\ng = \"\"\"\n# h\n\"\"\"\n",
            "[b]\nd = \"#\"\nf = '#'\ng = \"\"\"\n# h\n\"\"\"\n",
        );
        becomes(
            Kind::Yaml,
            "a: b # c\n# d\ne: \"# f\"\n  - run: |\n      g # h\n      # i\n      j '# k'\nl: m#n\n",
            "a: b\ne: \"# f\"\n  - run: |\n      g\n      j '# k'\nl: m#n\n",
        );
    }

    #[test]
    fn c_interfaces_lists_and_markup() {
        becomes(Kind::Lines, "# a\nb #c\n#d\n", "b #c\n");
        becomes(Kind::Markup, "# a\n<!-- b\nc -->\nd\n", "# a\nd\n");
        becomes(
            Kind::Rust,
            "// a\n/// b\nprotocol c version 1 {} // d\n",
            "protocol c version 1 {}\n",
        );
        becomes(
            Kind::C,
            "#define A \"//\" /* b */\nint c = 1'000; // d\nchar e = '\"'; /* f */ int g;\n",
            "#define A \"//\"\nint c = 1'000;\nchar e = '\"';  int g;\n",
        );
    }

    #[test]
    fn the_interpreter_is_found_by_name_and_by_file() {
        let (say, named) = (|s: &str| s.replace('@', BANNED), |s: &str| mentions(s).len());
        assert_eq!(named(&say("@3 x\nexec /usr/bin/@\n\"@3.12\"")), 3);
        assert_eq!(named(&say("c@ @ic x@y")), 0);
        assert_eq!(named(&say("@_BIN=").to_ascii_uppercase()), 1);
        assert!(is_script("vendor/a/b.py") && is_script("a/__pycache__/b") && !is_script("a/py/b.rs"));
        assert!(theirs("a/vendor/b") && theirs("patches/c") && !theirs("vendored/b"));
    }
}
