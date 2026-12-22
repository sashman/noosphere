//! The integration setup scripts, run into scratch folders: paths they
//! cannot write into config safely are refused with a message naming them,
//! and what they write parses and runs the binary it names.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn integrations() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../integrations")
}

/// Fake `noosphere` and `noosphere-mcp` that record their arguments.
fn fake_bins(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    for b in ["noosphere", "noosphere-mcp"] {
        let p = dir.join(b);
        std::fs::write(
            &p,
            format!(
                "#!/bin/sh\necho \"$*\" >> \"{}\"\n",
                dir.join(format!("{b}.called")).display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }
}

fn run(script: &str, project: &Path, bins: &Path, scratch: &Path) -> Output {
    Command::new("sh")
        .arg(integrations().join(script))
        .arg(project)
        .env("NOOSPHERE_BIN_DIR", bins)
        .env("NOOSPHERE_SOCKET", scratch.join("node.sock"))
        .env("HOME", scratch)
        .output()
        .unwrap()
}

fn project(at: &Path, openrig: bool) {
    std::fs::create_dir_all(at).unwrap();
    let cfg = if openrig {
        r#"{"participant": "p", "openrig": {}}"#
    } else {
        r#"{"participant": "p"}"#
    };
    std::fs::write(at.join(".noosphere.json"), cfg).unwrap();
}

const SCRIPTS: [(&str, bool); 4] = [
    ("claude-code/setup-project.sh", false),
    ("codex/setup-project.sh", false),
    ("opencode/setup-project.sh", false),
    ("openrig/setup-seat.sh", true),
];

#[test]
fn unsafe_paths_are_refused_by_name() {
    let scratch = tempfile::tempdir().unwrap();
    let bins = scratch.path().join("bins");
    fake_bins(&bins);
    for name in ["a b", "a&b", "a|b", "a\"b", "a\\b", "a'b"] {
        for (script, openrig) in SCRIPTS {
            let dir = scratch.path().join(name);
            let _ = std::fs::remove_dir_all(&dir);
            project(&dir, openrig);
            let o = run(script, &dir, &bins, scratch.path());
            let err = String::from_utf8_lossy(&o.stderr);
            assert!(!o.status.success(), "{script} accepted {name:?}");
            assert!(
                err.contains("folder is") && err.contains(name),
                "{script} with {name:?}: {err}"
            );
            let written: Vec<_> = std::fs::read_dir(&dir)
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect();
            assert_eq!(written.len(), 1, "{script} wrote {written:?}");
        }
    }
    // The binaries' folder too.
    let spaced = scratch.path().join("my bins");
    fake_bins(&spaced);
    let dir = scratch.path().join("ok");
    project(&dir, false);
    let o = run(
        "claude-code/setup-project.sh",
        &dir,
        &spaced,
        scratch.path(),
    );
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("noosphere binary is"));
}

#[test]
fn what_they_write_parses_and_runs_the_binary() {
    let scratch = tempfile::tempdir().unwrap();
    let bins = scratch.path().join("bins");
    fake_bins(&bins);
    let bin = bins.join("noosphere");
    let mcp = bins.join("noosphere-mcp");
    for (script, openrig) in SCRIPTS {
        let dir = scratch
            .path()
            .join(script.split('/').next().unwrap())
            .join("proj-1.0_x+y");
        project(&dir, openrig);
        let o = run(script, &dir, &bins, scratch.path());
        assert!(
            o.status.success(),
            "{script}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        let json = |f: &str| -> serde_json::Value {
            serde_json::from_str(&std::fs::read_to_string(dir.join(f)).unwrap())
                .unwrap_or_else(|e| panic!("{script}: {f} does not parse: {e}"))
        };
        match script {
            "claude-code/setup-project.sh" | "openrig/setup-seat.sh" => {
                let m = json(".mcp.json");
                let s = &m["mcpServers"]["noosphere"];
                assert_eq!(s["command"], mcp.to_str().unwrap());
                assert_eq!(s["args"][1], dir.to_str().unwrap());
                json(".claude/settings.json");
            }
            "codex/setup-project.sh" => {
                json(".codex/hooks.json");
                let toml = std::fs::read_to_string(dir.join(".codex/config.toml")).unwrap();
                assert!(toml.contains(&format!("command = \"{}\"", mcp.display())));
                assert!(toml.contains(&format!("args = [\"--project\", \"{}\"]", dir.display())));
            }
            _ => {
                let o = json("opencode.json");
                assert_eq!(o["mcp"]["noosphere"]["command"][0], mcp.to_str().unwrap());
                let js =
                    std::fs::read_to_string(dir.join(".opencode/plugins/noosphere.js")).unwrap();
                assert!(js.contains(&format!("const BIN = \"{}\";", bin.display())));
            }
        }
    }
    // A hook command, run as Claude Code and Codex run it (by a shell),
    // runs the binary with its arguments.
    for (f, script) in [
        (".claude/settings.json", "claude-code"),
        (".codex/hooks.json", "codex"),
    ] {
        let dir = scratch.path().join(script).join("proj-1.0_x+y");
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(f)).unwrap()).unwrap();
        let cmd = v["hooks"]["Stop"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        assert!(cmd.starts_with(&format!("'{}' ", bin.display())), "{cmd}");
        let _ = std::fs::remove_file(bins.join("noosphere.called"));
        assert!(
            Command::new("sh")
                .arg("-c")
                .arg(cmd)
                .status()
                .unwrap()
                .success()
        );
        let called = std::fs::read_to_string(bins.join("noosphere.called")).unwrap();
        assert!(called.starts_with("hook stop"), "{called}");
    }
}
