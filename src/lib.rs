pub mod cargo;
pub mod check_deps;
pub mod check_docs;
pub mod check_unsafe;
pub mod files;
pub mod git;
pub mod json;
pub mod landed;
pub mod pin;
pub mod rules;
pub mod sha256;
pub mod sync;
pub mod workspace;

pub enum Stop {
    Failed,
    Told(u8),
    Because(String),
}

impl From<String> for Stop {
    fn from(why: String) -> Stop {
        Stop::Because(why)
    }
}

pub type Done = Result<(), Stop>;

pub fn stop<T>(why: impl Into<String>) -> Result<T, Stop> {
    Err(Stop::Because(why.into()))
}

pub fn groups(args: &[String], flags: &[&str], usage: &str) -> Result<(Vec<String>, Vec<String>), Stop> {
    let (mut given, mut groups) = (Vec::new(), Vec::new());
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let (held, value, known) = match arg.as_str() {
            "--group" => (&mut groups, args.next(), &workspace::GROUPS[..]),
            _ => (&mut given, Some(arg), flags),
        };
        let new = value.filter(|v| known.contains(&v.as_str()) && !held.contains(*v));
        held.push(new.ok_or_else(|| Stop::Because(usage.into()))?.clone());
    }
    Ok((given, groups))
}
