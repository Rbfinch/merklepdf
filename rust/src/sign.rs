//! `mpdf sign`: the author signs what `mpdf review` showed.

use std::io::{BufRead, IsTerminal, Write as _};
use std::path::Path;
use std::process::Stdio;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::{Config, FILE};
use crate::manifest::save;
use crate::review::{REVIEW, Record, record_file};
use crate::runner;
use crate::signatures::{self, NAMESPACE, Signatures, ssh_keygen};

const USAGE: &str = "\
usage: mpdf sign --key FILE [--unprotected-key] [-j N]

Shows what only you can judge, then signs the paper with your SSH key. FILE is your
private key. Its public key must be in the paper's author list.

  --unprotected-key  accept a key that needs neither a passphrase nor a hardware key.
                     Any program that runs as you, an AI agent too, could use it
";

/// Run from the command line. Returns the exit code.
pub fn main(args: &[String]) -> u8 {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{USAGE}");
        return 0;
    }
    let (mut key, mut unprotected, mut jobs) = (None, false, None);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let value = |name: &str| arg.strip_prefix(name).filter(|v| !v.is_empty());
        match arg.as_str() {
            "--key" => key = rest.next().cloned(),
            "--unprotected-key" => unprotected = true,
            "-j" => jobs = rest.next().and_then(|n| n.parse().ok()).filter(|n| *n > 0),
            _ => match (value("--key="), value("-j")) {
                (Some(file), _) => key = Some(file.into()),
                (_, Some(n)) if n.parse::<usize>().is_ok_and(|n| n > 0) => jobs = n.parse().ok(),
                _ => {
                    eprint!("mpdf: unknown option {arg}\n{USAGE}");
                    return 2;
                }
            },
        }
    }
    let Some(key) = key else {
        eprint!("mpdf: sign needs --key FILE, your private key\n{USAGE}");
        return 2;
    };
    match sign(&key, unprotected, jobs) {
        Ok(good) => u8::from(!good),
        Err(message) => {
            eprintln!("sign: {message}");
            1
        }
    }
}

fn sign(key: &str, unprotected: bool, jobs: Option<usize>) -> Result<bool, String> {
    let config = Config::load().map_err(|_| format!("could not read {FILE}; run mpdf verify"))?;
    let paper = config.paper;
    let Some(list) = &paper.authors else {
        let list = format!(
            "{}.authors",
            paper.source.strip_suffix(".typ").unwrap_or(&paper.source)
        );
        return Err(format!(
            "this paper has no author list: add authors = \"{list}\" under [paper] in {FILE}, \
             and your ID, public key and name to that file"
        ));
    };
    // An agent runs commands without a terminal. This stops it from signing by
    // mistake; the key's passphrase is what stops it on purpose.
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err("only a person can sign: run this yourself, in a terminal".into());
    }
    let text = std::fs::read_to_string(list).map_err(|e| format!("could not read {list}: {e}"))?;
    let authors = signatures::authors(&text).map_err(|e| format!("{list}: {e}"))?;
    let public = public_key(key)?;
    let author = authors.into_iter().find(|a| a.key == public);
    let author = author.ok_or_else(|| {
        format!(
            "the key {key} is not in {list}. If it is yours, add a line: ID {} {} Your Name",
            public.0, public.1
        )
    })?;
    if !unprotected && !public.0.starts_with("sk-") && opens_without_passphrase(key)? {
        return Err(format!(
            "the key {key} has no passphrase, so any program that runs as you could sign with \
             it, an AI agent too. Add one with ssh-keygen -p -f {key}, or use a hardware key. \
             --unprotected-key signs all the same"
        ));
    }

    if !runner::review_to_sign(jobs, &author.id)? {
        return Ok(false);
    }
    // The text that was shown.
    let shown =
        std::fs::read_to_string(REVIEW).map_err(|e| format!("could not read {REVIEW}: {e}"))?;
    let shown_record = Record::parse(&shown).ok_or_else(|| format!("{REVIEW} is not a review"))?;
    let (lock, root) = runner::lock_and_root(&paper.source)?;
    // A record that a co-author has signed, of this same paper, stays as it is.
    let file = record_file(&paper.source);
    let present = Signatures::look(&paper, &lock, &root)?.expect("it has an author list");
    let shared = present.good.iter().any(|s| s.author != author) && present.changed.is_empty();
    let record = match shared {
        true => {
            std::fs::read_to_string(&file).map_err(|e| format!("could not read {file}: {e}"))?
        }
        false => shown,
    };
    if let Some(theirs) = Record::parse(&record).filter(|_| shared) {
        let differ = shown_record.items_not_in(&theirs);
        if !differ.is_empty() {
            println!("\nYour co-author signed a record that reads differently here:");
            for [_, text, behind] in differ {
                println!("\n  {text}\n      {behind}");
            }
        }
    }
    println!(
        "\nBy signing, you say that you have read this paper and stand behind it.\n\
         Type your name, {}, to sign, or press Enter to stop:",
        author.name
    );
    let mut answer = String::new();
    let read = std::io::stdin().lock().read_line(&mut answer);
    read.map_err(|e| format!("could not read your answer: {e}"))?;
    if answer.trim() != author.name {
        println!("Nothing was signed.");
        return Ok(false);
    }

    // Someone may have changed the paper meanwhile.
    let (lock, root) = runner::lock_and_root(&paper.source)?;
    let now = Record::files(&paper, &lock, &root)?;
    let changed = now.changed_files(&shown_record);
    if !changed.is_empty() {
        let changed = changed.join(", ");
        return Err(format!(
            "nothing was signed: {changed} changed while you were reading; sign again"
        ));
    }
    let statement = signatures::statement(&author.id, &today(), record.as_bytes());
    let signature = make(key, &statement)?;
    if !shared {
        save(file.as_ref(), &record).map_err(|e| format!("could not write {file}: {e}"))?;
    }
    let folder = signatures::folder(&paper.source);
    let own = folder.join(format!("{}.sig", author.id));
    std::fs::create_dir_all(&folder)
        .and_then(|()| save(&own, &format!("{statement}{signature}")))
        .map_err(|e| format!("could not write {}: {e}", own.display()))?;

    let after = Signatures::look(&paper, &lock, &root)?.expect("it has an author list");
    if !after.good.iter().any(|s| s.author == author) {
        let _ = std::fs::remove_file(&own);
        let said = after.wrong.first().map_or("", |w| w.message.as_str());
        return Err(format!(
            "the signature does not match the author list: {said}"
        ));
    }
    for old in &after.old {
        println!("sign: {old} was for an earlier version of the paper; removed");
        std::fs::remove_file(old).map_err(|e| format!("could not remove {old}: {e}"))?;
    }
    println!(
        "sign: signed as {} with {}",
        author.name,
        author.fingerprint()
    );
    let missing = after.missing();
    if !missing.is_empty() {
        println!("sign: still to sign: {}", missing.join(", "));
    }
    println!("sign: making the paper again, to show it");
    let good = runner::verify_again(jobs)?;
    println!(
        "sign: commit {file} and {} together with the paper",
        folder.display()
    );
    Ok(good)
}

/// The public key that belongs to a private key's file.
fn public_key(key: &str) -> Result<(String, String), String> {
    if key.ends_with(".pub") {
        return Err(format!("{key} is the public key; give the private one"));
    }
    if !Path::new(key).is_file() {
        return Err(format!("there is no key at {key}"));
    }
    let beside = std::fs::read_to_string(format!("{key}.pub"));
    let text = match beside {
        Ok(text) => text,
        // It asks for the passphrase itself.
        Err(_) => {
            let done = ssh_keygen(&["-y", "-f", key])
                .stderr(Stdio::inherit())
                .output()
                .map_err(|e| signatures::not_run(&e))?;
            String::from_utf8_lossy(&done.stdout).into_owned()
        }
    };
    let mut words = text.split_whitespace();
    match (words.next(), words.next()) {
        (Some(kind), Some(key)) => Ok((kind.into(), key.into())),
        _ => Err(format!("could not read the public key of {key}")),
    }
}

fn opens_without_passphrase(key: &str) -> Result<bool, String> {
    let done = ssh_keygen(&["-y", "-P", "", "-f", key])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| signatures::not_run(&e))?;
    Ok(done.status.success())
}

/// Sign the statement. `ssh-keygen` asks for the passphrase or the touch.
fn make(key: &str, statement: &str) -> Result<String, String> {
    let mut child = ssh_keygen(&["-Y", "sign", "-f", key, "-n", NAMESPACE])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| signatures::not_run(&e))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(statement.as_bytes());
    }
    let done = child
        .wait_with_output()
        .map_err(|e| signatures::not_run(&e))?;
    if !done.status.success() {
        return Err("nothing was signed: ssh-keygen did not make a signature".into());
    }
    String::from_utf8(done.stdout).map_err(|_| "ssh-keygen gave no text".into())
}

/// Today's date in UTC.
fn today() -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    date(now.map_or(0, |d| d.as_secs() / 86400))
}

/// The date so many days after 1970-01-01.
fn date(mut days: u64) -> String {
    let leap = |year: u64| {
        year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
    };
    let mut year = 1970;
    while days >= 365 + u64::from(leap(year)) {
        days -= 365 + u64::from(leap(year));
        year += 1;
    }
    let mut month = 0;
    let lengths = [
        31,
        28 + u64::from(leap(year)),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    while days >= lengths[month] {
        days -= lengths[month];
        month += 1;
    }
    format!("{year:04}-{:02}-{:02}", month + 1, days + 1)
}

#[cfg(test)]
mod tests {
    #[test]
    fn dates() {
        for (days, wanted) in [
            (0, "1970-01-01"),
            (59, "1970-03-01"),
            (11016, "2000-02-29"),
            (20820, "2027-01-02"),
            (47540, "2100-02-28"),
            (47541, "2100-03-01"),
        ] {
            assert_eq!(super::date(days), wanted);
        }
    }
}
