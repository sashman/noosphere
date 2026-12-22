//! `noosphere-docs`: keeps the docs in step with the code.
//!
//! - `noosphere-docs check`: the structural checks (also `cargo test -p noosphere-docs`).
//! - `noosphere-docs changed [--base <rev>]`: code changed without the pages
//!   docs/doc-map.json names for it.
//! - `noosphere-docs hook`: a Claude Code `Stop` hook running both. It asks the
//!   session to bring the docs up to date once; stopping again is allowed.
//!   `NOOSPHERE_DOCS_HOOK`: `block` (default), `warn` (tell, don't ask), `off`.

use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;

use noosphere_docs::{Problem, changed_files, check, load_map, stale, uncommitted_files};

fn root() -> PathBuf {
    if let Ok(dir) = std::env::var("CLAUDE_PROJECT_DIR") {
        return PathBuf::from(dir);
    }
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    here.canonicalize().unwrap_or(here)
}

fn list(problems: &[Problem]) -> String {
    problems
        .iter()
        .map(|p| format!("- {p}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = root();
    match args.first().map(String::as_str) {
        Some("check") | None => match check(&root) {
            Ok(p) if p.is_empty() => {
                println!("docs: all checks pass");
                ExitCode::SUCCESS
            }
            Ok(p) => {
                eprintln!("docs: {} problem(s)\n{}", p.len(), list(&p));
                ExitCode::FAILURE
            }
            Err(e) => {
                eprintln!("docs: {e:#}");
                ExitCode::FAILURE
            }
        },
        Some("changed") => {
            let base = args
                .iter()
                .position(|a| a == "--base")
                .and_then(|i| args.get(i + 1));
            let map = match load_map(&root) {
                Ok(m) => m,
                Err(e) => {
                    eprintln!("docs: {e:#}");
                    return ExitCode::FAILURE;
                }
            };
            let p = stale(&map, &changed_files(&root, base.map(String::as_str)));
            if p.is_empty() {
                println!("docs: every code change has its pages");
                ExitCode::SUCCESS
            } else {
                eprintln!("docs: code changed without its pages\n{}", list(&p));
                ExitCode::FAILURE
            }
        }
        Some("hook") => hook(&root),
        Some(other) => {
            eprintln!("noosphere-docs: unknown command {other:?}; use check, changed or hook");
            ExitCode::from(2)
        }
    }
}

/// A Claude Code Stop hook. Exit 2 with the reason on stderr keeps the session
/// going so it can update the pages; a hook that fails for any other reason
/// never stops a session.
fn hook(root: &std::path::Path) -> ExitCode {
    let mode = std::env::var("NOOSPHERE_DOCS_HOOK").unwrap_or_default();
    if mode == "off" {
        return ExitCode::SUCCESS;
    }
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let input: serde_json::Value = serde_json::from_str(&input).unwrap_or_default();
    if input["stop_hook_active"].as_bool() == Some(true) {
        return ExitCode::SUCCESS;
    }
    let mut problems = check(root).unwrap_or_default();
    // Only what is not committed yet, so a branch's earlier commits don't ask again at every stop.
    let changed = uncommitted_files(root);
    let touched_code = changed
        .iter()
        .any(|c| c.starts_with("crates/") || c.starts_with("integrations/"));
    let mut stale_pages = Vec::new();
    if let Ok(map) = load_map(root) {
        stale_pages = stale(&map, &changed);
    }
    let cli_changed = changed.iter().any(|c| {
        c.starts_with("crates/noosphere-cli/src/")
            || c.starts_with("crates/noosphere-mcp/src/main.rs")
    });
    if problems.is_empty() && stale_pages.is_empty() && !cli_changed {
        return ExitCode::SUCCESS;
    }
    let mut msg = String::from(
        "Before stopping, bring Noosphere's docs up to date (docs/, built with mdBook).\n",
    );
    if !problems.is_empty() {
        problems.truncate(30);
        msg.push_str(&format!(
            "\nThese checks fail (`cargo run -q -p noosphere-docs -- check`):\n{}\n",
            list(&problems)
        ));
    }
    if !stale_pages.is_empty() {
        msg.push_str(&format!(
            "\nCode changed without the pages docs/doc-map.json names for it. Update them if what they say changed; if nothing they say changed, say so and stop:\n{}\n",
            list(&stale_pages)
        ));
    }
    if cli_changed {
        msg.push_str("\nIf a command or flag changed, regenerate the command-line reference: NOOSPHERE_UPDATE_DOCS=1 cargo test -p noosphere-cli -p noosphere-mcp cli_reference\n");
    }
    if touched_code {
        msg.push_str("\nConcepts pages (docs/concepts/) say how Noosphere works now; DESIGN.md records why. A new behaviour also needs its setting in docs/reference/config.md.\n");
    }
    if mode == "warn" {
        println!("{}", serde_json::json!({ "systemMessage": msg }));
        return ExitCode::SUCCESS;
    }
    eprintln!("{msg}");
    ExitCode::from(2)
}
