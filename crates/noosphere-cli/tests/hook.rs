//! The hook binary as a coding agent runs it: whatever it is given, it
//! must not break the session.

use std::io::Write;
use std::process::{Command, Output, Stdio};

/// Runs `noosphere hook session-start` in a scratch project with no node,
/// with `stdin` as the hook's input.
fn session_start(stdin: &str, headless: bool) -> Output {
    let scratch = tempfile::tempdir().unwrap();
    let project = scratch.path().join("project");
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::fs::write(
        project.join(".noosphere.json"),
        r#"{"participant": "probe", "settings": {"participate": true}}"#,
    )
    .unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_noosphere"));
    cmd.args(["hook", "session-start", "--agent", "claude"])
        .current_dir(&project)
        .env("CLAUDE_PROJECT_DIR", &project)
        .env("HOME", scratch.path())
        .env("XDG_CONFIG_HOME", scratch.path().join("config"))
        .env("XDG_RUNTIME_DIR", scratch.path().join("run"))
        .env("NOOSPHERE_SOCKET", scratch.path().join("no-node.sock"))
        .env_remove("NOOSPHERE_HEADLESS")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if headless {
        cmd.env("NOOSPHERE_HEADLESS", "1");
    }
    let mut child = cmd.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn input_that_is_not_json_exits_cleanly() {
    let out = session_start("not json", false);
    assert!(out.status.success(), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("not JSON"));
}

#[test]
fn a_headless_run_is_left_alone() {
    let input = r#"{"session_id": "s1", "cwd": "."}"#;
    // Outside a headless run the hook tells the session the node is down.
    let out = session_start(input, false);
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("not reachable"));
    // Inside one it says nothing and connects to nothing.
    let out = session_start(input, true);
    assert!(out.status.success(), "{out:?}");
    assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{out:?}");
}
