//! Checks that keep Noosphere's docs in step with its code.
//!
//! - **Pages:** every Markdown page under `docs/` is in `docs/SUMMARY.md` and
//!   every entry there exists; no page is still a draft.
//! - **Links:** relative links in the docs, the top-level Markdown files and
//!   the design pages point at files that exist, and their `#anchors` at
//!   headings that exist.
//! - **Configuration:** every setting key the code reads appears in
//!   `docs/reference/config.md`.
//! - **Visual language:** the colour and type tokens in `docs/theme/tokens.css`
//!   appear unchanged in the console and the overview page; status words are
//!   only the agreed three.
//! - **Copies:** the categories table on the overview page matches the one in
//!   `docs/concepts/protocol.md`; the Compose file's image tag is the
//!   release's.
//! - **Versions:** a sentence that says what the current release does or is
//!   checked against ("at version 0.4", "what Noosphere 0.4.0 does not
//!   protect") names the crates' version, so it cannot fall behind.
//! - **Workflows:** every `uses:` in `.github/workflows/` is pinned to a full
//!   commit SHA, with the tag it stands for as a trailing comment.
//! - **Changes:** code changed since the base without any of the pages
//!   `docs/doc-map.json` names for it (a reminder, not a rule).
//!
//! The command-line reference is checked by the binaries' own tests
//! (`cli_reference_is_current`), since only they know their flags.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};
use regex_lite::Regex;
use serde::Deserialize;

/// One thing wrong, with where.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Problem {
    pub file: String,
    pub message: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.file, self.message)
    }
}

fn problem(file: impl Into<String>, message: impl Into<String>) -> Problem {
    Problem {
        file: file.into(),
        message: message.into(),
    }
}

/// The status words a page may use (`<strong class="st">…</strong>`).
pub const STATUS_WORDS: [&str; 3] = ["Not built.", "Check.", "Limit."];

/// Every structural check, against the repository at `root`.
pub fn check(root: &Path) -> Result<Vec<Problem>> {
    let mut out = Vec::new();
    out.extend(check_pages(root)?);
    out.extend(check_links(root)?);
    out.extend(check_config(root)?);
    out.extend(check_tokens(root)?);
    out.extend(check_chart(root)?);
    out.extend(check_status_words(root)?);
    out.extend(check_overview_categories(root)?);
    out.extend(check_version_claims(root)?);
    out.extend(check_actions_pinned(root)?);
    out.sort();
    out.dedup();
    Ok(out)
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

fn walk(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, ext, out);
        } else if p.extension().is_some_and(|x| x == ext) {
            out.push(p);
        }
    }
}

fn doc_pages(root: &Path) -> Vec<PathBuf> {
    let mut pages = Vec::new();
    walk(&root.join("docs"), "md", &mut pages);
    pages.retain(|p| !p.starts_with(root.join("docs/theme")));
    pages.sort();
    pages
}

/// Pages and the page map agree; nothing is left a draft.
pub fn check_pages(root: &Path) -> Result<Vec<Problem>> {
    let docs = root.join("docs");
    let summary = fs::read_to_string(docs.join("SUMMARY.md")).context("docs/SUMMARY.md")?;
    let entry = Regex::new(r"\]\(([^)]+\.md)\)").unwrap();
    let listed: BTreeSet<String> = entry
        .captures_iter(&summary)
        .map(|c| c[1].to_string())
        .collect();
    let mut out = Vec::new();
    for l in &listed {
        if !docs.join(l).is_file() {
            out.push(problem(
                "docs/SUMMARY.md",
                format!("lists {l}, which does not exist"),
            ));
        }
    }
    for p in doc_pages(root) {
        let r = rel(&docs, &p);
        if r == "SUMMARY.md" {
            continue;
        }
        if !listed.contains(&r) {
            out.push(problem(
                format!("docs/{r}"),
                "is not in docs/SUMMARY.md, so the site never shows it",
            ));
        }
        let text = fs::read_to_string(&p)?;
        if text.contains("<!-- draft -->") {
            out.push(problem(format!("docs/{r}"), "is still a draft"));
        }
    }
    Ok(out)
}

/// Text with fenced code blocks and code spans blanked out, so links inside
/// examples are not checked.
fn without_code(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut fence: Option<&str> = None;
    for line in text.split_inclusive('\n') {
        let t = line.trim_start();
        if let Some(f) = fence {
            if t.starts_with(f) {
                fence = None;
            }
            out.push('\n');
            continue;
        }
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = Some(if t.starts_with("```") { "```" } else { "~~~" });
            out.push('\n');
            continue;
        }
        let mut in_code = false;
        for ch in line.chars() {
            if ch == '`' {
                in_code = !in_code;
                out.push(' ');
            } else if in_code {
                out.push(if ch == '\n' { '\n' } else { ' ' });
            } else {
                out.push(ch);
            }
        }
    }
    out
}

/// mdBook's and GitHub's heading ids: lower case, spaces to hyphens, other
/// punctuation dropped.
pub fn heading_id(heading: &str) -> String {
    let plain = Regex::new(r"<[^>]+>").unwrap().replace_all(heading, "");
    let plain = Regex::new(r"\[([^\]]*)\]\([^)]*\)")
        .unwrap()
        .replace_all(&plain, "$1");
    plain
        .trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

/// The anchors a page offers: its headings' ids (with -1, -2 … for repeats)
/// and any explicit `id="…"`.
fn anchors(text: &str) -> BTreeSet<String> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut out = BTreeSet::new();
    let code_free = without_code_keep_headings(text);
    for line in code_free.lines() {
        let t = line.trim_start();
        if t.starts_with('#') {
            let h = t.trim_start_matches('#');
            if h.starts_with(' ') {
                let id = heading_id(&h.replace('`', ""));
                let n = seen.entry(id.clone()).or_insert(0);
                out.insert(if *n == 0 {
                    id.clone()
                } else {
                    format!("{id}-{n}")
                });
                *n += 1;
            }
        }
    }
    let explicit = Regex::new(r#"\bid="([^"]+)""#).unwrap();
    for c in explicit.captures_iter(text) {
        out.insert(c[1].to_string());
    }
    out
}

/// Like `without_code`, but keeps headings' text whole (they may hold code).
fn without_code_keep_headings(text: &str) -> String {
    let mut out = String::new();
    let mut fenced = false;
    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fenced = !fenced;
            out.push('\n');
            continue;
        }
        if !fenced {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// Files whose relative links are checked.
fn linked_files(root: &Path) -> Vec<PathBuf> {
    let mut files = doc_pages(root);
    for f in [
        "README.md",
        "AGENTS.md",
        "DESIGN.md",
        "SECURITY.md",
        "TODO.md",
        "FIELD-TESTS.md",
    ] {
        let p = root.join(f);
        if p.is_file() {
            files.push(p);
        }
    }
    walk(&root.join("design"), "html", &mut files);
    files
}

/// Relative links resolve, anchors included.
pub fn check_links(root: &Path) -> Result<Vec<Problem>> {
    let md_link = Regex::new(r"\]\(([^)\s]+)(?:\s+\x22[^\x22]*\x22)?\)").unwrap();
    let href = Regex::new(r#"(?:href|src)="([^"]+)""#).unwrap();
    let mut cache: BTreeMap<PathBuf, BTreeSet<String>> = BTreeMap::new();
    let mut out = Vec::new();
    for file in linked_files(root) {
        let text = fs::read_to_string(&file)?;
        let is_html = file.extension().is_some_and(|e| e == "html");
        let scan = if is_html {
            text.clone()
        } else {
            without_code(&text)
        };
        let mut targets: Vec<String> = href
            .captures_iter(&scan)
            .map(|c| c[1].to_string())
            .collect();
        if !is_html {
            targets.extend(md_link.captures_iter(&scan).map(|c| c[1].to_string()));
        }
        let here = rel(root, &file);
        for t in targets {
            if t.contains("://")
                || t.starts_with("mailto:")
                || t.starts_with("data:")
                || t.starts_with("javascript:")
                || t.contains("{{")
                || t.contains("${")
            {
                continue;
            }
            let t = t.trim_start_matches('<').trim_end_matches('>');
            let (path, anchor) = match t.split_once('#') {
                Some((p, a)) => (p, Some(a)),
                None => (t, None),
            };
            let target = if path.is_empty() {
                file.clone()
            } else if is_html && file.starts_with(root.join("design")) && path.starts_with("docs/")
            {
                // The overview page is served at the site's root, beside docs/.
                root.join(path)
            } else {
                let base = file.parent().unwrap_or(root);
                normalize(&base.join(path))
            };
            if !target.exists() {
                // A page's .html form on the site is its .md in the repo.
                // mdBook writes a folder's README.md as its index.html.
                let as_md = if target.file_name().is_some_and(|n| n == "index.html") {
                    target.with_file_name("README.md")
                } else {
                    target.with_extension("md")
                };
                let as_index = target.join("README.md");
                if !(path.ends_with(".html") && as_md.is_file())
                    && !(path.ends_with('/') && as_index.is_file())
                {
                    out.push(problem(
                        here.clone(),
                        format!("links to {t}, which does not exist"),
                    ));
                    continue;
                }
            }
            let Some(anchor) = anchor.filter(|a| !a.is_empty()) else {
                continue;
            };
            let target = if target.is_dir() {
                target.join("README.md")
            } else {
                target
            };
            let target =
                if target.file_name().is_some_and(|n| n == "index.html") && !target.exists() {
                    target.with_file_name("README.md")
                } else if target.extension().is_some_and(|e| e == "html") && !target.exists() {
                    target.with_extension("md")
                } else {
                    target
                };
            // Anchors in an HTML page may be its own app's routes; only Markdown's are headings.
            if !target.extension().is_some_and(|e| e == "md") {
                continue;
            }
            let ids = cache.entry(target.clone()).or_insert_with(|| {
                fs::read_to_string(&target)
                    .map(|t| anchors(&t))
                    .unwrap_or_default()
            });
            if !ids.contains(anchor) {
                out.push(problem(
                    here.clone(),
                    format!(
                        "links to {t}, but {} has no heading with that id",
                        rel(root, &target)
                    ),
                ));
            }
        }
    }
    Ok(out)
}

fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}

/// Every setting the code reads is in the configuration reference.
pub fn check_config(root: &Path) -> Result<Vec<Problem>> {
    let code = fs::read_to_string(root.join("crates/noosphere-core/src/config.rs"))
        .context("crates/noosphere-core/src/config.rs")?;
    let page_path = "docs/reference/config.md";
    let page = fs::read_to_string(root.join(page_path)).context(page_path)?;
    let pick = Regex::new(r#"pick!\(\s*\w+\s*,\s*"([a-z0-9-]+)"\s*\)"#).unwrap();
    let mut out = Vec::new();
    for c in pick.captures_iter(&code) {
        let key = &c[1];
        if !page.contains(&format!("`{key}`")) {
            out.push(problem(
                page_path,
                format!(
                    "does not describe the setting `{key}` (crates/noosphere-core/src/config.rs)"
                ),
            ));
        }
    }
    Ok(out)
}

/// The tokens' declarations, as `--name: value` with spaces normalised.
fn declarations(css: &str) -> BTreeSet<String> {
    let decl = Regex::new(r"(--[a-z0-9-]+)\s*:\s*([^;]+);").unwrap();
    decl.captures_iter(css)
        .map(|c| {
            format!(
                "{}: {}",
                &c[1],
                c[2].split_whitespace().collect::<Vec<_>>().join(" ")
            )
        })
        .collect()
}

/// Pages that keep their own copy of the tokens, so each stays one file.
pub const TOKEN_COPIES: [&str; 2] = ["design/console.html", "design/index.html"];

/// The console and overview use the docs' tokens, unchanged.
pub fn check_tokens(root: &Path) -> Result<Vec<Problem>> {
    let tokens =
        fs::read_to_string(root.join("docs/theme/tokens.css")).context("docs/theme/tokens.css")?;
    let want = declarations(&tokens);
    let mut out = Vec::new();
    for copy in TOKEN_COPIES {
        let Ok(text) = fs::read_to_string(root.join(copy)) else {
            out.push(problem(copy, "is missing"));
            continue;
        };
        let have = declarations(&text);
        let missing: Vec<&String> = want.difference(&have).collect();
        if !missing.is_empty() {
            out.push(problem(
                copy,
                format!(
                    "does not match docs/theme/tokens.css; missing or changed: {}",
                    missing
                        .iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join("; ")
                ),
            ));
        }
    }
    Ok(out)
}

/// The Helm chart.
pub const CHART: &str = "deploy/helm/noosphere";

/// The Helm chart and the image are released with the binaries: the chart's
/// version is the crates' version, and every `NOOSPHERE_*` variable the
/// chart or the Dockerfile sets is one the binaries read, as the generated
/// command-line reference lists them.
/// The version under `[workspace.package]` in `Cargo.toml`.
fn crate_version(root: &Path) -> Result<String> {
    let cargo = fs::read_to_string(root.join("Cargo.toml")).context("Cargo.toml")?;
    Ok(cargo
        .split("[workspace.package]")
        .nth(1)
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("version = ")))
        .map(|v| v.trim().trim_matches('"').to_owned())
        .unwrap_or_default())
}

/// Wording that states the current release, as against an example or a
/// piece of history.
const VERSION_CLAIM: &str =
    r"(?i)\b(?:at version|checked against (?:the code of )?release|what noosphere) v?(\d+\.\d+)";

/// Sentences that state the current release name the crates' version.
pub fn check_version_claims(root: &Path) -> Result<Vec<Problem>> {
    let version = crate_version(root)?;
    let current: String = version.split('.').take(2).collect::<Vec<_>>().join(".");
    let claim = Regex::new(VERSION_CLAIM).expect("pattern");
    let mut files = doc_pages(root);
    files.extend(["DESIGN.md", "README.md"].map(|f| root.join(f)));
    let mut out = Vec::new();
    for p in files {
        let Ok(text) = fs::read_to_string(&p) else {
            continue;
        };
        for c in claim.captures_iter(&text) {
            if c[1] != current {
                out.push(problem(
                    rel(root, &p),
                    format!(
                        "{:?} names release {}, but this is {version}; say which release without naming one, or name this one",
                        &c[0], &c[1]
                    ),
                ));
            }
        }
    }
    Ok(out)
}

/// Problems with the `uses:` lines of one workflow: each must name a full
/// 40-character commit SHA, followed by a comment with the tag it stands
/// for (`# v5.1.0`), which Dependabot keeps in step. A local action
/// (`./…`) needs no pin.
pub fn unpinned_uses(text: &str) -> Vec<String> {
    let uses = Regex::new(r"^\s*(?:-\s+)?uses:\s*(\S+)\s*(#.*)?$").expect("pattern");
    let pinned = Regex::new(r"^[^@\s]+@[0-9a-f]{40}$").expect("pattern");
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let Some(c) = uses.captures(line) else {
            continue;
        };
        let target = c[1].trim_matches(|ch| ch == '"' || ch == '\'');
        if target.starts_with("./") {
            continue;
        }
        if !pinned.is_match(target) {
            out.push(format!(
                "line {}: `{target}` is not pinned to a full commit SHA",
                n + 1
            ));
        } else if c
            .get(2)
            .is_none_or(|t| t.as_str().trim_start_matches('#').trim().is_empty())
        {
            out.push(format!(
                "line {}: `{target}` has no `# tag` comment saying which release it is",
                n + 1
            ));
        }
    }
    out
}

/// Every GitHub Actions workflow pins its actions to commits: a tag can be
/// moved, and the release jobs can publish, push and sign.
pub fn check_actions_pinned(root: &Path) -> Result<Vec<Problem>> {
    let mut files = Vec::new();
    walk(&root.join(".github/workflows"), "yml", &mut files);
    walk(&root.join(".github/workflows"), "yaml", &mut files);
    let mut out = Vec::new();
    for p in files {
        let text = fs::read_to_string(&p).with_context(|| format!("reading {}", p.display()))?;
        out.extend(
            unpinned_uses(&text)
                .into_iter()
                .map(|m| problem(rel(root, &p), m)),
        );
    }
    Ok(out)
}

pub fn check_chart(root: &Path) -> Result<Vec<Problem>> {
    let mut out = Vec::new();
    let chart_file = format!("{CHART}/Chart.yaml");
    let Ok(chart) = fs::read_to_string(root.join(&chart_file)) else {
        return Ok(out);
    };
    let crate_version = crate_version(root)?;
    let compose_file = "deploy/compose/compose.yaml";
    if let Ok(compose) = fs::read_to_string(root.join(compose_file)) {
        let tag = Regex::new(r"NOOSPHERE_TAG:-([^}]*)\}").expect("pattern");
        for c in tag.captures_iter(&compose) {
            if c[1] != crate_version {
                out.push(problem(
                    compose_file,
                    format!(
                        "its image tag defaults to {}, not the crates' version {crate_version}; scripts/release.sh sets both",
                        &c[1]
                    ),
                ));
            }
        }
    }
    for key in ["version: ", "appVersion: "] {
        let have = chart
            .lines()
            .find_map(|l| l.strip_prefix(key))
            .map(|v| v.trim().trim_matches('"'))
            .unwrap_or_default();
        if have != crate_version {
            out.push(problem(
                &chart_file,
                format!(
                    "{}{have} differs from the crates' version {crate_version}; scripts/release.sh sets both",
                    key.trim_end_matches(' ')
                ),
            ));
        }
    }
    let reference = fs::read_to_string(root.join("docs/reference/cli.md")).unwrap_or_default();
    let env = regex_lite::Regex::new(r"\bNOOSPHERE_[A-Z_]+\b").expect("pattern");
    let known: BTreeSet<&str> = env.find_iter(&reference).map(|m| m.as_str()).collect();
    let mut sources = vec![root.join("deploy/container/Dockerfile")];
    if let Ok(dir) = fs::read_dir(root.join(CHART).join("templates")) {
        let mut files: Vec<_> = dir.flatten().map(|e| e.path()).collect();
        files.sort();
        sources.extend(files);
    }
    for file in sources {
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        let mut seen = BTreeSet::new();
        for m in env.find_iter(&text) {
            let name = m.as_str();
            if seen.insert(name) && !known.contains(name) {
                out.push(problem(
                    rel(root, &file),
                    format!("sets {name}, which no flag of noosphere or noosphere-mcp reads (docs/reference/cli.md)"),
                ));
            }
        }
    }
    Ok(out)
}

/// The rows of the categories table in `docs/concepts/protocol.md`, as
/// (category, carries, checked, goes to).
fn protocol_categories(text: &str) -> Vec<[String; 4]> {
    let row =
        Regex::new(r"(?m)^\| `([a-z-]+)` \| ([^|]+) \| (yes|no) \| ([^|]+) \|$").expect("pattern");
    row.captures_iter(text)
        .map(|c| [1, 2, 3, 4].map(|i| c[i].trim().to_owned()))
        .collect()
}

/// The same rows from the overview page's `<table class="kinds">`.
fn overview_categories(html: &str) -> Vec<[String; 4]> {
    let Some(table) = html
        .split(r#"<table class="kinds">"#)
        .nth(1)
        .and_then(|t| t.split("</table>").next())
    else {
        return Vec::new();
    };
    let cell = Regex::new(r"<td[^>]*>([^<]*)</td>").expect("pattern");
    table
        .split("<tr>")
        .filter_map(|r| {
            let cells: Vec<String> = cell
                .captures_iter(r)
                .map(|c| c[1].replace("&mdash;", "—").trim().to_owned())
                .collect();
            <[String; 4]>::try_from(cells).ok()
        })
        .collect()
}

/// The overview page shows the categories table from the protocol page;
/// the two say the same.
pub fn check_overview_categories(root: &Path) -> Result<Vec<Problem>> {
    let page = "design/index.html";
    let Ok(html) = fs::read_to_string(root.join(page)) else {
        return Ok(Vec::new());
    };
    let protocol = fs::read_to_string(root.join("docs/concepts/protocol.md"))
        .context("docs/concepts/protocol.md")?;
    let want = protocol_categories(&protocol);
    let have = overview_categories(&html);
    if want.is_empty() {
        return Ok(vec![problem(
            "docs/concepts/protocol.md",
            "no categories table found (| `category` | carries | yes/no | goes to |)",
        )]);
    }
    Ok(if have == want {
        Vec::new()
    } else {
        vec![problem(
            page,
            "its categories table differs from the one in docs/concepts/protocol.md; keep them the same",
        )]
    })
}

/// Status is one of the agreed words, and no page uses a symbol instead.
pub fn check_status_words(root: &Path) -> Result<Vec<Problem>> {
    let st = Regex::new(r#"<strong class="st">([^<]*)</strong>"#).unwrap();
    let mut out = Vec::new();
    for p in doc_pages(root) {
        // Examples of the markup in code are not uses of it.
        let text = without_code(&fs::read_to_string(&p)?);
        let r = rel(root, &p);
        for c in st.captures_iter(&text) {
            if !STATUS_WORDS.contains(&&c[1]) {
                out.push(problem(
                    r.clone(),
                    format!(
                        "uses the status word {:?}; use one of {}",
                        &c[1],
                        STATUS_WORDS.join(" ")
                    ),
                ));
            }
        }
        if text.contains('✱') {
            out.push(problem(
                r.clone(),
                "marks status with ✱; write <strong class=\"st\">Not built.</strong>",
            ));
        }
        if text.contains("> [!") {
            out.push(problem(
                r.clone(),
                "uses an alert box; write a status word instead",
            ));
        }
    }
    Ok(out)
}

/// Which pages a change to which code should touch.
#[derive(Debug, Deserialize)]
pub struct DocMap {
    pub rules: Vec<Rule>,
}

#[derive(Debug, Deserialize)]
pub struct Rule {
    /// Code paths: a file, or a folder ending in `/`.
    pub code: Vec<String>,
    /// Pages, relative to the repository, any of which counts as updated.
    pub docs: Vec<String>,
}

fn matches(pattern: &str, path: &str) -> bool {
    if let Some(prefix) = pattern.strip_suffix('/') {
        path.starts_with(&format!("{prefix}/"))
    } else {
        path == pattern
    }
}

/// Code changed under a rule with none of its pages changed.
pub fn stale(map: &DocMap, changed: &BTreeSet<String>) -> Vec<Problem> {
    let mut out = Vec::new();
    for rule in &map.rules {
        let code: Vec<&String> = changed
            .iter()
            .filter(|c| rule.code.iter().any(|p| matches(p, c)))
            .collect();
        if code.is_empty() {
            continue;
        }
        if rule
            .docs
            .iter()
            .any(|d| changed.iter().any(|c| matches(d, c)))
        {
            continue;
        }
        out.push(problem(
            code.iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            format!(
                "changed, but none of these pages did: {}",
                rule.docs.join(", ")
            ),
        ));
    }
    out
}

pub fn load_map(root: &Path) -> Result<DocMap> {
    let p = root.join("docs/doc-map.json");
    let text = fs::read_to_string(&p).context("docs/doc-map.json")?;
    serde_json::from_str(&text).context("docs/doc-map.json")
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Files changed and not yet committed, untracked included: what a session
/// is in the middle of.
pub fn uncommitted_files(root: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for l in [
        git(root, &["diff", "--name-only", "HEAD"]),
        git(root, &["ls-files", "--others", "--exclude-standard"]),
    ]
    .into_iter()
    .flatten()
    {
        out.extend(l.lines().filter(|s| !s.is_empty()).map(str::to_string));
    }
    out
}

/// Files changed since `base` (default: where this branch left origin/main,
/// else main), committed or not, untracked included.
pub fn changed_files(root: &Path, base: Option<&str>) -> BTreeSet<String> {
    let base = base.map(str::to_string).or_else(|| {
        ["origin/main", "main"]
            .iter()
            .find_map(|b| git(root, &["merge-base", "HEAD", b]).map(|s| s.trim().to_string()))
    });
    let mut out = BTreeSet::new();
    let mut lists = vec![
        git(root, &["diff", "--name-only", "HEAD"]),
        git(root, &["ls-files", "--others", "--exclude-standard"]),
    ];
    if let Some(b) = base {
        lists.push(git(root, &["diff", "--name-only", &format!("{b}...HEAD")]));
    }
    for l in lists.into_iter().flatten() {
        out.extend(l.lines().filter(|s| !s.is_empty()).map(str::to_string));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap()
    }

    #[test]
    fn the_docs_pass_their_checks() {
        let problems = check(&repo()).unwrap();
        assert!(
            problems.is_empty(),
            "the docs are out of step with the code:\n{}",
            problems
                .iter()
                .map(|p| format!("  {p}"))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }

    #[test]
    fn workflow_actions_must_be_pinned_to_a_commit() {
        let text = "steps:\n\
            - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1\n\
            - uses: actions/checkout@v7\n\
            \x20 uses: docker/build-push-action@main\n\
            - uses: Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0\n\
            - uses: ./local/action\n\
            - uses: actions/checkout@3d3c42e # short\n";
        let found = unpinned_uses(text);
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(found[0].starts_with("line 3:"));
        assert!(found[1].starts_with("line 4:"));
        assert!(found[2].contains("no `# tag` comment"));
        assert!(found[3].starts_with("line 7:"));
    }

    #[test]
    fn the_doc_map_names_real_files() {
        let root = repo();
        let map = load_map(&root).unwrap();
        for rule in &map.rules {
            for p in rule.code.iter().chain(&rule.docs) {
                let path = root.join(p.trim_end_matches('/'));
                assert!(
                    path.exists(),
                    "docs/doc-map.json names {p}, which does not exist"
                );
            }
        }
    }

    #[test]
    fn a_claim_about_the_current_release_must_name_it() {
        let claim = Regex::new(VERSION_CLAIM).unwrap();
        let named = |t: &str| claim.captures(t).map(|c| c[1].to_owned());
        assert_eq!(
            named("what Noosphere 0.4.0 does not protect").as_deref(),
            Some("0.4")
        );
        assert_eq!(
            named("a prototype, at version 0.4, tested").as_deref(),
            Some("0.4")
        );
        assert_eq!(
            named("checked against the code of release 0.4.0").as_deref(),
            Some("0.4")
        );
        // Examples and history are not claims.
        assert_eq!(named("noosphere upgrade --version 0.6.0"), None);
        assert_eq!(named("Files from 0.4.0 and earlier"), None);
    }

    #[test]
    fn heading_ids_follow_mdbook() {
        assert_eq!(heading_id("Path A · Sign in"), "path-a--sign-in");
        assert_eq!(heading_id("`noosphere node`"), "noosphere-node");
        assert_eq!(heading_id("What's left?"), "whats-left");
    }

    #[test]
    fn a_code_change_without_its_pages_is_stale() {
        let map = DocMap {
            rules: vec![Rule {
                code: vec!["crates/a/".into()],
                docs: vec!["docs/a.md".into(), "docs/b/".into()],
            }],
        };
        let set = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>();
        assert_eq!(stale(&map, &set(&["crates/a/x.rs"])).len(), 1);
        assert!(stale(&map, &set(&["crates/a/x.rs", "docs/b/c.md"])).is_empty());
        assert!(stale(&map, &set(&["crates/ab/x.rs"])).is_empty());
    }

    #[test]
    fn links_in_code_are_not_links() {
        let t = "see [a](a.md) and `[b](b.md)`\n```\n[c](c.md)\n```\n";
        let s = without_code(t);
        assert!(s.contains("](a.md)") && !s.contains("b.md") && !s.contains("c.md"));
    }
}
