//! Packages the paper with its full lineage as an RO-Crate 1.1: the paper, the
//! manifest, the store's database, the pipeline's sources, each object in the
//! lineage and the text behind each action hash, as `cas/HASH`. Its metadata
//! lists each step as a `CreateAction` of schema.org.
//!
//! The crate is made in a folder beside its destination, and takes its place
//! when it is complete.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use rusqlite::backup::Backup;
use serde_json::{Value, json};

use crate::findings;
use crate::json;
use crate::known::copy_all;
use crate::store::Store;

const NAME: &str = "crate";
const METADATA: &str = "ro-crate-metadata.json";
const PDF: &str = "build/paper.pdf";
const HTML: &str = "build/paper.html";
const MANIFEST: &str = "build/provenance.json";

/// The actions behind the two papers and the published artifacts, whose action
/// hashes are ?1, a JSON list: those that made them, then for each input the
/// action that made what is now at its path. Older runs, and other steps that
/// happen to make the same bytes, are left out.
const ACTIONS: &str = "WITH RECURSIVE cur(a) AS (
    SELECT action_hash FROM refs
    WHERE action_hash IS NOT NULL AND (name IN ('build/paper.pdf', 'build/paper.html')
      OR lower(hex(action_hash)) IN (SELECT value FROM json_each(?1)))
    UNION
    SELECT r.action_hash FROM cur
    JOIN edges e ON e.dst = cur.a AND e.kind = 'in'
    JOIN refs r ON r.name = e.label AND r.hash = e.src
    WHERE r.action_hash IS NOT NULL)
  SELECT a FROM cur JOIN executions x ON x.action_hash = cur.a AND x.exit_code = 0";

/// Run from the command line. Returns the exit code.
pub fn main(destination: &str, folders: &[String], db: &Path, cas: &Path) -> u8 {
    let dir = findings::directory();
    let out = &mut std::io::stderr();
    match build(destination, folders, db, cas, out) {
        Ok(()) => 0,
        Err(message) => {
            findings::fail(NAME, "build", &message, dir.as_deref(), out);
            1
        }
    }
}

struct File {
    hash: String,
    size: i64,
    media_type: String,
    kind: String,
    labels: Option<String>,
}

struct Action {
    hash: String,
    step: String,
    tool: String,
    command: String,
    inputs: Vec<String>,
    results: BTreeSet<String>,
    params: Vec<(String, String)>,
}

/// Write the crate, with some of the project's folders in it.
pub fn build(
    destination: &str,
    folders: &[String],
    db: &Path,
    cas: &Path,
    out: &mut dyn Write,
) -> Result<(), String> {
    if !db.is_file() {
        return Err("no provenance store; run 'mpdf build' first".into());
    }
    for file in [PDF, HTML, MANIFEST] {
        if !Path::new(file).exists() {
            return Err(format!("missing {file}; run 'mpdf build' first"));
        }
    }
    let store = Store::open_at(db, cas)?;
    let place = Path::new(destination.trim_end_matches('/'));
    replaceable(place)?;

    let mut beside = place.as_os_str().to_owned();
    beside.push(format!(".tmp.{}", std::process::id()));
    let beside = Folder(beside.into());
    let counts = fill(&store, &beside.0, folders)?;
    let moving = |e: std::io::Error| format!("could not replace {destination}: {e}");
    if place.exists() {
        fs::remove_dir_all(place).map_err(moving)?;
    }
    fs::rename(&beside.0, place).map_err(moving)?;
    let (actions, files) = counts;
    let _ = writeln!(
        out,
        "{NAME}: wrote {destination} ({actions} actions, {files} artifacts)"
    );
    Ok(())
}

/// The destination is deleted first, so it must be an earlier crate or empty.
fn replaceable(place: &Path) -> Result<(), String> {
    let name = place.display();
    if place.as_os_str().is_empty() {
        return Err("the destination must be a folder of its own".into());
    }
    if fs::symlink_metadata(place).is_err() || place.join(METADATA).is_file() {
        return Ok(());
    }
    match fs::read_dir(place).map(|files| files.count()) {
        Ok(0) => Ok(()),
        Ok(_) => Err(format!(
            "{name} holds other files (there is no {METADATA} in it); \
             move them away or choose another folder"
        )),
        Err(e) => Err(format!("could not use {name}: {e}")),
    }
}

/// A folder that is removed when it was not moved to its place.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Write everything. Returns the numbers of actions and artifacts.
fn fill(store: &Store, to: &Path, folders: &[String]) -> Result<(usize, usize), String> {
    let failed = |what: &str| {
        let what = what.to_string();
        move |e: std::io::Error| format!("could not copy {what}: {e}")
    };
    fs::create_dir_all(to.join("cas")).map_err(failed("to the crate"))?;
    for file in [PDF, HTML, MANIFEST] {
        let name = file.trim_start_matches("build/");
        fs::copy(file, to.join(name)).map_err(failed(file))?;
    }
    let folders: Vec<&String> = folders.iter().filter(|f| Path::new(f).is_dir()).collect();
    for folder in &folders {
        copy_all(folder.as_ref(), &to.join(folder)).map_err(failed(folder))?;
    }
    let mut sources = Vec::new();
    for (file, name) in [
        ("Makefile", "Short names for the commands of mpdf"),
        (
            "toolchain.lock",
            "Pinned typst/gnuplot/font versions and checksums",
        ),
        (
            "mpdf.toml",
            "Pipeline description (datasets, steps and paper)",
        ),
    ] {
        if Path::new(file).is_file() {
            fs::copy(file, to.join(file)).map_err(failed(file))?;
            sources.push(json!({"@id": file, "@type": "File", "name": name}));
        }
    }
    let database = to.join("provenance.db");
    back_up(store, &database).map_err(|e| format!("could not copy the store: {e}"))?;

    let read = |e: rusqlite::Error| format!("could not read the store: {e}");
    let manifest = fs::read_to_string(MANIFEST).map_err(failed(MANIFEST))?;
    let manifest: Value =
        serde_json::from_str(&manifest).map_err(|e| format!("{MANIFEST} is not JSON: {e}"))?;
    let published = manifest["artifacts"].as_object().into_iter().flatten();
    let published = Value::from_iter(published.map(|(_, a)| a["action_hash"].clone())).to_string();
    let files = files(store, &published).map_err(read)?;
    let actions = actions(store, &published).map_err(read)?;
    let hash = |file: &str| store.hash_file(file.as_ref()).map_err(failed(file));
    let (pdf, html) = (hash(PDF)?, hash(HTML)?);
    let blobs: Vec<&File> = files
        .iter()
        .filter(|file| file.hash != pdf && file.hash != html)
        .collect();
    let copy_object = |hash: &str| -> Result<u64, String> {
        let copy = to.join("cas").join(hash);
        let size =
            fs::copy(store.object(hash), &copy).map_err(failed(&format!("object {hash}")))?;
        // Stored objects are read-only.
        let mut access = fs::metadata(&copy).map_err(failed(hash))?.permissions();
        access.set_mode(access.mode() | 0o200);
        fs::set_permissions(&copy, access).map_err(failed(hash))?;
        Ok(size)
    };
    for File { hash, .. } in &blobs {
        copy_object(hash)?;
    }
    // The text behind each action hash. A step last run by an older version
    // has none.
    let mut texts = BTreeMap::new();
    for Action { hash, .. } in &actions {
        if store.object(hash).is_file() {
            texts.insert(hash, copy_object(hash)?);
        }
    }

    let size = |file: &Path| {
        let size = fs::metadata(file).map(|data| data.len().to_string());
        size.map_err(failed(&file.display().to_string()))
    };
    let root = manifest["dag_root"].as_str().unwrap_or("null");
    let date = date(store)?;

    let identity = |hash: &str| format!("{}:{hash}", store.algorithm);
    // A manifest from before version 0.2 has no lineage_root.
    let (roots, identifier) = match manifest["lineage_root"].as_str() {
        Some(lineage) => (
            format!("root {root}, lineage root {lineage}"),
            json!([identity(root), {"@type": "PropertyValue", "propertyID": "lineage_root", "value": identity(lineage)}]),
        ),
        None => (format!("root {root}"), json!(identity(root))),
    };
    let place = |hash: &String| match hash {
        hash if *hash == pdf => json!({"@id": "paper.pdf"}),
        hash if *hash == html => json!({"@id": "paper.html"}),
        hash => json!({"@id": format!("cas/{hash}")}),
    };
    let blobs = blobs.iter().map(|file| {
        json!({
            "@id": format!("cas/{}", file.hash), "@type": "File",
            "name": file.labels.as_ref().unwrap_or(&file.hash),
            "encodingFormat": file.media_type, "contentSize": file.size.to_string(),
            "identifier": identity(&file.hash), "additionalType": file.kind,
        })
    });
    let action_texts = actions.iter().filter_map(|action| {
        let size = texts.get(&action.hash)?;
        Some(json!({
            "@id": format!("cas/{}", action.hash), "@type": "File",
            "name": format!("Action text of step {}", action.step),
            "encodingFormat": "text/plain", "contentSize": size.to_string(),
            "identifier": identity(&action.hash), "additionalType": "action",
        }))
    });
    let tools: BTreeSet<&String> = actions.iter().map(|action| &action.tool).collect();
    let tools = tools.into_iter().map(
        |tool| json!({"@id": format!("#tool-{tool}"), "@type": "SoftwareApplication", "name": tool}),
    );
    let acts: Vec<Value> = actions
        .iter()
        .map(|action| {
            let params = action.params.iter().map(
                |(name, value)| json!({"@type": "PropertyValue", "name": name, "value": value}),
            );
            let mut act = json!({
                "@id": format!("#action-{}", action.hash), "@type": "CreateAction",
                "name": action.step, "description": action.command,
                "identifier": identity(&action.hash),
                "instrument": {"@id": format!("#tool-{}", action.tool)},
                "object": action.inputs.iter().map(place).collect::<Vec<_>>(),
                "result": action.results.iter().map(place).collect::<Vec<_>>(),
                "actionStatus": {"@id": "http://schema.org/CompletedActionStatus"},
                "additionalProperty": params.collect::<Vec<_>>(),
            });
            if texts.contains_key(&action.hash) {
                act["subjectOf"] = json!({"@id": format!("cas/{}", action.hash)});
            }
            act
        })
        .collect();
    let folders = folders.iter().map(
        |folder| json!({"@id": format!("{folder}/"), "@type": "Dataset", "name": describe(folder)}),
    );

    let id = |entity: &Value| json!({"@id": entity["@id"]});
    let papers = [
        json!({"@id": "paper.pdf", "@type": "File", "name": "Manuscript (PDF)",
               "encodingFormat": "application/pdf", "contentSize": size(PDF.as_ref())?,
               "identifier": identity(&pdf)}),
        json!({"@id": "paper.html", "@type": "File", "name": "Manuscript (HTML5)",
               "encodingFormat": "text/html", "contentSize": size(HTML.as_ref())?,
               "identifier": identity(&html)}),
        json!({"@id": "provenance.json", "@type": "File", "name": "Provenance manifest",
               "encodingFormat": "application/json"}),
        json!({"@id": "provenance.db", "@type": "File", "name": "Provenance store (SQLite)",
               "encodingFormat": "application/vnd.sqlite3", "contentSize": size(&database)?}),
    ];
    let parts: Vec<Value> = papers
        .into_iter()
        .chain(sources)
        .chain(folders)
        .chain(blobs)
        .chain(action_texts)
        .collect();
    let mut graph = vec![
        json!({
            "@id": METADATA, "@type": "CreativeWork",
            "conformsTo": {"@id": "https://w3id.org/ro/crate/1.1"},
            "about": {"@id": "./"},
        }),
        json!({
            "@id": "./", "@type": "Dataset",
            "name": "merklepdf manuscript crate",
            "description": format!(
                "Reproducible manuscript with its content-addressed provenance DAG \
                 ({roots}, {}).", store.algorithm),
            "datePublished": date,
            "identifier": identifier,
            "hasPart": parts.iter().map(id).collect::<Vec<_>>(),
            "mentions": acts.iter().map(id).collect::<Vec<_>>(),
        }),
    ];
    graph.extend(parts);
    graph.extend(tools);
    graph.extend(acts);
    let metadata = json!({"@context": "https://w3id.org/ro/crate/1.1/context", "@graph": graph});
    fs::write(to.join(METADATA), json::pretty(&metadata)).map_err(failed(METADATA))?;
    Ok((actions.len(), files.len()))
}

fn describe(folder: &str) -> String {
    match folder {
        "bin" => "Scripts to check this crate and to install the tools (POSIX sh)",
        "data" => "Raw input data",
        "queries" => "SQL extraction queries",
        "plots" => "Plot scripts",
        "analysis" => "Analysis scripts",
        "manuscript" => "Typst sources",
        _ => return format!("{folder} (pipeline step rules and scripts)"),
    }
    .into()
}

/// A consistent copy of the database, also while another program writes to it.
fn back_up(store: &Store, to: &Path) -> rusqlite::Result<()> {
    let mut copy = rusqlite::Connection::open(to)?;
    let backup = Backup::new(store.connection(), &mut copy)?;
    backup.run_to_completion(1000, std::time::Duration::from_millis(50), None)
}

/// `SOURCE_DATE_EPOCH` as a date, or the start of 1970.
fn date(store: &Store) -> Result<String, String> {
    let set = std::env::var("SOURCE_DATE_EPOCH").unwrap_or_default();
    let epoch = if set.is_empty() { "0" } else { &set };
    let wrong = || format!("SOURCE_DATE_EPOCH is not a number of seconds: {epoch}");
    let seconds: i64 = epoch.parse().map_err(|_| wrong())?;
    let query = "SELECT strftime('%Y-%m-%dT%H:%M:%SZ', ?, 'unixepoch')";
    let date = store
        .connection()
        .query_row(query, [seconds], |row| row.get::<_, Option<String>>(0));
    date.ok().flatten().ok_or_else(wrong)
}

/// Every artifact the actions read or made.
fn files(store: &Store, published: &str) -> rusqlite::Result<Vec<File>> {
    let mut query = store.connection().prepare(&format!(
        "SELECT lower(hex(a.hash)), a.size, a.media_type, a.kind,
           (SELECT group_concat(label, ' ') FROM (SELECT DISTINCT label FROM edges
              WHERE (dst = a.hash OR src = a.hash) AND label <> '' ORDER BY label))
         FROM artifacts a
         WHERE a.hash IN (SELECT src FROM edges WHERE kind = 'in' AND dst IN ({ACTIONS})
                          UNION SELECT dst FROM edges WHERE kind = 'out' AND src IN ({ACTIONS}))
         ORDER BY a.hash"
    ))?;
    let files = query.query_map([published], |row| {
        Ok(File {
            hash: row.get(0)?,
            size: row.get(1)?,
            media_type: row.get(2)?,
            kind: row.get(3)?,
            labels: row.get(4)?,
        })
    })?;
    files.collect()
}

fn actions(store: &Store, published: &str) -> rusqlite::Result<Vec<Action>> {
    let db = store.connection();
    let hashes = |query: &str, action: &str| -> rusqlite::Result<Vec<String>> {
        let mut query = db.prepare_cached(query)?;
        query.query_map([action], |row| row.get(0))?.collect()
    };
    let mut query = db.prepare(&format!(
        "SELECT lower(hex(action_hash)), step, tool, command FROM executions
         WHERE action_hash IN ({ACTIONS}) ORDER BY step, action_hash"
    ))?;
    let actions = query.query_map([published], |row| {
        let hash: String = row.get(0)?;
        let inputs = "SELECT lower(hex(src)) FROM edges
                      WHERE dst = unhex(?) AND kind = 'in' ORDER BY ord";
        let results = "SELECT lower(hex(dst)) FROM edges
                       WHERE src = unhex(?) AND kind = 'out' ORDER BY ord";
        let mut params = db.prepare_cached(
            "SELECT name, value FROM params WHERE action_hash = unhex(?) ORDER BY name",
        )?;
        let params = params.query_map([&hash], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(Action {
            step: row.get(1)?,
            tool: row.get(2)?,
            command: row.get(3)?,
            inputs: hashes(inputs, &hash)?,
            results: hashes(results, &hash)?.into_iter().collect(),
            params: params.collect::<rusqlite::Result<_>>()?,
            hash,
        })
    })?;
    actions.collect()
}
