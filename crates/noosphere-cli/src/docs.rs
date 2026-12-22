//! The command-line reference page (`docs/reference/cli.md`), written from the
//! same definitions clap parses, so the page cannot drift from the binary.
//! `cargo test -p noosphere-cli` fails when the page is out of date;
//! `NOOSPHERE_UPDATE_DOCS=1 cargo test -p noosphere-cli -p noosphere-mcp cli_reference`
//! rewrites it. noosphere-mcp includes this file with `#[path]`, so it stays
//! free of anything but clap.

use std::fmt::Write;

/// Marks the part of the page each binary owns.
pub(crate) fn block_markers(bin: &str) -> (String, String) {
    (
        format!("<!-- generated: {bin} --help; do not edit by hand -->"),
        format!("<!-- end generated: {bin} -->"),
    )
}

/// The reference for one command tree, as Markdown.
pub(crate) fn reference(mut cmd: clap::Command) -> String {
    cmd.build();
    let mut out = String::new();
    let globals: Vec<&clap::Arg> = cmd
        .get_arguments()
        .filter(|a| a.is_global_set() && !a.is_hide_set())
        .collect();
    if !globals.is_empty() {
        out.push_str("Options every command takes:\n\n");
        for a in &globals {
            arg_line(&mut out, a);
        }
        out.push('\n');
    }
    command(&mut out, &cmd, &[cmd.get_name().to_string()], true);
    out
}

fn command(out: &mut String, cmd: &clap::Command, path: &[String], top: bool) {
    let name = path.join(" ");
    let _ = writeln!(out, "## `{name}`\n");
    if let Some(about) = cmd.get_long_about().or(cmd.get_about()) {
        let _ = writeln!(out, "{}\n", sentence(prose(&about.to_string())));
    }
    let usage = cmd.clone().render_usage().to_string();
    let usage = usage.trim_start_matches("Usage: ").trim();
    let _ = writeln!(out, "```text\n{usage}\n```\n");
    let args: Vec<&clap::Arg> = cmd
        .get_arguments()
        .filter(|a| !a.is_hide_set() && !(a.is_global_set() && !top) && !is_builtin(a))
        .filter(|a| !(top && a.is_global_set()))
        .collect();
    for a in &args {
        arg_line(out, a);
    }
    if !args.is_empty() {
        out.push('\n');
    }
    let subs: Vec<&clap::Command> = cmd
        .get_subcommands()
        .filter(|s| !s.is_hide_set() && s.get_name() != "help")
        .collect();
    if top && !subs.is_empty() {
        out.push_str("Commands:\n\n");
        for s in &subs {
            let about = s.get_about().map(|a| a.to_string()).unwrap_or_default();
            let _ = writeln!(
                out,
                "- [`{}`](#{}): {}",
                s.get_name(),
                anchor(&format!("{name} {}", s.get_name())),
                prose(first_line(&about))
            );
        }
        out.push('\n');
    }
    for s in subs {
        let mut p = path.to_vec();
        p.push(s.get_name().to_string());
        command(out, s, &p, false);
    }
}

/// clap's own `--help` and `--version`, not a command's option that happens
/// to be called `version` (`noosphere upgrade --version`).
fn is_builtin(a: &clap::Arg) -> bool {
    matches!(
        a.get_action(),
        clap::ArgAction::Help
            | clap::ArgAction::HelpShort
            | clap::ArgAction::HelpLong
            | clap::ArgAction::Version
    )
}

fn arg_line(out: &mut String, a: &clap::Arg) {
    let names = if a.is_positional() {
        let v = a
            .get_value_names()
            .and_then(|v| v.first().map(|s| s.to_string()))
            .unwrap_or_else(|| a.get_id().to_string().to_uppercase());
        format!("<{v}>")
    } else {
        let mut n = Vec::new();
        if let Some(s) = a.get_short() {
            n.push(format!("-{s}"));
        }
        if let Some(l) = a.get_long() {
            n.push(format!("--{l}"));
        }
        let mut n = n.join(", ");
        if a.get_action().takes_values() {
            let v = a
                .get_value_names()
                .map(|v| {
                    v.iter()
                        .map(|s| format!("<{s}>"))
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_else(|| format!("<{}>", a.get_id().to_string().to_uppercase()));
            n.push(' ');
            n.push_str(&v);
        }
        n
    };
    let help = a
        .get_long_help()
        .or(a.get_help())
        .map(|h| sentence(prose(&h.to_string())))
        .unwrap_or_default();
    let mut extra = Vec::new();
    if a.is_required_set() {
        extra.push("Required.".to_string());
    }
    let possible: Vec<String> = a
        .get_possible_values()
        .iter()
        .filter(|p| !p.is_hide_set())
        .map(|p| format!("`{}`", p.get_name()))
        .collect();
    if !possible.is_empty() && a.get_action().takes_values() {
        extra.push(format!("One of {}.", possible.join(", ")));
    }
    let defaults: Vec<String> = a
        .get_default_values()
        .iter()
        .map(|d| d.to_string_lossy().into_owned())
        .collect();
    if !defaults.is_empty() && a.get_action().takes_values() {
        extra.push(format!("Default `{}`.", defaults.join(",")));
    }
    if let Some(env) = a.get_env() {
        extra.push(format!("Also `${}`.", env.to_string_lossy()));
    }
    let tail = [help, extra.join(" ")]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if tail.is_empty() {
        let _ = writeln!(out, "- `{names}`");
    } else {
        let _ = writeln!(out, "- `{names}`: {tail}");
    }
}

/// Help text as one Markdown paragraph, safe to embed.
fn prose(s: &str) -> String {
    let joined = s.split_whitespace().collect::<Vec<_>>().join(" ");
    // Escape angle brackets outside code spans only; inside, Markdown shows them as they are.
    let mut out = String::with_capacity(joined.len());
    for (i, part) in joined.split('`').enumerate() {
        if i > 0 {
            out.push('`');
        }
        if i % 2 == 0 {
            out.push_str(&part.replace('<', "&lt;").replace('>', "&gt;"));
        } else {
            out.push_str(part);
        }
    }
    out
}

/// Ends a sentence that has no full stop, so the extras after it read.
fn sentence(s: String) -> String {
    match s.chars().last() {
        Some('.' | '!' | '?' | ':' | ')') | None => s,
        Some(_) => s + ".",
    }
}

fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or("")
}

/// mdBook's heading id for `## \`a b\``.
fn anchor(s: &str) -> String {
    s.to_lowercase().replace(' ', "-")
}

/// Checks the binary's block of `docs/reference/cli.md` (relative to the
/// crate at `manifest_dir`) against `cmd`; with `NOOSPHERE_UPDATE_DOCS` set,
/// rewrites it instead.
pub(crate) fn check_page(manifest_dir: &str, bin: &str, cmd: clap::Command) {
    let path = std::path::Path::new(manifest_dir).join("../../docs/reference/cli.md");
    let page = std::fs::read_to_string(&path).expect("docs/reference/cli.md");
    let want = splice(&page, bin, &reference(cmd));
    if std::env::var_os("NOOSPHERE_UPDATE_DOCS").is_some() {
        std::fs::write(&path, &want).expect("write docs/reference/cli.md");
        return;
    }
    assert!(
        page == want,
        "docs/reference/cli.md is out of date with {bin}'s flags. Run:\n  \
         NOOSPHERE_UPDATE_DOCS=1 cargo test -p noosphere-cli -p noosphere-mcp cli_reference"
    );
}

/// Puts `block` between the binary's markers in `page`, adding the markers at
/// the end if they are missing.
pub(crate) fn splice(page: &str, bin: &str, block: &str) -> String {
    let (start, end) = block_markers(bin);
    let body = format!("{start}\n\n{}\n{end}", block.trim_end());
    match (page.find(&start), page.find(&end)) {
        (Some(s), Some(e)) if e > s => {
            format!("{}{}{}", &page[..s], body, &page[e + end.len()..])
        }
        _ => format!("{}\n{}\n", page.trim_end(), body),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splice_replaces_only_its_own_block() {
        let page = "# CLI\n\nintro\n";
        let once = splice(page, "x", "one\n");
        let twice = splice(&once, "x", "two\n");
        assert!(twice.contains("two") && !twice.contains("one"));
        assert!(twice.starts_with("# CLI\n\nintro\n"));
        let both = splice(&twice, "y", "other\n");
        assert_eq!(splice(&both, "x", "two\n"), both);
    }
}
