use devtools::{Stop, check_deps, check_docs, check_unsafe, landed, pin, rules, sync, workspace::Workspace};
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let name = args.next().unwrap_or_default();
    let args: Vec<String> = args.collect();
    let done = match name.as_str() {
        "check-deps" => check_deps::run(&args),
        "check-docs" => check_docs::run(&args),
        "check-unsafe" => check_unsafe::run(&args),
        "get" => get(&args),
        "landed" => landed::run(&args),
        "pin" => pin::run(&args),
        "rules" => rules::run(&args),
        "sync" => sync::run(&args),
        _ => {
            println!("ERROR: dev: no tool is named {name:?}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(Stop::Failed) => ExitCode::from(1),
        Err(Stop::Told(code)) => ExitCode::from(code),
        Err(Stop::Because(why)) => {
            println!("ERROR: {name}: {why}");
            ExitCode::from(2)
        }
    }
}

fn get(args: &[String]) -> Result<(), Stop> {
    let [what] = args else {
        return devtools::stop("usage: dev get root|repos|<setting>|<repository>");
    };
    let workspace = Workspace::find()?;
    match what.as_str() {
        "root" => println!("{}", workspace.root.display()),
        "repos" => workspace.manifest.repos.iter().for_each(|r| println!("{}", r.name)),
        _ => {
            let commit = workspace.manifest.repo(what).map(|r| r.commit.as_str());
            match commit.or(workspace.manifest.setting(what)) {
                Some(value) => println!("{value}"),
                None => return devtools::stop(format!("the workspace has no {what}")),
            }
        }
    }
    Ok(())
}
