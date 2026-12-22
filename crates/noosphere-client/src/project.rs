//! A participant's own config: `.noosphere.json` in a project, found by
//! searching up from the working directory, plus an optional user layer at
//! `$XDG_CONFIG_HOME/noosphere/user.json` (or `~/.config/...`).

use std::path::{Path, PathBuf};

use noosphere_core::{PartialConfig, ParticipantId};
use serde::{Deserialize, Serialize};

pub const FILE_NAME: &str = ".noosphere.json";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct ProjectConfig {
    /// Who this session is on the mesh.
    pub participant: ParticipantId,
    /// Human-readable name; defaults to the participant id.
    #[serde(default)]
    pub name: Option<String>,
    /// What this project works on, in a sentence. With the `purpose-from:
    /// agent` setting, the starting point for the one an agent keeps.
    #[serde(default)]
    pub purpose: Option<String>,
    /// The folder holding `.noosphere.json`, when it was read from one.
    #[serde(skip)]
    pub dir: Option<PathBuf>,
    /// The repository this project is, as others would name it.
    #[serde(default)]
    pub repo: Option<String>,
    /// Repositories this project depends on (libraries, services it calls),
    /// so that changes announced there reach it.
    #[serde(default)]
    pub uses: Vec<String>,
    #[serde(default)]
    pub owner: Option<String>,
    /// The instance layer of settings.
    #[serde(default)]
    pub settings: PartialConfig,
    /// The node's socket, if not the default.
    #[serde(default)]
    pub socket: Option<PathBuf>,
    /// How `noosphere ambassador` runs for this project, if it is started.
    #[serde(default)]
    pub ambassador: AmbassadorConfig,
    /// How this project's intents get their topics, which other machines
    /// match on while the plan stays here.
    #[serde(default)]
    pub topics: crate::topics::TopicsFrom,
    /// What this project's harness can do, for one without a built-in spec
    /// or to correct one. Overrides the built-in spec when set.
    #[serde(default)]
    pub harness: Option<noosphere_core::Harness>,
    /// Set when this participant is an OpenRig rig, speaking through an
    /// ambassador seat (`noosphere rig`).
    #[serde(default)]
    pub openrig: Option<crate::openrig::RigConfig>,
    /// Set when this participant's work is kept in Beads (`noosphere beads`).
    #[serde(default)]
    pub beads: Option<crate::beads::BeadsConfig>,
    /// How the `TaskCreated` hook treats new work in Claude Code's task list.
    #[serde(default)]
    pub claude_tasks: Option<crate::claude_tasks::TasksConfig>,
    /// Set when this participant speaks for repositories through a GitHub
    /// App (`noosphere github`).
    #[serde(default)]
    pub github: Option<crate::github::GithubConfig>,
    /// Set when this participant speaks for a Linear workspace as an agent
    /// (`noosphere linear`).
    #[serde(default)]
    pub linear: Option<crate::linear::LinearConfig>,
    /// Set when this participant speaks for an organization's Devin
    /// sessions (`noosphere devin`).
    #[serde(default)]
    pub devin: Option<crate::devin::DevinConfig>,
    /// How the gate answers a framework's check before a tool call
    /// (`noosphere gate`, and `/gate` on `noosphere-mcp --listen`).
    #[serde(default)]
    pub gate: Option<crate::gate::GateConfig>,
    /// How the A2A endpoint on `noosphere-mcp --listen` speaks for this
    /// participant.
    #[serde(default)]
    pub a2a: Option<crate::a2a::A2aConfig>,
    /// How `noosphere observe` reads this factory's telemetry.
    #[serde(default)]
    pub observe: Option<crate::observe::ObserveConfig>,
    /// Set when a hosted factory's adapter (`noosphere github`, `linear`,
    /// `devin`) judges other factories' intents and asks against the work
    /// it has announced, with the engine the `ambassador` section names.
    /// Without it, they are posted only where `inbox-issue` says, or
    /// dropped.
    #[serde(default)]
    pub judge: Option<JudgeConfig>,
}

/// How a hosted factory's adapter judges what other factories send it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct JudgeConfig {
    /// A checkout of the factory's repository the judge may read. Without
    /// one it judges from the work it announced alone.
    pub root: Option<PathBuf>,
    /// How many of the factory's own pieces of work, newest first, it is
    /// shown.
    pub work_items: usize,
    /// Which of the judge's notes reach the factory's people, on their
    /// work: only those with a reply to the other factory (`replies`), or
    /// every one (`all`). The others stay in the node's log.
    pub notes: JudgeNotes,
}

impl Default for JudgeConfig {
    fn default() -> Self {
        Self {
            root: None,
            work_items: 20,
            notes: JudgeNotes::Replies,
        }
    }
}

/// Which of a hosted factory's judge's notes reach its people.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum JudgeNotes {
    /// Only a note on a reply the judge sent or drafted.
    #[default]
    Replies,
    /// Every note, including "nothing here overlaps".
    All,
}

/// Settings for the headless ambassador. It only runs when started with
/// `noosphere ambassador`; these say how it behaves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case", default)]
pub struct AmbassadorConfig {
    /// Which coding agent judges: `claude` (Claude Code) or `codex` (Codex CLI).
    pub engine: Engine,
    /// The engine's executable. Defaults to `claude` or `codex`.
    pub command: Option<String>,
    /// The model it judges with. Defaults to `sonnet` for Claude Code, and
    /// to Codex's own default for Codex.
    pub model: Option<String>,
    /// Longest one judgement may take. A reply that misses the sender's
    /// hold still arrives, as a late finding.
    pub timeout_secs: u64,
    /// How many messages it judges at once.
    pub max_concurrent: usize,
    /// Whether it sends its replies itself. When false it only drafts them
    /// in a note for the human, who decides whether to send.
    pub send_replies: bool,
    /// Extra guidance from the human, added to its instructions.
    pub instructions: Option<String>,
}

impl Default for AmbassadorConfig {
    fn default() -> Self {
        Self {
            engine: Engine::Claude,
            command: None,
            model: None,
            timeout_secs: 60,
            max_concurrent: 2,
            send_replies: true,
            instructions: None,
        }
    }
}

/// The coding agent a headless ambassador runs to judge a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Engine {
    #[default]
    Claude,
    Codex,
}

impl AmbassadorConfig {
    /// The executable to run.
    pub fn command(&self) -> &str {
        match (&self.command, self.engine) {
            (Some(c), _) => c,
            (None, Engine::Claude) => "claude",
            (None, Engine::Codex) => "codex",
        }
    }

    /// The model to ask for, if any.
    pub fn model(&self) -> Option<&str> {
        match (&self.model, self.engine) {
            (Some(m), _) => Some(m),
            (None, Engine::Claude) => Some("sonnet"),
            (None, Engine::Codex) => None,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ProjectError {
    #[error("no {FILE_NAME} found in {0} or any folder above it")]
    NotFound(PathBuf),
    #[error("cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{path} is not a valid Noosphere project config: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
}

impl ProjectConfig {
    pub fn display_name(&self) -> String {
        self.name
            .clone()
            .unwrap_or_else(|| self.participant.to_string())
    }

    pub fn load(path: &Path) -> Result<Self, ProjectError> {
        let text = std::fs::read_to_string(path).map_err(|source| ProjectError::Read {
            path: path.to_owned(),
            source,
        })?;
        let mut cfg: Self = serde_json::from_str(&text).map_err(|source| ProjectError::Parse {
            path: path.to_owned(),
            source,
        })?;
        cfg.dir = path.parent().map(Path::to_path_buf);
        Ok(cfg)
    }

    /// Searches `start` and its ancestors for the project file, up to the
    /// repository root (the first folder holding `.git`, a folder or a
    /// worktree's file) or the home folder, whichever comes first. A file
    /// another user could have written is ignored, with a note on stderr:
    /// it names the ambassador's command and the node's socket, so one
    /// planted in a shared parent such as `/tmp` must not be taken.
    pub fn find(start: &Path) -> Result<(PathBuf, Self), ProjectError> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        Self::find_below(start, home.as_deref())
    }

    fn find_below(start: &Path, home: Option<&Path>) -> Result<(PathBuf, Self), ProjectError> {
        for dir in start.ancestors() {
            let candidate = dir.join(FILE_NAME);
            if candidate.is_file() {
                if let Err(why) = noosphere_transport::private::written_only_by_me(&candidate) {
                    eprintln!("noosphere: ignoring {}: {why}", candidate.display());
                    break;
                }
                let cfg = Self::load(&candidate)?;
                return Ok((candidate, cfg));
            }
            if dir.join(".git").exists() || home == Some(dir) {
                break;
            }
        }
        Err(ProjectError::NotFound(start.to_owned()))
    }
}

fn config_home() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".config")))
}

/// The user layer, if the file exists and parses. A broken file is reported
/// on stderr and ignored, so it cannot stop a session.
pub fn user_layer() -> Option<PartialConfig> {
    let path = config_home()?.join("noosphere").join("user.json");
    let text = std::fs::read_to_string(&path).ok()?;
    match serde_json::from_str(&text) {
        Ok(p) => Some(p),
        Err(e) => {
            eprintln!("noosphere: ignoring {}: {e}", path.display());
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_config_in_a_parent_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE_NAME),
            r#"{"participant": "alice", "repo": "github.com/alice/retry",
                "settings": {"participate": true}}"#,
        )
        .unwrap();
        let deep = dir.path().join("src").join("deep");
        std::fs::create_dir_all(&deep).unwrap();
        let (path, cfg) = ProjectConfig::find(&deep).unwrap();
        assert_eq!(path, dir.path().join(FILE_NAME));
        assert_eq!(cfg.participant.as_str(), "alice");
        assert_eq!(cfg.settings.participate, Some(true));
        assert_eq!(cfg.display_name(), "alice");
        assert_eq!(cfg.ambassador, AmbassadorConfig::default());
    }

    const CONFIG: &str = r#"{"participant": "alice"}"#;

    #[test]
    fn the_search_stops_at_the_repository_root() {
        let dir = tempfile::tempdir().unwrap();
        // A config above the repository, as one planted in a shared parent.
        std::fs::write(dir.path().join(FILE_NAME), CONFIG).unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(repo.join("src/deep")).unwrap();
        assert!(matches!(
            ProjectConfig::find_below(&repo.join("src/deep"), None),
            Err(ProjectError::NotFound(_))
        ));
        // A worktree's or submodule's `.git` file is a root too.
        let wt = dir.path().join("worktree");
        std::fs::create_dir_all(wt.join("src")).unwrap();
        std::fs::write(wt.join(".git"), "gitdir: /elsewhere/.git/worktrees/wt\n").unwrap();
        assert!(ProjectConfig::find_below(&wt.join("src"), None).is_err());
        // The documented place, the repository root, is found from a subfolder.
        std::fs::write(repo.join(FILE_NAME), CONFIG).unwrap();
        let (path, _) = ProjectConfig::find_below(&repo.join("src/deep"), None).unwrap();
        assert_eq!(path, repo.join(FILE_NAME));
    }

    #[test]
    fn the_search_stops_at_home() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE_NAME), CONFIG).unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(home.join("scratch")).unwrap();
        assert!(ProjectConfig::find_below(&home.join("scratch"), Some(&home)).is_err());
        assert!(ProjectConfig::find_below(&home.join("scratch"), None).is_ok());
    }

    #[test]
    fn a_config_others_can_write_is_ignored() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(FILE_NAME);
        std::fs::write(&p, CONFIG).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o666)).unwrap();
        assert!(matches!(
            ProjectConfig::find_below(dir.path(), None),
            Err(ProjectError::NotFound(_))
        ));
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(ProjectConfig::find_below(dir.path(), None).is_ok());
    }

    #[test]
    fn typos_are_errors() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(FILE_NAME);
        std::fs::write(&p, r#"{"participant": "a", "setings": {}}"#).unwrap();
        assert!(matches!(
            ProjectConfig::load(&p),
            Err(ProjectError::Parse { .. })
        ));
    }
}
