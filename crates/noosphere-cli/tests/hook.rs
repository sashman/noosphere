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

/// A trust list edit the node refused reaches the person through the hook,
/// as a `systemMessage` the agent does not see, once per session.
#[test]
fn a_refused_trust_list_is_shown_to_the_person_once() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    let project = dir.join("project");
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::fs::write(
        project.join(".noosphere.json"),
        r#"{"participant": "probe", "settings": {"participate": true}}"#,
    )
    .unwrap();
    let run = dir.join("run");
    std::fs::create_dir_all(&run).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let socket = dir.join("node.sock");
    let trust = dir.join("trusted-nodes");
    let noosphere = |args: &[&str]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_noosphere"));
        c.args(args)
            .env("HOME", dir)
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .env("XDG_RUNTIME_DIR", &run)
            .env("NOOSPHERE_SOCKET", &socket)
            .env_remove("NOOSPHERE_HEADLESS");
        c
    };
    let line = |person: &str, key: &str| {
        let out = noosphere(&[
            "identity",
            "--person",
            person,
            "--name",
            "alpha",
            "--key-file",
        ])
        .arg(dir.join(key))
        .output()
        .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    let mine = line("ann", "node-key");
    std::fs::write(&trust, &mine).unwrap();
    let mut node = noosphere(&[
        "node",
        "--name",
        "alpha",
        "--person",
        "ann",
        "--listen",
        "127.0.0.1:0",
    ])
    .args(["--reload-trust-every", "1", "--key-file"])
    .arg(dir.join("node-key"))
    .arg("--trust")
    .arg(&trust)
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .spawn()
    .unwrap();
    let hook = || {
        let mut child = noosphere(&["hook", "user-prompt-submit", "--agent", "claude"])
            .current_dir(&project)
            .env("CLAUDE_PROJECT_DIR", &project)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(br#"{"session_id": "s1", "prompt": "hi"}"#)
            .unwrap();
        let out = child.wait_with_output().unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    let result = std::panic::catch_unwind(|| {
        // Up, and nothing to say.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !socket.exists() {
            assert!(std::time::Instant::now() < deadline, "node did not start");
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(!hook().contains("systemMessage"));
        // Another person's node under the same name: the node refuses the edit.
        std::fs::write(&trust, mine.clone() + &line("bob", "bob-key")).unwrap();
        let mut said = String::new();
        while !said.contains("systemMessage") {
            assert!(std::time::Instant::now() < deadline, "never said: {said}");
            std::thread::sleep(std::time::Duration::from_millis(300));
            said = hook();
        }
        let v: serde_json::Value = serde_json::from_str(said.trim()).unwrap();
        let note = v["systemMessage"].as_str().unwrap();
        assert!(note.contains("node name alpha is listed twice"), "{note}");
        assert!(note.contains("noosphere trust check"), "{note}");
        // Said once for the session.
        assert!(!hook().contains("systemMessage"));
    });
    let _ = node.kill();
    let _ = node.wait();
    if let Err(e) = result {
        std::panic::resume_unwind(e);
    }
}
