use std::collections::BTreeMap;

pub type Held = BTreeMap<String, String>;

const LEAST: usize = 4;
const PROMPT: &str = "silica> ";
const HOLES: &str = "{}, {#}, {#<9}, {#>=9} or {name}";

#[derive(Clone, Debug, PartialEq)]
enum Part {
    Text(String),
    Any,
    Number(u64, u64),
    Word(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub said: String,
    parts: Vec<Part>,
}

fn hole(name: &str) -> Option<Part> {
    let number = |text: &str| text.parse::<u64>().ok();
    match name {
        "" => Some(Part::Any),
        "#" => Some(Part::Number(0, u64::MAX)),
        _ if name.starts_with("#>=") => Some(Part::Number(number(&name[3..])?, u64::MAX)),
        _ if name.starts_with("#<") => Some(Part::Number(0, number(&name[2..])?.checked_sub(1)?)),
        _ => word(name).then(|| Part::Word(name.into())),
    }
}

pub fn word(name: &str) -> bool {
    let inner = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_';
    name.starts_with(|c: char| c.is_ascii_lowercase()) && name.bytes().all(inner)
}

impl Line {
    pub fn read(said: &str) -> Result<Line, String> {
        let (mut parts, mut text, mut rest) = (Vec::new(), String::new(), said);
        while let Some(at) = rest.find(['{', '}']) {
            text += &rest[..at];
            rest = &rest[at..];
            if rest.starts_with("{{") || rest.starts_with("}}") {
                text += &rest[..1];
                rest = &rest[2..];
                continue;
            }
            let (name, after) = rest
                .strip_prefix('{')
                .and_then(|r| r.split_once('}'))
                .ok_or_else(|| format!("{said:?} has a brace alone (a brace itself is written twice)"))?;
            let part = hole(name).ok_or_else(|| format!("{said:?}: {{{name}}} is no hole ({HOLES})"))?;
            if !text.is_empty() {
                parts.push(Part::Text(std::mem::take(&mut text)));
            }
            parts.push(part);
            rest = after;
        }
        text += rest;
        if !text.is_empty() {
            parts.push(Part::Text(text));
        }
        let line = Line {
            said: said.into(),
            parts,
        };
        if said.contains('\n') || line.longest().trim().len() < LEAST {
            return Err(format!(
                "{said:?} fits almost anything: one line, with {LEAST} letters or more between two holes"
            ));
        }
        Ok(line)
    }

    pub fn longest(&self) -> &str {
        let texts = self.parts.iter().filter_map(|part| match part {
            Part::Text(text) => Some(text.as_str()),
            _ => None,
        });
        texts.max_by_key(|t| t.trim().len()).unwrap_or_default()
    }

    pub fn names(&self, name: &str) -> bool {
        self.parts.contains(&Part::Word(name.into()))
    }

    pub fn fits(&self, line: &str, held: &mut Held) -> bool {
        fits(&self.parts, line, held)
    }

    pub fn is(&self, line: &str) -> bool {
        self.fits(line, &mut Held::new())
    }

    pub fn pattern(&self) -> String {
        let mut out = format!("^({PROMPT})*");
        for part in &self.parts {
            match part {
                Part::Text(text) => {
                    for c in text.chars() {
                        match c {
                            '=' => out.push('.'),
                            _ if ".[]()*+?{}|^$\\".contains(c) => out.extend(['\\', c]),
                            _ => out.push(c),
                        }
                    }
                }
                Part::Any => out += ".*",
                Part::Number(..) => out += "[0-9]+",
                Part::Word(_) => out += "[^ ]+",
            }
        }
        out + "$"
    }
}

fn fits(parts: &[Part], line: &str, held: &mut Held) -> bool {
    let Some((first, rest)) = parts.split_first() else {
        return line.is_empty();
    };
    match first {
        Part::Text(text) => line.strip_prefix(text.as_str()).is_some_and(|l| fits(rest, l, held)),
        Part::Any => {
            let mut ends = (0..=line.len()).filter(|at| line.is_char_boundary(*at));
            ends.any(|at| fits(rest, &line[at..], held))
        }
        Part::Number(least, most) => {
            let end = line.find(|c: char| !c.is_ascii_digit()).unwrap_or(line.len());
            let number = line[..end].parse::<u64>();
            number.is_ok_and(|n| (least..=most).contains(&&n)) && fits(rest, &line[end..], held)
        }
        Part::Word(name) => {
            if let Some(known) = held.get(name).cloned() {
                return line.strip_prefix(&known).is_some_and(|l| fits(rest, l, held));
            }
            let end = line.find(' ').unwrap_or(line.len());
            let mut ends = (1..=end).rev().filter(|at| line.is_char_boundary(*at));
            ends.any(|at| {
                held.insert(name.clone(), line[..at].into());
                fits(rest, &line[at..], held) || held.remove(name).is_none()
            })
        }
    }
}

pub fn spoken(raw: &[u8]) -> (Vec<String>, String) {
    let raw = String::from_utf8_lossy(raw).replace(['\r', '\0'], "");
    let said = |mut line: &str| {
        while let Some(rest) = line.strip_prefix(PROMPT) {
            line = rest;
        }
        line.to_string()
    };
    let (whole, last) = raw.rsplit_once('\n').unwrap_or(("", &raw));
    (whole.lines().map(said).collect(), said(last))
}

#[cfg(test)]
mod tests {
    use super::{Held, Line, spoken};

    fn read(said: &str) -> Line {
        Line::read(said).unwrap()
    }

    #[test]
    fn a_line_without_holes_is_itself_and_nothing_more() {
        let line = read("BOOT OK");
        assert!(line.is("BOOT OK"));
        for other in ["BOOT OK ", " BOOT OK", "BOOT", "boot ok", ""] {
            assert!(!line.is(other), "{other:?}");
        }
        assert!(read("devmgr: 00:01.0 (x)").is("devmgr: 00:01.0 (x)"));
        assert!(!read("devmgr: 00:01.0 (x)").is("devmgr: 00:01x0 (x)"));
        assert!(read("key=Key {{ usage: {#} }}").is("key=Key { usage: 4 }"));
    }

    #[test]
    fn a_hole_takes_what_its_kind_is() {
        let any = read("disk{} is up");
        assert!(any.is("disk is up") && any.is("disk 0 of 1 is up") && !any.is("disk is upx"));
        let number = read("disk {#}: {#<50} ms, {#>=640} answers");
        assert!(number.is("disk 7: 49 ms, 640 answers"));
        for other in [
            "7: 50 ms, 640",
            "7: 49 ms, 639",
            "x: 49 ms, 640",
            "7:  ms, 640",
            "-7: 49 ms, 640",
        ] {
            assert!(!number.is(&format!("disk {other} answers")), "{other}");
        }
        assert!(!read("disk {#}").is("disk 99999999999999999999999"));
    }

    #[test]
    fn a_name_is_the_same_text_in_every_line() {
        let mut held = Held::new();
        assert!(read("arrival 1, lines {first} to {last}, x").fits("arrival 1, lines 8 to 12, x", &mut held));
        assert_eq!((held["first"].as_str(), held["last"].as_str()), ("8", "12"));
        assert!(!read("arrival 3, lines {first}").fits("arrival 3, lines 9", &mut held));
        assert!(read("arrival 3, lines {first}").fits("arrival 3, lines 8", &mut held));
        assert!(!read("arrival {a} is {a}").is("arrival 1 is 2"));
        let before = held.clone();
        assert!(!read("arrival {new} ends").fits("arrival 1 begins", &mut held));
        assert_eq!(held, before);
    }

    #[test]
    fn what_no_line_may_be_is_refused_by_name() {
        let refused = |said: &str, why: &str| {
            let error = Line::read(said).unwrap_err();
            assert!(error.contains(why), "{why:?} in {error}");
        };
        refused("disk {0-9} is up", "{0-9} is no hole");
        refused("disk {#<0} is up", "{#<0} is no hole");
        refused("disk {Name} is up", "{Name} is no hole");
        refused("disk { is up", "brace alone");
        refused("disk } is up", "brace alone");
        refused("{}", "fits almost anything");
        refused("{} up {#}", "fits almost anything");
        refused("", "fits almost anything");
        refused("two lines\nof text", "fits almost anything");
    }

    #[test]
    fn the_pattern_for_the_machine_says_the_same() {
        let line = read("devmgr: 00:02.0 a=b {} {#} {name} $x");
        assert_eq!(
            line.pattern(),
            "^(silica> )*devmgr: 00:02\\.0 a.b .* [0-9]+ [^ ]+ \\$x$"
        );
        assert_eq!(line.longest(), "devmgr: 00:02.0 a=b ");
        assert!(line.names("name") && !line.names("other"));
    }

    #[test]
    fn what_a_guest_said_is_read_without_prompts_and_with_its_unfinished_line_apart() {
        let (lines, last) = spoken(b"\0a\r\nsilica> \nsilica> silica> b\r\nsilica> hal");
        assert_eq!(lines, ["a", "", "b"]);
        assert_eq!(last, "hal");
        assert_eq!(spoken(b"one"), (vec![], "one".into()));
        assert_eq!(spoken(b""), (vec![], String::new()));
    }
}
