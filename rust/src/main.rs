//! The `prov-pdf` command.

#[cfg(feature = "paper")]
mod trial;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Result<Vec<String>, _> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.into_string())
        .collect();
    let result = match args {
        Err(arg) => Err(format!("an argument is not valid UTF-8: {}", arg.display())),
        Ok(args) if args.first().is_some_and(|a| a == "put") => {
            return ExitCode::from(prov_pdf::put::main(&args[1..]));
        }
        Ok(args) => other(args),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(message) => {
            eprintln!("prov-pdf: {message}");
            ExitCode::from(2)
        }
    }
}

#[cfg(feature = "paper")]
use trial::run as other;

#[cfg(not(feature = "paper"))]
fn other(_: Vec<String>) -> Result<bool, String> {
    Err("usage: prov-pdf put ...   run a build step (prov-pdf put -h)".into())
}
