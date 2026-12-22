//! Opening a page in the person's browser.

/// The program that opens a URL in the default browser here.
pub fn program() -> &'static str {
    if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    }
}

/// Opens `url` in the browser. When that cannot be started, says so on
/// stderr, so the person opens the address printed with it themselves.
pub fn open(url: &str) {
    let started = std::process::Command::new(program())
        .arg(url)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Err(e) = started {
        eprintln!(
            "Could not open the browser with {} ({e}); open {url} yourself.",
            program()
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_program_suits_the_system() {
        let expected = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        assert_eq!(super::program(), expected);
    }
}
