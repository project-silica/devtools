use crate::cargo::metadata;
use crate::files::walk;
use crate::git::quiet;
use crate::json::Json;
use crate::lines::{Line, word};
use crate::workspace::plain_name;
use std::fs;
use std::path::{Path, PathBuf};

pub const ARCHES: [&str; 3] = ["amd64", "aarch64", "riscv64"];
pub const INIT: &str = "init";
const MANUAL: &str = "devtools/README.md tells them all";
const OURS: &str = "silica";
const GUEST: &str = "guest";
const READ: [&str; 8] = [
    GUEST,
    "service",
    "checks",
    "drivers",
    "config",
    "dma",
    "targets",
    "test-also-for",
];
const TOLD_WORDS: [&str; 2] = ["kernel", "boot-uefi"];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Flag,
    Number,
    Text,
    Texts,
    Named,
    Pairs,
    Says,
    Tests,
    Tables,
}

#[derive(Clone, Copy, PartialEq)]
enum Of {
    Test,
    Guest,
}

const KEYS: [(&str, Kind, Of); 33] = [
    ("each", Kind::Tables, Of::Test),
    ("program", Kind::Text, Of::Test),
    ("boot", Kind::Tables, Of::Test),
    ("arch", Kind::Texts, Of::Test),
    ("nightly", Kind::Flag, Of::Test),
    ("alone", Kind::Flag, Of::Test),
    ("also_for", Kind::Texts, Of::Test),
    ("needs_host", Kind::Texts, Of::Test),
    ("root", Kind::Text, Of::Guest),
    ("checks", Kind::Texts, Of::Guest),
    ("words", Kind::Texts, Of::Guest),
    ("machine", Kind::Texts, Of::Guest),
    ("disks", Kind::Named, Of::Guest),
    ("files", Kind::Named, Of::Guest),
    ("drivers", Kind::Texts, Of::Guest),
    ("services", Kind::Texts, Of::Guest),
    ("packages", Kind::Named, Of::Guest),
    ("image", Kind::Texts, Of::Guest),
    ("profile", Kind::Text, Of::Guest),
    ("epoch", Kind::Number, Of::Guest),
    ("unattended", Kind::Flag, Of::Guest),
    ("tests", Kind::Tests, Of::Guest),
    ("lines", Kind::Says, Of::Guest),
    ("order", Kind::Says, Of::Guest),
    ("alarms", Kind::Says, Of::Guest),
    ("never", Kind::Texts, Of::Guest),
    ("until", Kind::Text, Of::Guest),
    ("ends", Kind::Text, Of::Guest),
    ("on", Kind::Pairs, Of::Guest),
    ("type", Kind::Pairs, Of::Guest),
    ("port_type", Kind::Pairs, Of::Guest),
    ("timeout", Kind::Number, Of::Guest),
    ("smp", Kind::Number, Of::Guest),
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Service {
    pub start: String,
    pub provides: String,
    pub with: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Package {
    pub repo: String,
    pub name: String,
    pub dir: PathBuf,
    pub place: String,
    pub programs: Vec<String>,
    pub examples: Vec<String>,
    pub uses: Vec<PathBuf>,
    pub tests_use: Vec<PathBuf>,
    pub bundle: bool,
    pub service: Option<Service>,
    pub checks: Vec<String>,
    pub guests: Vec<(String, Json)>,
    pub unread: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tests {
    Named(Vec<String>),
    Announced(Line),
}

impl Default for Tests {
    fn default() -> Tests {
        Tests::Named(Vec::new())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Say {
    pub line: Line,
    pub least: usize,
    pub most: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Ends {
    #[default]
    InOrder,
    Until(Line),
    Refused,
    ShutDown,
    Stopped,
    StillRunning,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Image,
    Empty(u64),
    Data(u64),
    Partitions(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Disk {
    pub name: String,
    pub content: Content,
    pub zeros: Vec<(u64, u64)>,
    pub in_memory: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Boot {
    pub name: String,
    pub root: String,
    pub checks: Vec<String>,
    pub words: Vec<String>,
    pub machine: Vec<String>,
    pub smp: u64,
    pub timeout: u64,
    pub disks: Vec<Disk>,
    pub files: Vec<(String, String)>,
    pub drivers: Vec<String>,
    pub services: Vec<String>,
    pub packages: Vec<(String, String)>,
    pub image: Vec<String>,
    pub profile: String,
    pub epoch: u64,
    pub unattended: bool,
    pub tests: Tests,
    pub lines: Vec<Say>,
    pub order: Vec<Say>,
    pub alarms: Vec<Say>,
    pub never: Vec<Line>,
    pub ends: Ends,
    pub on: Vec<(Line, String)>,
    pub typed: Vec<(Line, String)>,
    pub port_typed: Vec<(Line, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Test {
    pub name: String,
    pub repo: String,
    pub package: String,
    pub dir: PathBuf,
    pub program: Option<String>,
    pub tests: Vec<String>,
    pub disks: Vec<Disk>,
    pub boots: Vec<Boot>,
    pub arch: Vec<String>,
    pub nightly: bool,
    pub alone: bool,
    pub also_for: Vec<String>,
    pub needs_host: Vec<String>,
}

fn words(json: &Json) -> Vec<String> {
    let text = |j: &Json| match j {
        Json::Text(text) => Some(text.clone()),
        _ => None,
    };
    match json {
        Json::List(all) => all.iter().filter_map(text).collect(),
        _ => Vec::new(),
    }
}

fn texts(json: &Json, key: &str) -> Vec<String> {
    json.get(key).map(words).unwrap_or_default()
}

fn whole(json: &Json) -> Option<u64> {
    match json {
        Json::Number(n) if *n >= 0.0 && n.fract() == 0.0 && *n < 9e15 => Some(*n as u64),
        _ => None,
    }
}

fn table(json: Option<&Json>) -> &[(String, Json)] {
    match json {
        Some(Json::Map(all)) => all,
        _ => &[],
    }
}

fn named(json: &Json, key: &str) -> Vec<(String, String)> {
    let text = |(name, value): &(String, Json)| match value {
        Json::Text(text) => Some((name.clone(), text.clone())),
        _ => None,
    };
    table(json.get(key)).iter().filter_map(text).collect()
}

impl Kind {
    fn wants(self) -> &'static str {
        match self {
            Kind::Flag => "true or false",
            Kind::Number => "a whole number",
            Kind::Text => "a text",
            Kind::Texts => "a list of texts",
            Kind::Named => "a table of texts",
            Kind::Pairs => "a list of [line, answer]",
            Kind::Says => "a list of lines, each a text or { line = .., times = .. }",
            Kind::Tests => "a list of names, or the line that announces how many ({tests})",
            Kind::Tables => "one table for each name",
        }
    }

    fn is(self, json: &Json) -> bool {
        let text = |j: &Json| matches!(j, Json::Text(_));
        let all = |each: &dyn Fn(&Json) -> bool| matches!(json, Json::List(all) if all.iter().all(each));
        let named = |each: &dyn Fn(&Json) -> bool| matches!(json, Json::Map(all) if all.iter().all(|(_, j)| each(j)));
        let pair = |j: &Json| matches!(j, Json::List(two) if two.len() == 2 && two.iter().all(text));
        let say = |j: &Json| match j {
            Json::Map(all) => all.len() == 2 && j.text("line").is_some() && j.get("times").and_then(times).is_some(),
            _ => text(j),
        };
        match self {
            Kind::Flag => matches!(json, Json::Bool(_)),
            Kind::Number => whole(json).is_some(),
            Kind::Text => text(json),
            Kind::Texts => all(&text),
            Kind::Named => named(&text),
            Kind::Pairs => all(&pair),
            Kind::Says => all(&say),
            Kind::Tests => text(json) || all(&text),
            Kind::Tables => named(&|j| matches!(j, Json::Map(_))),
        }
    }
}

fn times(json: &Json) -> Option<(usize, usize)> {
    if let Some(n) = whole(json) {
        return Some((n as usize, n as usize));
    }
    let Json::Text(text) = json else { return None };
    let (least, most) = text.split_once("..")?;
    let end = |t: &str, open| if t.is_empty() { Some(open) } else { t.parse().ok() };
    Some((end(least, 0)?, end(most, usize::MAX)?)).filter(|(least, most)| least <= most)
}

fn shape(json: &Json, at: &str, inside: Option<&str>, faults: &mut Vec<String>) {
    let Json::Map(all) = json else {
        return faults.push(format!("{at}: a guest test is a table"));
    };
    for (key, value) in all {
        let known = KEYS.iter().find(|(k, ..)| k == key);
        let Some((_, kind, of)) = known else {
            faults.push(format!("{at}: no key is named {key:?} ({MANUAL})"));
            continue;
        };
        if *of == Of::Test && (inside == Some("boot") || inside.is_some() && key == "each") {
            faults.push(format!("{at}: {key} belongs to the whole test"));
        } else if !kind.is(value) {
            faults.push(format!("{at}: {key} wants {}", kind.wants()));
        } else if *kind == Kind::Tables {
            for (name, one) in table(Some(value)) {
                shape(one, &format!("{at}.{key}.{name}"), Some(key), faults);
            }
        }
    }
}

fn over(base: &Json, more: &Json) -> Json {
    match (base, more) {
        (Json::Map(old), Json::Map(new)) => {
            let mut all = old.clone();
            for (key, value) in new {
                match all.iter_mut().find(|(k, _)| k == key) {
                    Some((_, held)) => *held = over(held, value),
                    None => all.push((key.clone(), value.clone())),
                }
            }
            Json::Map(all)
        }
        (Json::List(old), Json::List(new)) => Json::List([&old[..], &new[..]].concat()),
        _ => more.clone(),
    }
}

fn without(json: &Json, keys: &[&str]) -> Json {
    let kept = table(Some(json)).iter().filter(|(k, _)| !keys.contains(&k.as_str()));
    Json::Map(kept.cloned().collect())
}

fn for_each(json: &Json, name: &str) -> Json {
    match json {
        Json::Text(text) => Json::Text(text.replace("{each}", name)),
        Json::List(all) => Json::List(all.iter().map(|j| for_each(j, name)).collect()),
        Json::Map(all) => Json::Map(all.iter().map(|(k, j)| (k.clone(), for_each(j, name))).collect()),
        other => other.clone(),
    }
}

pub fn fill(text: &str, value: &dyn Fn(&str) -> Option<String>) -> Result<String, String> {
    let (mut out, mut rest) = (String::new(), text);
    while let Some(at) = rest.find('{') {
        out += &rest[..at];
        rest = &rest[at..];
        match rest[1..].split_once('}').filter(|(name, _)| word(name)) {
            Some((name, after)) => {
                out += &value(name).ok_or_else(|| format!("{text:?}: nothing here is named {{{name}}}"))?;
                rest = after;
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    Ok(out + rest)
}

impl Disk {
    fn read(name: &str, said: &str) -> Result<Disk, String> {
        let wrong = || {
            format!(
                "the disk {name} is {said:?}, and a disk is \"image\", \"empty MIB\", \"data MIB\" or \
                 \"partitions COUNT\", then perhaps \", COUNT zeros at BYTE\" and \", in memory\""
            )
        };
        let mut parts = said.split(", ");
        let number = |text: &str| text.parse::<u64>().ok().filter(|n| *n > 0);
        let content = match parts.next().unwrap_or_default().split_once(' ') {
            None if said.starts_with("image") => Content::Image,
            Some(("empty", n)) => Content::Empty(number(n).ok_or_else(wrong)?),
            Some(("data", n)) => Content::Data(number(n).ok_or_else(wrong)?),
            Some(("partitions", n)) => Content::Partitions(number(n).ok_or_else(wrong)?),
            _ => return Err(wrong()),
        };
        let mut disk = Disk {
            name: name.into(),
            content,
            zeros: Vec::new(),
            in_memory: false,
        };
        for part in parts {
            match part.split_once(" zeros at ") {
                None if part == "in memory" => disk.in_memory = true,
                None => return Err(wrong()),
                Some((count, at)) => {
                    let at = at.parse().map_err(|_| wrong())?;
                    disk.zeros.push((number(count).ok_or_else(wrong)?, at));
                }
            }
        }
        Ok(disk)
    }

    fn all(json: &Json) -> Result<Vec<Disk>, String> {
        let one = |(name, said): &(String, String)| {
            if !word(name) || ["image", "dir", "crate"].contains(&name.as_str()) {
                return Err(format!("{name:?} cannot be a disk's name"));
            }
            Disk::read(name, said)
        };
        named(json, "disks").iter().map(one).collect()
    }
}

impl Tests {
    fn read(json: &Json) -> Result<Tests, String> {
        match json.get("tests") {
            Some(Json::Text(said)) => {
                let line = Line::read(said)?;
                let counted = line.names("tests").then_some(Tests::Announced(line));
                counted.ok_or_else(|| format!("{said:?} announces no count: it needs the hole {{tests}}"))
            }
            all => {
                let names = all.map(words).unwrap_or_default();
                for (n, name) in names.iter().enumerate() {
                    if name.is_empty() || name.contains(char::is_whitespace) {
                        return Err(format!("{name:?} cannot be a test's name"));
                    }
                    if names[..n].contains(name) {
                        return Err(format!("tests names {name} twice"));
                    }
                }
                Ok(Tests::Named(names))
            }
        }
    }
}

fn says(json: &Json, key: &str) -> Result<Vec<Say>, String> {
    let one = |j: &Json| {
        let (said, (least, most)) = match j {
            Json::Text(said) => (said.as_str(), (1, 1)),
            _ => {
                let times = j.get("times").and_then(times).unwrap_or_default();
                (j.text("line").unwrap_or_default(), times)
            }
        };
        let line = Line::read(said)?;
        Ok(Say { line, least, most })
    };
    json.list(key).iter().map(one).collect()
}

fn pairs(json: &Json, key: &str) -> Result<Vec<(Line, String)>, String> {
    let one = |j: &Json| match &words(j)[..] {
        [line, answer] => Ok((Line::read(line)?, answer.clone())),
        _ => Err(format!("{key} wants {}", Kind::Pairs.wants())),
    };
    json.list(key).iter().map(one).collect()
}

fn ends(json: &Json) -> Result<Ends, String> {
    match (json.text("until"), json.text("ends")) {
        (Some(_), Some(_)) => Err("until is an ending of its own: ends cannot be given beside it".into()),
        (Some(line), None) => Line::read(line).map(Ends::Until),
        (None, None | Some("in order")) => Ok(Ends::InOrder),
        (None, Some("refused")) => Ok(Ends::Refused),
        (None, Some("shut down")) => Ok(Ends::ShutDown),
        (None, Some("stopped")) => Ok(Ends::Stopped),
        (None, Some("still running")) => Ok(Ends::StillRunning),
        (None, Some(other)) => Err(format!(
            "ends is {other:?}, and a guest ends \"in order\", \"refused\", \"shut down\", \"stopped\" or \
             \"still running\""
        )),
    }
}

impl Boot {
    fn read(name: &str, json: &Json, disks: &[Disk], alone: bool, all: &[Package]) -> Result<Boot, String> {
        let lines = |key| texts(json, key).iter().map(|l| Line::read(l)).collect::<Result<_, _>>();
        let number = |key, usual| json.get(key).and_then(whole).unwrap_or(usual);
        let text = |key| json.text(key).unwrap_or_default().to_string();
        let boot = Boot {
            name: name.into(),
            root: json.text("root").unwrap_or(INIT).into(),
            checks: texts(json, "checks"),
            words: texts(json, "words"),
            machine: texts(json, "machine"),
            smp: number("smp", 2),
            timeout: number("timeout", 60),
            disks: Disk::all(json)?,
            files: named(json, "files"),
            drivers: texts(json, "drivers"),
            services: texts(json, "services"),
            packages: named(json, "packages"),
            image: texts(json, "image"),
            profile: text("profile"),
            epoch: number("epoch", 0),
            unattended: json.get("unattended") == Some(&Json::Bool(true)),
            tests: Tests::read(json)?,
            lines: says(json, "lines")?,
            order: says(json, "order")?,
            alarms: says(json, "alarms")?,
            never: lines("never")?,
            ends: ends(json)?,
            on: pairs(json, "on")?,
            typed: pairs(json, "type")?,
            port_typed: pairs(json, "port_type")?,
        };
        boot.fault(disks, alone, all).map_or(Ok(boot), Err)
    }

    fn fault(&self, disks: &[Disk], alone: bool, all: &[Package]) -> Option<String> {
        let mut says = self.lines.iter().chain(&self.order).chain(&self.alarms);
        let nothing = says.all(|say| say.least == 0);
        if nothing && self.tests == Tests::Named(Vec::new()) && !matches!(self.ends, Ends::Until(_)) {
            return Some("looks for nothing: name the tests, lines or alarms the guest must say".into());
        }
        if self.smp == 0 || self.timeout == 0 {
            return Some("smp and timeout are at least 1".into());
        }
        let program = |name: &str| all.iter().any(|p| p.programs.iter().any(|b| b == name));
        if !program(&self.root) {
            return Some(format!("no program is named {} (root)", self.root));
        }
        if self.root != INIT && self.ends == Ends::ShutDown {
            return Some(format!(
                "only {INIT} shuts a machine down, and the root task is {}",
                self.root
            ));
        }
        if self.root != INIT && !self.checks.is_empty() {
            return Some(format!(
                "checks are started by {INIT}, and the root task is {}",
                self.root
            ));
        }
        let started = |check: &str| {
            let own = format!("start=check:{check}");
            let own = self.services.iter().any(|line| line.split(' ').any(|word| word == own));
            own || all.iter().any(|p| p.checks.iter().any(|c| c == check))
        };
        if let Some(check) = self.checks.iter().find(|c| !started(c)) {
            return Some(format!("no service starts at check:{check} (checks)"));
        }
        let lost = |line: &&String| !program(line.rsplit(' ').next().unwrap_or_default());
        if let Some(line) = self.drivers.iter().find(lost) {
            return Some(format!("{line:?} ends with no program's name (drivers)"));
        }
        let known = |name: &str| {
            let disk = disks.iter().chain(&self.disks).any(|d| d.name == name);
            (disk || ["image", "dir", "crate"].contains(&name)).then(String::new)
        };
        let texts = self.machine.iter().chain(&self.words).chain(&self.image);
        let texts = texts.chain(self.files.iter().chain(&self.packages).map(|(_, path)| path));
        let mut texts = texts.chain(self.on.iter().map(|(_, answer)| answer));
        alone.then(|| texts.find_map(|t| fill(t, &known).err()))?
    }
}

impl Test {
    fn read(name: &str, json: &Json, package: &Package, all: &[Package]) -> Result<Test, String> {
        if !plain_name(name) {
            return Err("a test's name is of small letters, digits, dots, dashes and underscores".into());
        }
        let program = json.text("program").map(String::from);
        let disks = Disk::all(json)?;
        let shared = without(json, &["program", "boot", "tests", "disks"]);
        let boots = table(json.get("boot"));
        let (tests, boots) = match &program {
            None if !boots.is_empty() => return Err("boot is for a test with a program".into()),
            None => {
                let own = without(json, &["disks"]);
                (Vec::new(), vec![Boot::read("", &own, &disks, true, all)?])
            }
            Some(program) => {
                if !package.examples.contains(program) {
                    let (place, name) = (&package.place, &package.name);
                    return Err(format!(
                        "the program {program} is missing: {name} has no {place}/examples/{program}.rs"
                    ));
                }
                let twin =
                    |p: &&Package| p.repo == package.repo && p.dir != package.dir && p.examples.contains(program);
                if let Some(twin) = all.iter().find(twin) {
                    return Err(format!(
                        "{} has a program {program} too, and cargo builds both at one place: rename one",
                        twin.name
                    ));
                }
                if boots.is_empty() {
                    return Err("a program boots something: declare each guest as boot.NAME".into());
                }
                let Tests::Named(tests) = Tests::read(json)? else {
                    return Err("a program's tests are named one by one".into());
                };
                if tests.is_empty() {
                    return Err("looks for nothing: name the tests its program must pass".into());
                }
                let mut read = Vec::new();
                for (boot, own) in boots {
                    if !plain_name(boot) {
                        return Err(format!("{boot:?} cannot be a guest's name"));
                    }
                    let guest = Boot::read(boot, &over(&shared, own), &disks, false, all);
                    read.push(guest.map_err(|why| format!("boot.{boot}: {why}"))?);
                }
                (tests, read)
            }
        };
        let arch = Some(texts(json, "arch")).filter(|a| !a.is_empty());
        let arch = arch.unwrap_or_else(|| vec![ARCHES[0].into()]);
        if let Some(other) = arch.iter().find(|a| !ARCHES.contains(&a.as_str())) {
            return Err(format!("no machine is named {other} (arch: {})", ARCHES.join(", ")));
        }
        let also_for = texts(json, "also_for");
        if let Some(lost) = also_for.iter().find(|n| !all.iter().any(|p| p.name == **n)) {
            return Err(format!("no crate is named {lost} (also_for)"));
        }
        let flag = |key| json.get(key) == Some(&Json::Bool(true));
        Ok(Test {
            name: name.into(),
            repo: package.repo.clone(),
            package: package.name.clone(),
            dir: package.dir.clone(),
            program,
            tests,
            disks,
            boots,
            arch,
            nightly: flag("nightly"),
            alone: flag("alone"),
            also_for,
            needs_host: texts(json, "needs_host"),
        })
    }
}

fn kinds(target: &Json, kind: &str) -> bool {
    words(target.get("kind").unwrap_or(&Json::Null))
        .iter()
        .any(|k| k == kind)
}

impl Package {
    fn read(repo: &str, top: &Path, json: &Json) -> Option<Package> {
        let manifest = Path::new(json.text("manifest_path")?);
        let dir = manifest.parent()?.to_path_buf();
        let inside = dir.strip_prefix(top).unwrap_or(&dir).display().to_string();
        let targets = |kind: &str| -> Vec<String> {
            let of = json.list("targets").iter().filter(|t| kinds(t, kind));
            of.filter_map(|t| t.text("name").map(String::from)).collect()
        };
        let uses = |built: bool| {
            let of = json.list("dependencies").iter();
            let of = of.filter(move |d| (d.text("kind") != Some("dev")) == built);
            of.filter_map(|d| d.text("path").map(PathBuf::from)).collect()
        };
        let ours = json.get("metadata").and_then(|m| m.get(OURS));
        let other = table(json.get("metadata")).iter();
        let other = other.filter(|(key, held)| key != OURS && held.get(GUEST).is_some());
        let unread = table(ours).iter().filter(|(key, _)| !READ.contains(&key.as_str()));
        let unread = unread.chain(other).map(|(key, _)| key.clone()).collect();
        let service = ours.and_then(|s| s.get("service")).map(|s| Service {
            start: s.text("start").unwrap_or_default().into(),
            provides: s.text("provides").unwrap_or_default().into(),
            with: ["needs", "owners", "controls", "files"]
                .iter()
                .flat_map(|key| texts(s, key))
                .filter_map(|w| w.split(':').next().map(String::from))
                .collect(),
        });
        let mut checks = ours.map(|s| texts(s, "checks")).unwrap_or_default();
        let behind = service.as_ref().and_then(|s| s.start.strip_prefix("check:"));
        checks.extend(behind.map(String::from));
        Some(Package {
            repo: repo.into(),
            name: json.text("name")?.into(),
            place: if inside.is_empty() {
                repo.into()
            } else {
                format!("{repo}/{inside}")
            },
            programs: targets("bin"),
            examples: targets("example"),
            uses: uses(true),
            tests_use: uses(false),
            bundle: dir.join("silica-app.toml").is_file(),
            service,
            checks,
            guests: table(ours.and_then(|s| s.get(GUEST))).to_vec(),
            unread,
            dir,
        })
    }

    pub fn all(repo: &str, dir: &Path) -> Result<Vec<Package>, String> {
        let manifest = dir.join("Cargo.toml");
        let read = metadata(dir, &manifest).ok_or_else(|| format!("cargo cannot read {}", manifest.display()))?;
        let packages = read.list("packages").iter();
        let packages: Option<Vec<Package>> = packages.map(|p| Package::read(repo, dir, p)).collect();
        packages.ok_or_else(|| format!("cargo's answer for {} is not understood", manifest.display()))
    }

    pub fn declares(&self) -> bool {
        !self.guests.is_empty()
    }
}

pub fn declared(all: &[Package]) -> Result<Vec<Test>, Vec<String>> {
    let (mut tests, mut faults): (Vec<Test>, _) = (Vec::new(), Vec::new());
    for package in all {
        let manifest = format!("{}/Cargo.toml", package.place);
        let unread = package.unread.iter();
        faults.extend(unread.map(|key| format!("{manifest}: nothing reads {key:?} of a crate's metadata ({MANUAL})")));
        for (name, json) in &package.guests {
            let at = format!("{manifest}: {name}");
            let before = faults.len();
            shape(json, &at, None, &mut faults);
            if faults.len() > before {
                continue;
            }
            let shared = without(json, &["each"]);
            let each = match json.get("each") {
                None => vec![(name, shared)],
                Some(each) => {
                    let each = table(Some(each)).iter();
                    each.map(|(n, own)| (n, for_each(&over(&shared, own), n))).collect()
                }
            };
            if each.is_empty() {
                faults.push(format!("{at}: each names no test"));
            }
            for (name, json) in each {
                let at = format!("{manifest}: {name}");
                match Test::read(name, &json, package, all) {
                    Err(why) => faults.push(format!("{at}: {why}")),
                    Ok(test) => match tests.iter().find(|t| t.name == test.name) {
                        Some(first) => faults.push(format!("{at}: {} declares a test of this name too", first.package)),
                        None => tests.push(test),
                    },
                }
            }
        }
    }
    if faults.is_empty() { Ok(tests) } else { Err(faults) }
}

pub fn unread(repo: &str, dir: &Path, all: &[Package]) -> Vec<String> {
    let table = format!("metadata.{OURS}.{GUEST}");
    let told = quiet(dir, &["grep", "--untracked", "-lF", &table, "--", "*Cargo.toml"]);
    let told = told.unwrap_or_default();
    let known = |file: &&str| !all.iter().any(|p| p.dir.join("Cargo.toml") == dir.join(file));
    let says =
        |file| format!("{repo}/{file} declares a guest test, and is no crate of {repo}'s workspace: nothing reads it");
    told.lines().filter(known).map(says).collect()
}

fn written(dir: &Path, text: &[String; 2]) -> bool {
    let mut found = false;
    walk(dir, &|name| name != "target", &mut |file| {
        let rust = !found && file.extension().is_some_and(|e| e == "rs");
        found |= rust && fs::read_to_string(file).is_ok_and(|source| text.iter().any(|t| source.contains(t)));
    });
    found
}

fn unheard(word: &str, boot: &Boot, all: &[Package]) -> Option<String> {
    let key = word.split('=').next().unwrap_or(word);
    let (whose, key) = key
        .split_once('.')
        .map_or((None, key), |(whose, key)| (Some(whose), key));
    let mut added = boot.services.iter().filter_map(|line| line.split(' ').next());
    if whose.is_some_and(|w| added.any(|name| name == w)) {
        return None;
    }
    let of = |p: &&Package| match whose {
        Some(whose) => p.name == whose || p.programs.iter().any(|b| b == whose),
        None => p.programs.contains(&boot.root) || TOLD_WORDS.contains(&p.name.as_str()),
    };
    let mut open: Vec<&Package> = all.iter().filter(of).collect();
    if open.is_empty() {
        return Some(format!("no program is named {} (words)", whose.unwrap_or_default()));
    }
    let (text, mut seen) = ([format!("\"{key}\""), format!("\"{key}=")], Vec::new());
    while let Some(package) = open.pop() {
        if seen.contains(&&package.dir) {
            continue;
        }
        if written(&package.dir, &text) {
            return None;
        }
        seen.push(&package.dir);
        open.extend(all.iter().filter(|p| package.uses.contains(&p.dir)));
    }
    Some(match whose {
        Some(whose) => format!("{whose} reads no word {key:?} (words)"),
        None => format!("nothing reads the word {key:?} (words)"),
    })
}

pub fn unheard_words(tests: &[Test], all: &[Package]) -> Vec<String> {
    let mut faults = Vec::new();
    for test in tests {
        let place = all.iter().find(|p| p.dir == test.dir).map_or("", |p| &p.place);
        for boot in &test.boots {
            let lost = boot.words.iter().filter_map(|word| unheard(word, boot, all));
            faults.extend(lost.map(|why| format!("{place}/Cargo.toml: {}: {why}", test.name)));
        }
    }
    faults
}

#[cfg(test)]
mod tests;
