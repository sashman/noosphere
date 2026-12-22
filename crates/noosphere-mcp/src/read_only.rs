//! `noosphere-mcp --read-only ROOT`: the only file tools a run Noosphere
//! starts to read a project gets (the headless ambassador, a hosted
//! factory's judge). It lists what the project shows once, at start, and
//! answers only from that list: see `noosphere_client::readable`.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use noosphere_client::readable::{Found, ReadRules, Readable};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::{ServerHandler, ServiceExt, schemars, tool, tool_handler, tool_router};
use serde::Deserialize;

const INSTRUCTIONS: &str = "A read-only view of this project. The project hides some files from \
this view; a path that is not found may be hidden. Use list_files to see what there is.";

/// Most lines one read returns.
const READ_LINES: usize = 2000;
/// Most paths one listing returns.
const LIST_MAX: usize = 1000;

pub struct ReadOnly {
    files: Readable,
    /// Where asks for hidden paths are written, one JSON object a line, for
    /// the process that started the run to audit.
    hidden_log: Option<Mutex<std::fs::File>>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct ReadParams {
    /// Path of the file, relative to the project root.
    path: String,
    /// First line to return, from 1.
    offset: Option<usize>,
    /// How many lines to return (at most 2000).
    limit: Option<usize>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct GrepParams {
    /// Regular expression to search each line for.
    pattern: String,
    /// Only files matching this glob, such as `src/**/*.rs`.
    glob: Option<String>,
    /// Most matching lines to return (default 100).
    max: Option<usize>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct ListParams {
    /// Only files matching this glob, such as `**/*.md`. All if left out.
    glob: Option<String>,
}

type Out = Result<String, String>;

impl ReadOnly {
    fn note_hidden(&self, tool: &str, asked: &str) {
        if !self.files.hides(asked) {
            return;
        }
        if let Some(log) = &self.hidden_log {
            let line = serde_json::json!({"tool": tool, "path": asked});
            let mut f = log.lock().unwrap_or_else(|e| e.into_inner());
            let _ = writeln!(f, "{line}");
        }
    }
}

#[tool_router]
impl ReadOnly {
    #[tool(description = "Reads a text file in the project, with line numbers.")]
    async fn read_file(&self, Parameters(p): Parameters<ReadParams>) -> Out {
        let limit = p.limit.unwrap_or(READ_LINES).min(READ_LINES);
        match self.files.read(&p.path, p.offset.unwrap_or(1), limit) {
            Found::Text(t) if t.is_empty() => Ok("(no lines there)".into()),
            Found::Text(t) => Ok(t),
            Found::NotText => Err(format!("{}: not a text file, or too large", p.path)),
            Found::NotFound => {
                self.note_hidden("read_file", &p.path);
                Err(format!("{}: no such file", p.path))
            }
        }
    }

    #[tool(
        description = "Searches the project's text files for lines matching a regular expression; returns path:line: text."
    )]
    async fn grep(&self, Parameters(p): Parameters<GrepParams>) -> Out {
        let max = p.max.unwrap_or(100).clamp(1, 1000);
        let hits = self.files.grep(&p.pattern, p.glob.as_deref(), max)?;
        Ok(if hits.is_empty() {
            "No matches.".into()
        } else {
            hits.join("\n")
        })
    }

    #[tool(description = "Lists the project's files, optionally only those matching a glob.")]
    async fn list_files(&self, Parameters(p): Parameters<ListParams>) -> Out {
        let all = self.files.glob(p.glob.as_deref())?;
        if all.is_empty() {
            return Ok("No files.".into());
        }
        let mut text = all[..all.len().min(LIST_MAX)].join("\n");
        let more = all.len().saturating_sub(LIST_MAX);
        if more > 0 {
            text.push_str(&format!("\n… and {more} more; narrow it with a glob"));
        }
        if self.files.cut {
            text.push_str("\n(the project has more files than this view lists)");
        }
        Ok(text)
    }
}

#[tool_handler]
impl ServerHandler for ReadOnly {
    fn get_info(&self) -> rmcp::model::ServerConfig {
        let caps = rmcp::model::ServerCapabilities::builder()
            .enable_tools()
            .build();
        rmcp::model::ServerConfig::new(caps)
            .with_server_info(rmcp::model::Implementation::new(
                "noosphere-read-only",
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(INSTRUCTIONS.to_owned())
    }
}

/// Lists what `root` shows, then serves the tools over stdio.
pub async fn serve(
    root: PathBuf,
    rules: ReadRules,
    hidden_log: Option<PathBuf>,
) -> anyhow::Result<()> {
    let files = Readable::scan(&root, &rules).map_err(anyhow::Error::msg)?;
    let hidden_log = match hidden_log {
        Some(p) => Some(Mutex::new(
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)?,
        )),
        None => None,
    };
    let service = ReadOnly { files, hidden_log }
        .serve(rmcp::transport::stdio())
        .await?;
    service.waiting().await?;
    Ok(())
}
