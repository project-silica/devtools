pub mod cargo;
pub mod check_deps;
pub mod check_docs;
pub mod check_protocols;
pub mod check_target_purity;
pub mod check_unsafe;
pub mod files;
pub mod git;
pub mod guest;
pub mod guests;
pub mod json;
pub mod landed;
pub mod lines;
pub mod pin;
pub mod rules;
pub mod sha256;
pub mod sync;
pub mod test;
pub mod workspace;

use std::process::ExitCode;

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

pub fn run(name: &str, args: &[String]) -> Option<Done> {
    Some(match name {
        "check-deps" => check_deps::run(args),
        "check-docs" => check_docs::run(args),
        "check-protocols" => check_protocols::run(args),
        "check-target-purity" => check_target_purity::run(args),
        "check-unsafe" => check_unsafe::run(args),
        "get" => workspace::get(args),
        "landed" => landed::run(args),
        "pin" => pin::run(args),
        "rules" => rules::run(args),
        "sync" => sync::run(args),
        "test" => test::run(args),
        _ => return None,
    })
}

pub fn finish(name: &str, done: Option<Done>) -> ExitCode {
    match done {
        Some(Ok(())) => ExitCode::SUCCESS,
        Some(Err(Stop::Failed)) => ExitCode::from(1),
        Some(Err(Stop::Told(code))) => ExitCode::from(code),
        Some(Err(Stop::Because(why))) => {
            println!("ERROR: {name}: {why}");
            ExitCode::from(2)
        }
        None => {
            println!("ERROR: dev: no tool is named {name:?}");
            ExitCode::from(2)
        }
    }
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
        let wrong = || Stop::Because(format!("{:?} is not understood here ({usage})", value.unwrap_or(arg)));
        held.push(new.ok_or_else(wrong)?.clone());
    }
    Ok((given, groups))
}
