//! The `mpdf` command.

use std::process::ExitCode;

use merklepdf::put::place;
use merklepdf::{
    bibliography, contract, gate, init, known, manifest, put, references, reproduce, runner, sign,
};

const MORE: &str = "
One part at a time:

       mpdf put ...                       run and record one step (see mpdf put -h)
       mpdf manifest ...                  write build/provenance.json
       mpdf gate ...                      check the paper, and build nothing
       mpdf check-data SCHEMA CSV         check a dataset against its contract
       mpdf kat ...                       run the known-answer tests
       mpdf references [-f] [TSV] [JSON]  ask the DOI registry about the references
       mpdf bibliography [TSV] [JSON]     print the bibliography made from them
       mpdf crate --no-build [FOLDER]     package what is built as an RO-Crate
";

fn main() -> ExitCode {
    let args: Result<Vec<String>, _> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.into_string())
        .collect();
    let args = match args {
        Ok(args) => args,
        Err(arg) => {
            eprintln!("mpdf: an argument is not valid UTF-8: {}", arg.display());
            return ExitCode::from(2);
        }
    };
    let (command, rest) = match args.split_first() {
        Some((command, rest)) => (command.as_str(), rest),
        None => ("", &args[..]),
    };
    match command {
        "init" => return ExitCode::from(init::main(rest)),
        "-V" | "--version" => {
            println!("{}", version());
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    if let Some(message) = former_name() {
        eprintln!("mpdf: {message}");
        return ExitCode::from(2);
    }
    let code = match command {
        "put" => put::main(rest),
        "gate" => gate::main(rest),
        "check-data" => contract::main(rest),
        "kat" => known::main(rest),
        "references" => references::main(rest),
        "sign" => sign::main(rest),
        "reproduce" => reproduce::main(rest),
        "bibliography" => bibliography::main(rest),
        "manifest" => {
            let (db, cas) = (place("MPDF_DB", "provenance.db"), place("MPDF_CAS", ".cas"));
            manifest::main(rest, &db, &cas)
        }
        "build" | "verify" | "accept" | "review" | "list" | "crate" => runner::main(command, rest),
        #[cfg(feature = "paper")]
        "watch" => merklepdf::watch::main(rest),
        #[cfg(not(feature = "paper"))]
        "watch" => {
            eprintln!(
                "mpdf: this build has no Typst library, which watch needs; \
                 build it without --no-default-features"
            );
            2
        }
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

/// The version, and that of the Typst library in this program.
fn version() -> String {
    #[cfg(feature = "paper")]
    let typst = format!("with Typst {}", merklepdf::watch::typst_version());
    #[cfg(not(feature = "paper"))]
    let typst = "without the Typst library, so without watch";
    format!("mpdf {} ({typst})", env!("CARGO_PKG_VERSION"))
}

/// What to rename in a project from before this program was called mpdf. A
/// setting that is ignored in silence could turn a check off.
fn former_name() -> Option<String> {
    const SETTINGS: [&str; 15] = [
        "CAS",
        "DB",
        "DOI_RESOLVER",
        "FINDINGS",
        "HASH",
        "HYGIENE",
        "KAT",
        "LINT",
        "LOCK",
        "LOCK_FILE",
        "PDF",
        "REFS_SNAP",
        "RETRACTED",
        "RS",
        "UNVERIFIED_REFS",
    ];
    let guide = "see \"Renaming an older project\" in rust/PORT.md";
    let set = |name: &&&str| std::env::var_os(format!("PROV_{name}")).is_some();
    if let Some(name) = SETTINGS.iter().find(set) {
        return Some(format!(
            "the setting PROV_{name} is now called MPDF_{name}; {guide}"
        ));
    }
    let is_file = |path: &str| std::path::Path::new(path).is_file();
    let old = is_file("prov.toml") && !is_file(merklepdf::config::FILE);
    old.then(|| {
        format!(
            "prov.toml is now called {}; {guide}",
            merklepdf::config::FILE
        )
    })
}
