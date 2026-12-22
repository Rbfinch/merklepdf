//! The page in the browser: the draft paper with the findings above it.

use std::sync::Arc;

use serde_json::Value;
use typst::foundations::Bytes;
use typst_kit::server::{HttpBody, HttpServer};

/// What the page shows.
pub struct View<'a> {
    /// The last paper that could be laid out.
    pub paper: Option<&'a str>,
    /// Whether that paper has the last edits.
    pub current: bool,
    pub building: bool,
    pub report: Option<&'a Value>,
    /// The document's name.
    pub document: &'a str,
}

/// Serves the page on this computer only.
pub struct Page {
    server: HttpServer,
    /// Tells one start of this program from another.
    start: String,
    version: usize,
}

impl Page {
    pub fn new(document: &str, port: Option<u16>) -> Result<Self, String> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let server = HttpServer::new(document, port, false).map_err(|e| {
            format!(
                "could not serve the draft: {e} (choose another with --port, or use --no-serve)"
            )
        })?;
        Ok(Self {
            server,
            start: format!("{:x}", now.unwrap_or_default().as_nanos()),
            version: 0,
        })
    }

    pub fn address(&self) -> String {
        format!("http://{}", self.server.addr())
    }

    /// Show this view in every open browser.
    pub fn show(&mut self, view: &View, pdf: Option<Bytes>, state: String) {
        self.version += 1;
        let version = format!("{}-{}", self.start, self.version);
        let page: Arc<str> = render(view, &version).into();
        let state = Bytes::from_string(state);
        self.server.set_router(move |path| match path {
            "/" => Some(HttpBody::Html(page.to_string())),
            "/version" => Some(HttpBody::Raw(Bytes::from_string(version.clone()))),
            "/draft.json" => Some(HttpBody::Raw(state.clone())),
            "/paper.pdf" => pdf.clone().map(HttpBody::Raw),
            _ => None,
        });
    }
}

/// How many findings of each severity a report has.
pub fn count(report: &Value) -> [(&'static str, usize); 3] {
    let findings = report["findings"].as_array().map_or(&[][..], Vec::as_slice);
    ["error", "warning", "note"].map(|severity| {
        let same = findings.iter().filter(|f| f["severity"] == severity);
        (severity, same.count())
    })
}

/// The state of the draft in a few words. It never says "verified".
pub fn status(report: &Value) -> String {
    let counts: Vec<String> = count(report)
        .iter()
        .filter(|(_, n)| *n > 0)
        .map(|(name, n)| format!("{n} {name}{}", if *n == 1 { "" } else { "s" }))
        .collect();
    let found = counts.join(", ");
    match (report["ok"] == true, counts.is_empty()) {
        (false, _) => found,
        (true, true) => "no problems found; run verify".into(),
        (true, false) => format!("no errors found ({found}); run verify"),
    }
}

fn render(view: &View, version: &str) -> String {
    let script = SCRIPT.replace("VERSION", version);
    let panel = format!("<style>{STYLE}</style>{}{script}", panel(view));
    match view.paper {
        Some(paper) => {
            // Typst writes the element without attributes unless the paper
            // sets its own.
            let body = paper.find("<body").unwrap_or(0);
            let at = paper[body..].find('>').map_or(0, |end| body + end + 1);
            format!("{}{panel}{}", &paper[..at], &paper[at..])
        }
        None => format!(
            "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\">\
             <title>Draft of {0}</title></head><body>{panel}\
             <p>There is no draft of {0} to show yet.</p></body></html>",
            escape(view.document)
        ),
    }
}

fn panel(view: &View) -> String {
    let class = match view.report {
        Some(report) if report["ok"] == true => "good",
        Some(_) => "bad",
        None => "",
    };
    let mut line = vec!["Draft, not verified".to_string()];
    line.extend(view.report.map(status));
    if view.building {
        line.push("building: results may be old".into());
    }
    if view.paper.is_some() && !view.current {
        line.push("the paper below is from before the last edit".into());
    }
    let findings = view.report.and_then(|r| r["findings"].as_array());
    let findings: String = findings.into_iter().flatten().map(finding).collect();
    let pdf = if view.paper.is_some() {
        " <a href=\"/paper.pdf\">PDF</a>"
    } else {
        ""
    };
    let line = escape(&line.join(" \u{b7} "));
    if findings.is_empty() {
        return format!("<section class=\"prov-draft {class}\"><p>{line}{pdf}</p></section>");
    }
    let open = if class == "bad" { " open" } else { "" };
    format!(
        "<section class=\"prov-draft {class}\"><details{open}><summary>{line}{pdf}</summary>\
         <ul>{findings}</ul></details></section>"
    )
}

fn finding(finding: &Value) -> String {
    let text = |field: &str| escape(finding[field].as_str().unwrap_or_default());
    let severity = text("severity");
    let mut html = format!(
        "<li class=\"{severity}\"><b>{severity}</b> <code>{}</code>",
        text("check")
    );
    if let Some(page) = finding["page"].as_u64() {
        html += &format!(" page {page}");
    }
    html += &format!(" {}", text("message"));
    for (field, name) in [("expected", "Expected"), ("actual", "Found")] {
        let value = text(field);
        if !value.is_empty() {
            html += &format!("<br>{name}: {value}");
        }
    }
    let hint = text("hint");
    if !hint.is_empty() {
        html += &format!("<br><i>{hint}</i>");
    }
    let detail = text("detail");
    if !detail.is_empty() {
        html += &format!("<details><summary>Detail</summary><pre>{detail}</pre></details>");
    }
    html + "</li>"
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

const STYLE: &str = "\
.prov-draft { position: sticky; top: 0; z-index: 2; max-height: 45vh; overflow: auto; margin: 0 0 1rem; \
padding: .5rem .8rem; font: 14px/1.45 system-ui, sans-serif; text-align: left; color: #1d1d1f; \
background: #f3f3f5; border: 1px solid #b9b9c0; border-left: 6px solid #6b6b73; border-radius: 4px; } \
.prov-draft.good { border-left-color: #007a59; } .prov-draft.bad { border-left-color: #b03a00; } \
.prov-draft p { margin: 0; } .prov-draft summary, .prov-draft p { font-weight: 600; } \
.prov-draft summary { cursor: pointer; } .prov-draft a { color: #0a4fa3; margin-left: .5rem; } \
.prov-draft ul { margin: .5rem 0 0; padding: 0; list-style: none; } \
.prov-draft li { margin: 0; padding: .4rem 0; border-top: 1px solid #d5d5da; overflow-wrap: anywhere; } \
.prov-draft li.error > b { color: #a33500; } .prov-draft li.warning > b { color: #7a5200; } \
.prov-draft code { font-size: 13px; color: inherit; background: none; } .prov-draft li summary { font-weight: 400; } \
.prov-draft pre { margin: .3rem 0 0; font-size: 12px; white-space: pre-wrap; color: inherit; background: none; }";

/// Reload when there is something newer. Asking for the version on every
/// connection also catches a change made while the page was loading, and a
/// restart of this program. Whether the list is open is remembered.
const SCRIPT: &str = "\
<script>(() => {\
const check = () => fetch('/version').then(r => r.text()).then(v => { if (v !== 'VERSION') location.reload(); }, () => {});\
const events = new EventSource('/__events');\
events.onopen = check; events.addEventListener('reload', check);\
const list = document.querySelector('.prov-draft > details');\
if (list) {\
const key = 'prov-draft-' + (list.open ? 'bad' : 'good');\
const was = sessionStorage.getItem(key); if (was) list.open = was === 'open';\
list.addEventListener('toggle', () => sessionStorage.setItem(key, list.open ? 'open' : 'closed'));\
}\
})()</script>";

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn view<'a>(paper: Option<&'a str>, report: &'a Value) -> View<'a> {
        View {
            paper,
            current: true,
            building: false,
            report: Some(report),
            document: "p.typ",
        }
    }

    #[test]
    fn findings_are_text_and_come_before_the_paper() {
        let evil = "<script>alert(\"1\")</script>";
        let report = json!({"ok": false, "findings": [
            {"severity": "error", "check": "claim", "page": 2, "message": evil, "expected": evil,
             "actual": evil, "detail": evil, "hint": evil}]});
        let page = render(
            &view(Some("<html><body class=\"x\"><p>Paper</p></body>"), &report),
            "v",
        );
        assert!(!page.contains("<script>alert"));
        assert_eq!(page.matches("&lt;script&gt;alert").count(), 5);
        assert!(page.find("page 2").unwrap() < page.find("<p>Paper</p>").unwrap());
        assert!(page.starts_with("<html><body class=\"x\"><style>"));
    }

    #[test]
    fn a_draft_is_never_called_verified() {
        let clean = json!({"ok": true, "findings": []});
        assert_eq!(status(&clean), "no problems found; run verify");
        let page = render(&view(None, &clean), "v");
        assert!(page.contains("Draft, not verified"));
        let noted = json!({"ok": true, "findings": [{"severity": "note"}]});
        assert_eq!(status(&noted), "no errors found (1 note); run verify");
    }
}
