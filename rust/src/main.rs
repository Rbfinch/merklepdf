//! The `prov-pdf` command.

#[cfg(feature = "paper")]
mod trial;

use std::process::ExitCode;

const USAGE: &str = "\
       prov-pdf put ...                       run one step by hand (see prov-pdf put -h)
       prov-pdf trial ...                     the trial's commands (see rust/TRIAL.md)
";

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
        Ok(args)
            if args
                .first()
                .is_some_and(|a| ["build", "verify", "list"].contains(&&**a)) =>
        {
            return ExitCode::from(prov_pdf::runner::main(&args[0], &args[1..]));
        }
        #[cfg(feature = "paper")]
        Ok(args) if args.first().is_some_and(|a| a == "trial") => trial::run(args[1..].to_vec()),
        Ok(args) => {
            let help = args.first().is_some_and(|a| a == "-h" || a == "--help");
            eprint!("{}\n{USAGE}", prov_pdf::runner::USAGE);
            return ExitCode::from(if help { 0 } else { 2 });
        }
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
