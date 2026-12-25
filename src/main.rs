use devtools::{Stop, check_deps, check_docs, check_target_purity, landed, pin, sync};
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let name = args.next().unwrap_or_default();
    let args: Vec<String> = args.collect();
    let done = match name.as_str() {
        "check-deps" => check_deps::run(&args),
        "check-docs" => check_docs::run(&args),
        "check-target-purity" => check_target_purity::run(&args),
        "landed" => landed::run(&args),
        "pin" => pin::run(&args),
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
