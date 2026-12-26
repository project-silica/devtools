use crate::lines::{Held, Line, spoken};
use std::env;
use std::fs::{self, File};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

pub const RUNNER: &str = "SILICA_GUEST";
pub const NAME: &str = "SILICA_GUEST_TEST";
pub const ARCH: &str = "SILICA_GUEST_ARCH";
pub const DIR: &str = "SILICA_GUEST_DIR";
pub const LOGS: &str = "SILICA_GUEST_LOGS";
const LOOK: Duration = Duration::from_millis(50);
const RANGE: &str = "/proc/sys/net/ipv4/ip_local_port_range";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Verdict {
    pub guest: String,
    pub held: Held,
    pub bad: Vec<String>,
}

pub fn beside(stem: &Path, end: &str) -> PathBuf {
    PathBuf::from(format!("{}.{end}", stem.display()))
}

impl Verdict {
    pub fn write(&self, stem: &Path) -> Result<(), String> {
        let one_line = |text: &str| text.replace(['\n', '\r'], " ");
        let mut text = format!("guest {}\n", self.guest);
        for (name, value) in &self.held {
            text += &format!("held {name} {}\n", one_line(value));
        }
        for why in &self.bad {
            text += &format!("bad {}\n", one_line(why));
        }
        let (stage, to) = (beside(stem, "judging"), beside(stem, "verdict"));
        let written = fs::write(&stage, text + "judged\n").and_then(|()| fs::rename(&stage, &to));
        written.map_err(|e| format!("cannot write {}: {e}", to.display()))
    }

    pub fn read(stem: &Path) -> Option<Verdict> {
        let text = fs::read_to_string(beside(stem, "verdict")).ok()?;
        let mut verdict = Verdict::default();
        for line in text.strip_suffix("judged\n")?.lines() {
            match line.split_once(' ')? {
                ("guest", name) => verdict.guest = name.into(),
                ("held", held) => {
                    let (name, value) = held.split_once(' ')?;
                    verdict.held.insert(name.into(), value.into());
                }
                ("bad", why) => verdict.bad.push(why.into()),
                _ => return None,
            }
        }
        Some(verdict)
    }
}

pub struct Test {
    runner: PathBuf,
    name: String,
    arch: String,
    dir: PathBuf,
    logs: PathBuf,
    booted: u32,
}

pub struct End {
    pub held: Held,
    pub lines: Vec<String>,
}

pub struct Guest {
    run: Child,
    stem: PathBuf,
    log: PathBuf,
}

fn given(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("{name} is not set: a guest's program is started by dev test --guest"))
}

fn wanted(line: &str) -> Line {
    Line::read(line).unwrap_or_else(|why| panic!("{why}"))
}

impl Test {
    pub fn begin() -> Test {
        Test {
            runner: given(RUNNER).into(),
            name: given(NAME),
            arch: given(ARCH),
            dir: given(DIR).into(),
            logs: given(LOGS).into(),
            booted: 0,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn arch(&self) -> &str {
        &self.arch
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn disk(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.disk"))
    }

    pub fn kept(&self, name: &str) -> PathBuf {
        beside(&self.logs, name)
    }

    pub fn passed(&self, test: &str) {
        println!("TEST {test} PASS");
    }

    pub fn pieces(&self, of: &str) -> PathBuf {
        let made = self.command("guest-pieces").arg(of).stdout(Stdio::piped()).output();
        let made = made.unwrap_or_else(|e| panic!("cannot start {}: {e}", self.runner.display()));
        let said = String::from_utf8_lossy(&made.stdout).trim_end().to_string();
        assert!(made.status.success(), "the pieces of {of} were not built: {said}");
        said.into()
    }

    pub fn boot(&mut self, guest: &str, with: &[(&str, &str)]) -> Guest {
        self.booted += 1;
        let part = format!("{guest}.{}", self.booted);
        let (stem, log) = (self.dir.join(&part), beside(&self.logs, &part));
        let run = File::create(beside(&stem, "run")).and_then(|told| {
            let mut run = self.command("guest-boot");
            run.args([guest, &part])
                .args(with.iter().map(|(k, v)| format!("{k}={v}")));
            run.stdin(Stdio::null()).stderr(told.try_clone()?).stdout(told).spawn()
        });
        let run = run.unwrap_or_else(|e| panic!("cannot boot {guest}: {e}"));
        Guest {
            run,
            stem,
            log: beside(&log, "log"),
        }
    }

    fn command(&self, tool: &str) -> Command {
        let mut command = Command::new("setpriv");
        command.args(["--pdeathsig", "TERM"]).arg(&self.runner).arg(tool);
        command
    }
}

impl Guest {
    pub fn lines(&self) -> Vec<String> {
        spoken(&fs::read(&self.log).unwrap_or_default()).0
    }

    pub fn until(&mut self, line: &str) -> Held {
        let wanted = wanted(line);
        let mut seen = 0;
        loop {
            let over = !matches!(self.run.try_wait(), Ok(None));
            let lines = self.lines();
            for said in lines.iter().skip(seen) {
                let mut held = Held::new();
                if wanted.fits(said, &mut held) {
                    return held;
                }
            }
            seen = lines.len();
            let why = || Verdict::read(&self.stem).map(|v| v.bad.join("; ")).unwrap_or_default();
            assert!(!over, "the guest ended and never said: {line} ({})", why());
            thread::sleep(LOOK);
        }
    }

    pub fn stop(&mut self) {
        let told = beside(&self.stem, "stop");
        File::create(&told).unwrap_or_else(|e| panic!("cannot write {}: {e}", told.display()));
    }

    pub fn ended(mut self) -> End {
        let _ = self.run.wait();
        let verdict = Verdict::read(&self.stem);
        let verdict = verdict.unwrap_or_else(|| {
            let told = fs::read_to_string(beside(&self.stem, "run")).unwrap_or_default();
            panic!("the guest was not judged: {}", told.trim_end())
        });
        assert!(verdict.bad.is_empty(), "{}: {}", verdict.guest, verdict.bad.join("; "));
        End {
            held: verdict.held,
            lines: self.lines(),
        }
    }
}

impl End {
    pub fn last(&self, line: &str) -> Held {
        let wanted = wanted(line);
        let held = self.lines.iter().rev().find_map(|said| {
            let mut held = Held::new();
            wanted.fits(said, &mut held).then_some(held)
        });
        held.unwrap_or_else(|| panic!("the guest never said: {line}"))
    }
}

impl Drop for Guest {
    fn drop(&mut self) {
        let _ = self.run.kill();
        let _ = self.run.wait();
    }
}

pub fn port() -> u16 {
    let range = fs::read_to_string(RANGE).unwrap_or_default();
    let low = range.split_whitespace().next().and_then(|n| n.parse().ok());
    let low: u16 = low.filter(|n| *n > 11_000).unwrap_or(32_768);
    let mut at = 10_000 + (std::process::id() % u32::from(low - 10_000)) as u16;
    for _ in 10_000..low {
        at = if at + 1 < low { at + 1 } else { 10_000 };
        if TcpListener::bind(("127.0.0.1", at)).is_ok() {
            return at;
        }
    }
    panic!("no free port below {low}")
}

#[cfg(test)]
mod tests {
    use super::{Held, Verdict, beside, port};
    use crate::files::Scratch;
    use std::fs;
    use std::net::TcpListener;

    #[test]
    fn a_verdict_is_read_as_it_was_written_and_never_by_half() {
        let scratch = Scratch::new(&std::env::temp_dir(), "verdict").unwrap();
        let stem = scratch.0.join("cut.1");
        assert_eq!(Verdict::read(&stem), None);
        let verdict = Verdict {
            guest: "cut".into(),
            held: Held::from([("key".into(), "a b=c".into())]),
            bad: vec!["one\ntwo".into(), "three".into()],
        };
        verdict.write(&stem).unwrap();
        let read = Verdict::read(&stem).unwrap();
        assert_eq!((read.guest.as_str(), read.held["key"].as_str()), ("cut", "a b=c"));
        assert_eq!(read.bad, ["one two", "three"]);
        let whole = fs::read_to_string(beside(&stem, "verdict")).unwrap();
        fs::write(beside(&stem, "verdict"), &whole[..whole.len() - 7]).unwrap();
        assert_eq!(Verdict::read(&stem), None);
        fs::write(beside(&stem, "verdict"), "guest cut\nworse x\njudged\n").unwrap();
        assert_eq!(Verdict::read(&stem), None);
    }

    #[test]
    fn a_port_that_is_taken_is_not_given() {
        let one = port();
        let _held = TcpListener::bind(("127.0.0.1", one)).unwrap();
        assert_ne!(port(), one);
    }
}
