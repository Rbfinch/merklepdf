//! The `prov-pdf` command.

#[cfg(feature = "paper")]
mod trial;

use std::process::ExitCode;

use prov_pdf::put::place;
use prov_pdf::{bibliography, contract, gate, known, manifest, put, references, runner};

const MORE: &str = "
One part at a time, with the options of the script it replaces:

       prov-pdf put ...                       bin/cas-put (see prov-pdf put -h)
       prov-pdf manifest ...                  bin/emit-manifest
       prov-pdf gate ...                      bin/verify-manuscript
       prov-pdf check-data SCHEMA CSV         bin/check-data
       prov-pdf kat ...                       bin/kat
       prov-pdf references [-f] [TSV] [JSON]  bin/fetch-references
       prov-pdf bibliography [TSV] [JSON]     bin/make-bibliography
       prov-pdf crate --no-build [FOLDER]     bin/build-crate
       prov-pdf trial ...                     the trial's commands (see rust/TRIAL.md)
";

fn main() -> ExitCode {
    let args: Result<Vec<String>, _> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.into_string())
        .collect();
    let args = match args {
        Ok(args) => args,
        Err(arg) => {
            eprintln!(
                "prov-pdf: an argument is not valid UTF-8: {}",
                arg.display()
            );
            return ExitCode::from(2);
        }
    };
    let (command, rest) = match args.split_first() {
        Some((command, rest)) => (command.as_str(), rest),
        None => ("", &args[..]),
    };
    let code = match command {
        "put" => put::main(rest),
        "gate" => gate::main(rest),
        "check-data" => contract::main(rest),
        "kat" => known::main(rest),
        "references" => references::main(rest),
        "bibliography" => bibliography::main(rest),
        "manifest" => {
            let (db, cas) = (place("PROV_DB", "provenance.db"), place("PROV_CAS", ".cas"));
            manifest::main(rest, &db, &cas)
        }
        "build" | "verify" | "accept" | "list" | "crate" => runner::main(command, rest),
        #[cfg(feature = "paper")]
        "watch" => prov_pdf::watch::main(rest),
        #[cfg(not(feature = "paper"))]
        "watch" => {
            eprintln!(
                "prov-pdf: this build has no Typst library, which watch needs; \
                 build it without --no-default-features"
            );
            2
        }
        #[cfg(feature = "paper")]
        "trial" => match trial::run(rest.to_vec()) {
            Ok(good) => u8::from(!good),
            Err(message) => {
                eprintln!("prov-pdf: {message}");
                2
            }
        },
        "-h" | "--help" => {
            print!("{}{MORE}", runner::USAGE);
            0
        }
        _ => {
            eprint!("{}{MORE}", runner::USAGE);
            2
        }
    };
    ExitCode::from(code)
}
