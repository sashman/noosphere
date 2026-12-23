//! `noosphere identity` prints only lines that trust lists take, and
//! `noosphere trust check` refuses lists a node would refuse.

use std::process::{Command, Output};

fn identity(args: &[&str], user: &str) -> Output {
    let scratch = tempfile::tempdir().unwrap();
    let key = scratch.path().join("node-key");
    Command::new(env!("CARGO_BIN_EXE_noosphere"))
        .arg("identity")
        .args(if args.contains(&"--name") {
            &[][..]
        } else {
            &["--name", "desk"][..]
        })
        .arg("--key-file")
        .arg(&key)
        .args(args)
        .env("HOME", scratch.path())
        .env("XDG_CONFIG_HOME", scratch.path().join("config"))
        .env("USER", user)
        .env_remove("NOOSPHERE_PERSON")
        .output()
        .unwrap()
}

#[test]
fn names_a_trust_list_would_refuse_are_refused() {
    for person in ["a@b.io", "a b"] {
        let out = identity(&["--person", person], "ann");
        assert!(!out.status.success(), "{person:?} was taken");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("person and node names may use ASCII letters"),
            "{err}"
        );
        assert!(out.stdout.is_empty());
    }
    let out = identity(&["--person", "ann", "--name", "my desk"], "ann");
    assert!(!out.status.success());
}

#[test]
fn a_changed_user_name_is_reported_and_the_line_parses() {
    let out = identity(&[], "ann.lee@acme.io");
    assert!(out.status.success(), "{out:?}");
    let line = String::from_utf8(out.stdout).unwrap();
    assert!(line.trim_end().ends_with(" ann.lee desk"), "{line}");
    noosphere_node::TrustList::parse(&line, "test").unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains(r#"from $USER "ann.lee@acme.io""#), "{err}");

    let out = identity(&[], "ann");
    assert!(out.status.success());
    assert!(out.stderr.is_empty(), "{out:?}");
}

#[test]
fn trust_check_refuses_a_node_name_listed_twice() {
    let scratch = tempfile::tempdir().unwrap();
    let list = scratch.path().join("trusted-nodes");
    let mut text = String::new();
    // Each call makes its own key.
    for (person, name) in [("alice", "laptop"), ("bob", "desk")] {
        let out = identity(&["--person", person, "--name", name], "ann");
        text.push_str(&String::from_utf8(out.stdout).unwrap());
    }
    let check = |text: &str| {
        std::fs::write(&list, text).unwrap();
        Command::new(env!("CARGO_BIN_EXE_noosphere"))
            .args(["trust", "check"])
            .arg(&list)
            .output()
            .unwrap()
    };
    let out = check(&text);
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("2 nodes"));

    let out = identity(&["--person", "bob", "--name", "laptop"], "ann");
    text.push_str(&String::from_utf8(out.stdout).unwrap());
    let out = check(&text);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("line 3: node name laptop is listed twice (first on line 1)"),
        "{err}"
    );
}
