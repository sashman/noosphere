//! What a run Noosphere starts to read a project may see. The headless
//! ambassador and a hosted factory's judge get no file tools of their own:
//! they read through `noosphere-mcp --read-only`, which answers only from
//! the set of files made here, so a hidden file cannot be read however the
//! run is talked to. A hidden file and a missing one look the same.
//!
//! Hidden, in this order of strength:
//! - the built-in list ([`BUILT_IN`]): secrets, keys and `.git`, always;
//! - the `read-ignore` setting, every layer's patterns together;
//! - `.noosphereignore` files in the project, in `.gitignore` syntax, where
//!   `!` shows again what a `.gitignore` hid (but never what the two above
//!   hide);
//! - what git ignores, unless `read-gitignore` is false.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use ignore::gitignore::{Gitignore, GitignoreBuilder};

/// The file a project names what it hides in.
pub const IGNORE_FILE: &str = ".noosphereignore";

/// Always hidden, whatever the settings and `.noosphereignore` say.
pub const BUILT_IN: &[&str] = &[
    // No trailing slash: in a worktree or submodule `.git` is a file
    // naming a path outside the project.
    ".git",
    ".env",
    ".env.*",
    ".envrc",
    "*.pem",
    "*.key",
    "*.p12",
    "*.pfx",
    "*.jks",
    "*.keystore",
    "*.kdbx",
    "id_rsa*",
    "id_dsa*",
    "id_ecdsa*",
    "id_ed25519*",
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".pgpass",
    ".git-credentials",
    ".aws/",
    ".ssh/",
    ".gnupg/",
    ".docker/config.json",
    ".kube/",
    "kubeconfig*",
    "credentials.json",
    "*-credentials.json",
    "service-account*.json",
    "*.p8",
    "*.age",
    ".vault-token",
    "secrets.json",
    "secrets.yaml",
    "secrets.yml",
    "secrets.toml",
    "secrets.env",
    "*.tfstate",
    "*.tfstate.*",
    "*.tfvars",
    "*.tfvars.json",
    ".terraform/",
    ".claude/settings.local.json",
    // What a project hides would say where its secrets are.
    ".noosphereignore",
    "node-key*",
];

/// Most files a project may show; past this the rest are hidden, and the
/// run is told the list was cut.
pub const MAX_FILES: usize = 200_000;
/// Largest file read or searched whole.
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;

/// The rules, from the resolved settings.
#[derive(Debug, Clone)]
pub struct ReadRules {
    /// `read-ignore`: hide-only patterns.
    pub patterns: Vec<String>,
    /// `read-gitignore`.
    pub gitignore: bool,
}

impl Default for ReadRules {
    fn default() -> Self {
        Self {
            patterns: Vec::new(),
            gitignore: true,
        }
    }
}

/// The files of one project a run may read, made once per run.
#[derive(Debug)]
pub struct Readable {
    root: PathBuf,
    files: BTreeSet<String>,
    /// Whether [`MAX_FILES`] cut the list.
    pub cut: bool,
}

/// What a read or search found.
#[derive(Debug, PartialEq)]
pub enum Found {
    Text(String),
    /// Hidden or missing: the run is told only that there is no such file.
    NotFound,
    /// Shown, but not text, or too large to read.
    NotText,
}

fn hiding(root: &Path, patterns: &[&str]) -> Result<Gitignore, String> {
    let mut b = GitignoreBuilder::new(root);
    for p in patterns {
        b.add_line(None, p).map_err(|e| format!("{p:?}: {e}"))?;
    }
    b.build().map_err(|e| e.to_string())
}

impl Readable {
    /// Lists what `root` shows under `rules`. Links are never followed, nor
    /// shown.
    pub fn scan(root: &Path, rules: &ReadRules) -> Result<Self, String> {
        let root = root
            .canonicalize()
            .map_err(|e| format!("{}: {e}", root.display()))?;
        let built_in = hiding(&root, BUILT_IN)?;
        let set: Vec<&str> = rules.patterns.iter().map(String::as_str).collect();
        let settings = hiding(&root, &set)?;
        let hidden = move |path: &Path, dir: bool| {
            built_in.matched_path_or_any_parents(path, dir).is_ignore()
                || settings.matched_path_or_any_parents(path, dir).is_ignore()
        };
        let walk = ignore::WalkBuilder::new(&root)
            .hidden(false)
            .parents(false)
            .ignore(false)
            .git_ignore(rules.gitignore)
            .git_exclude(rules.gitignore)
            .git_global(false)
            .require_git(false)
            .follow_links(false)
            .add_custom_ignore_filename(IGNORE_FILE)
            .filter_entry({
                let hidden = hidden.clone();
                move |e| {
                    let dir = e.file_type().is_some_and(|t| t.is_dir());
                    e.depth() == 0 || !hidden(e.path(), dir)
                }
            })
            .build();
        let mut files = BTreeSet::new();
        let mut cut = false;
        for entry in walk {
            let Ok(entry) = entry else { continue };
            if !entry.file_type().is_some_and(|t| t.is_file()) {
                continue;
            }
            if hidden(entry.path(), false) {
                continue;
            }
            let Ok(rel) = entry.path().strip_prefix(&root) else {
                continue;
            };
            let Some(rel) = to_key(rel) else { continue };
            if files.len() >= MAX_FILES {
                cut = true;
                break;
            }
            files.insert(rel);
        }
        Ok(Self { root, files, cut })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// How many files it shows.
    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The shown path a run asked for, as the key it is listed under:
    /// relative to the root, `/`-separated. `None` for anything not shown.
    pub fn shown(&self, asked: &str) -> Option<&str> {
        let p = Path::new(asked.trim());
        let rel = if p.is_absolute() {
            p.strip_prefix(&self.root).ok()?
        } else {
            p
        };
        let key = to_key(rel)?;
        self.files.get(&key).map(String::as_str)
    }

    /// Whether `asked` names something that exists under the root but is
    /// not shown: for the audit, never for the run.
    pub fn hides(&self, asked: &str) -> bool {
        if self.shown(asked).is_some() {
            return false;
        }
        let p = Path::new(asked.trim());
        let full = if p.is_absolute() {
            p.to_path_buf()
        } else {
            self.root.join(p)
        };
        full.symlink_metadata().is_ok()
    }

    /// Reads a shown file, lines `offset` (from 1) for `limit` lines.
    pub fn read(&self, asked: &str, offset: usize, limit: usize) -> Found {
        let Some(key) = self.shown(asked) else {
            return Found::NotFound;
        };
        let Some(text) = self.text(key) else {
            return Found::NotText;
        };
        let start = offset.max(1) - 1;
        let mut out = String::new();
        for (i, line) in text.lines().enumerate().skip(start).take(limit.max(1)) {
            out.push_str(&format!("{:>6}\t{}\n", i + 1, line));
        }
        Found::Text(out)
    }

    /// Shown files matching a glob (`**/*.rs`), or all of them.
    pub fn glob(&self, pattern: Option<&str>) -> Result<Vec<&str>, String> {
        let matcher = match pattern.map(str::trim).filter(|p| !p.is_empty()) {
            Some(p) => Some(
                globset::GlobBuilder::new(p)
                    .literal_separator(true)
                    .build()
                    .map_err(|e| e.to_string())?
                    .compile_matcher(),
            ),
            None => None,
        };
        Ok(self
            .files
            .iter()
            .filter(|f| matcher.as_ref().is_none_or(|m| m.is_match(f.as_str())))
            .map(String::as_str)
            .collect())
    }

    /// Lines matching `pattern` in shown text files (those matching `glob`
    /// if given), as `path:line: text`, at most `max`.
    pub fn grep(
        &self,
        pattern: &str,
        glob: Option<&str>,
        max: usize,
    ) -> Result<Vec<String>, String> {
        let re = regex_lite::Regex::new(pattern).map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for key in self.glob(glob)? {
            let Some(text) = self.text(key) else { continue };
            for (i, line) in text.lines().enumerate() {
                if re.is_match(line) {
                    let line: String = line.chars().take(300).collect();
                    out.push(format!("{key}:{}: {line}", i + 1));
                    if out.len() >= max {
                        return Ok(out);
                    }
                }
            }
        }
        Ok(out)
    }

    /// A shown file's text, if it is text and not too large. Opened by its
    /// listed path one folder at a time, refusing a link put in place of
    /// the file or any folder above it since the list was made.
    fn text(&self, key: &str) -> Option<String> {
        let file = open_beneath(&self.root, key).ok()?;
        let meta = file.metadata().ok()?;
        if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(MAX_FILE_BYTES).read_to_end(&mut bytes).ok()?;
        if bytes.iter().take(8192).any(|b| *b == 0) {
            return None;
        }
        String::from_utf8(bytes).ok()
    }
}

/// Opens `key` under `root` without following a link at any step, so
/// nothing swapped in since the scan leads outside the project. Non-blocking,
/// so a pipe put there cannot hang the run; the caller reads only a
/// regular file.
fn open_beneath(root: &Path, key: &str) -> std::io::Result<std::fs::File> {
    use rustix::fs::{CWD, Mode, OFlags, openat};
    let dir_flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let mut dir = openat(CWD, root, dir_flags, Mode::empty())?;
    let mut parts = key.split('/').peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
            return Ok(openat(&dir, part, flags, Mode::empty())?.into());
        }
        dir = openat(&dir, part, dir_flags | OFlags::NOFOLLOW, Mode::empty())?;
    }
    Err(std::io::ErrorKind::NotFound.into())
}

/// A relative path as a key, or `None` if it climbs out (`..`) or is empty.
fn to_key(rel: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for c in rel.components() {
        match c {
            Component::Normal(s) => parts.push(s.to_str()?.to_owned()),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let w = |p: &str, s: &str| {
            let p = d.path().join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, s).unwrap();
        };
        w("src/main.rs", "fn main() {}\n// payments retry\n");
        w("src/secret/plan.md", "acquisition target\n");
        w("docs/guide.md", "how to retry\n");
        w(".env", "TOKEN=abc\n");
        w("config/prod.pem", "-----BEGIN\n");
        w(".git/config", "[core]\n");
        w("target/out.txt", "built\n");
        w(".gitignore", "target/\n");
        w("notes/private.md", "salary\n");
        w(".noosphereignore", "src/secret/\n");
        d
    }

    fn files(r: &Readable) -> Vec<&str> {
        r.glob(None).unwrap()
    }

    #[test]
    fn hides_built_ins_settings_noosphereignore_and_gitignore() {
        let d = project();
        let rules = ReadRules {
            patterns: vec!["notes/".into()],
            gitignore: true,
        };
        let r = Readable::scan(d.path(), &rules).unwrap();
        assert_eq!(
            files(&r),
            vec![".gitignore", "docs/guide.md", "src/main.rs"],
            "only what no rule hides"
        );
        for hidden in [
            ".env",
            "config/prod.pem",
            ".git/config",
            "src/secret/plan.md",
            "notes/private.md",
            "target/out.txt",
            ".noosphereignore",
        ] {
            assert_eq!(r.read(hidden, 1, 100), Found::NotFound, "{hidden}");
            assert!(r.hides(hidden), "{hidden} is audited as hidden");
        }
        assert!(!r.hides("no/such/file"));
    }

    #[test]
    fn a_path_cannot_climb_or_go_around() {
        let d = project();
        let r = Readable::scan(d.path(), &ReadRules::default()).unwrap();
        for asked in [
            "../etc/passwd",
            "src/../.env",
            "./src/secret/plan.md",
            "/etc/passwd",
        ] {
            assert_eq!(r.read(asked, 1, 10), Found::NotFound, "{asked}");
        }
        let abs = r.root().join("src/main.rs");
        assert!(matches!(
            r.read(abs.to_str().unwrap(), 1, 10),
            Found::Text(_)
        ));
        assert!(matches!(r.read("./src/main.rs", 1, 10), Found::Text(_)));
    }

    #[test]
    fn links_are_not_followed_or_shown() {
        let d = project();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("x.txt"), "outside\n").unwrap();
        std::os::unix::fs::symlink(outside.path().join("x.txt"), d.path().join("link.txt"))
            .unwrap();
        std::os::unix::fs::symlink(d.path().join(".env"), d.path().join("env.txt")).unwrap();
        std::os::unix::fs::symlink(outside.path(), d.path().join("linked-dir")).unwrap();
        let r = Readable::scan(d.path(), &ReadRules::default()).unwrap();
        for asked in ["link.txt", "env.txt", "linked-dir/x.txt"] {
            assert_eq!(r.read(asked, 1, 10), Found::NotFound, "{asked}");
        }
        assert!(r.grep("outside|TOKEN", None, 10).unwrap().is_empty());
    }

    #[test]
    fn a_file_swapped_for_a_link_after_the_scan_is_refused() {
        let d = project();
        let r = Readable::scan(d.path(), &ReadRules::default()).unwrap();
        std::fs::remove_file(d.path().join("docs/guide.md")).unwrap();
        std::os::unix::fs::symlink(d.path().join(".env"), d.path().join("docs/guide.md")).unwrap();
        assert_eq!(r.read("docs/guide.md", 1, 10), Found::NotText);
    }

    #[test]
    fn a_folder_swapped_for_a_link_after_the_scan_is_refused() {
        let d = project();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("guide.md"), "outside secret\n").unwrap();
        let r = Readable::scan(d.path(), &ReadRules::default()).unwrap();
        std::fs::remove_dir_all(d.path().join("docs")).unwrap();
        std::os::unix::fs::symlink(outside.path(), d.path().join("docs")).unwrap();
        assert_eq!(r.read("docs/guide.md", 1, 10), Found::NotText);
        assert!(r.grep("outside", None, 10).unwrap().is_empty());
    }

    #[test]
    fn infrastructure_secrets_and_a_worktree_git_file_are_hidden() {
        let d = tempfile::tempdir().unwrap();
        let w = |p: &str, s: &str| {
            let p = d.path().join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, s).unwrap();
        };
        let secret = [
            "prod.tfvars",
            "env/prod.auto.tfvars",
            ".terraform/terraform.tfstate",
            ".terraform/providers/x/creds",
            ".vault-token",
            "service-account-x.json",
            "deploy/gcp-credentials.json",
            ".kube/cache/token",
            "kubeconfig-prod",
            "AuthKey_X.p8",
            "keys.age",
            "secrets.yaml",
            // A worktree's or submodule's `.git` is a file.
            ".git",
        ];
        for p in secret {
            w(p, "gitdir: /home/someone/elsewhere\n");
        }
        w("main.tf", "resource {}\n");
        w("src/secrets.rs", "fn redact() {}\n");
        let rules = ReadRules {
            patterns: vec![],
            gitignore: false,
        };
        let r = Readable::scan(d.path(), &rules).unwrap();
        assert_eq!(files(&r), vec!["main.tf", "src/secrets.rs"]);
        for p in secret {
            assert!(r.hides(p), "{p}");
        }
    }

    #[test]
    fn noosphereignore_can_show_what_git_hides_but_not_a_built_in() {
        let d = project();
        std::fs::write(
            d.path().join(".noosphereignore"),
            "src/secret/\n!target/\n!.env\n",
        )
        .unwrap();
        let r = Readable::scan(d.path(), &ReadRules::default()).unwrap();
        assert!(r.shown("target/out.txt").is_some());
        assert!(r.shown(".env").is_none());
    }

    #[test]
    fn an_allow_list_shows_only_what_it_names() {
        let d = project();
        std::fs::write(d.path().join(".noosphereignore"), "/*\n!/docs/\n").unwrap();
        let r = Readable::scan(d.path(), &ReadRules::default()).unwrap();
        assert_eq!(files(&r), vec!["docs/guide.md"]);
    }

    #[test]
    fn without_gitignore_what_git_hides_is_shown() {
        let d = project();
        let rules = ReadRules {
            patterns: vec![],
            gitignore: false,
        };
        let r = Readable::scan(d.path(), &rules).unwrap();
        assert!(r.shown("target/out.txt").is_some());
    }

    #[test]
    fn grep_and_glob_see_only_shown_files() {
        let d = project();
        let r = Readable::scan(d.path(), &ReadRules::default()).unwrap();
        let hits = r.grep("retry|acquisition|salary|TOKEN", None, 50).unwrap();
        assert_eq!(hits.len(), 3, "{hits:?}");
        assert!(
            hits.iter()
                .all(|h| !h.contains("acquisition") && !h.contains("TOKEN"))
        );
        assert_eq!(r.glob(Some("src/**")).unwrap(), vec!["src/main.rs"]);
        assert_eq!(
            r.grep("retry", Some("docs/*.md"), 50).unwrap(),
            vec!["docs/guide.md:1: how to retry"]
        );
    }
}
