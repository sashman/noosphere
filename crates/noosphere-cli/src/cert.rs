//! `noosphere cert`: issue and read node certificates by hand, with the
//! organisation's signing key in a file. Enrollment (`noosphere enroll`)
//! issues them after a sign-in instead; this is for setting up, for tests,
//! and for an organisation with no identity provider yet.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use noosphere_node::NodeKey;
use noosphere_node::cert::{self, CertKind, CertRequest, NodeCert};

#[derive(clap::Subcommand, Debug)]
pub enum Command {
    /// Makes the organisation's signing key, if it has none at --signing-key,
    /// and prints the line every node's `--org-ca` file needs.
    Init {
        #[arg(long)]
        signing_key: PathBuf,
    },
    /// Signs a certificate for a node's key and prints it (JSON). Save it
    /// where the node's --cert points (by default next to its key, as
    /// node-key.cert).
    Issue {
        /// The organisation's signing key.
        #[arg(long)]
        signing_key: PathBuf,
        /// The node's name.
        #[arg(long)]
        node: String,
        /// The node's public key, as `noosphere identity` prints it first.
        #[arg(long)]
        key: String,
        /// The person the node belongs to; with --service, the team that
        /// owns it.
        #[arg(long)]
        subject: String,
        /// A service node (a CI runner, a cloud agent) that a team owns,
        /// rather than a person's.
        #[arg(long)]
        service: bool,
        /// An org node, which passes on what is addressed to others.
        #[arg(long)]
        org: bool,
        /// A group the subject is in. Repeat for more.
        #[arg(long = "group")]
        groups: Vec<String>,
        /// How long it is valid, in hours. Default 7 days for a person's
        /// node and 24 hours for a service node.
        #[arg(long)]
        hours: Option<u64>,
    },
    /// Says what a certificate is for, until when, and whether the
    /// organisation keys in --org-ca signed it.
    Show {
        file: PathBuf,
        #[arg(long)]
        org_ca: Option<PathBuf>,
    },
}

/// Default life of a person's node certificate.
pub const PERSON_HOURS: u64 = 7 * 24;
/// Default life of a service node's certificate.
pub const SERVICE_HOURS: u64 = 24;

pub fn run(command: &Command, default_org_ca: PathBuf) -> Result<()> {
    match command {
        Command::Init { signing_key } => {
            let existed = signing_key.exists();
            let key = NodeKey::load_or_create(signing_key)
                .with_context(|| format!("reading {}", signing_key.display()))?;
            if !existed {
                eprintln!(
                    "Made the organisation's signing key in {}. Keep it off the org node, \
                     readable only by whoever issues certificates.\nThe line for each node's org-ca file:",
                    signing_key.display()
                );
            }
            println!("{} organisation", key.public());
        }
        Command::Issue {
            signing_key,
            node,
            key,
            subject,
            service,
            org,
            groups,
            hours,
        } => {
            if !signing_key.exists() {
                bail!(
                    "{} holds no signing key; `noosphere cert init` makes one",
                    signing_key.display()
                );
            }
            let signer = NodeKey::load_or_create(signing_key)
                .with_context(|| format!("reading {}", signing_key.display()))?;
            let hours = hours.unwrap_or(if *service {
                SERVICE_HOURS
            } else {
                PERSON_HOURS
            });
            let now = cert::now_secs();
            let cert = cert::issue(
                &signer,
                CertRequest {
                    node: node.clone(),
                    key: key.clone(),
                    kind: if *service {
                        CertKind::Service
                    } else {
                        CertKind::Person
                    },
                    subject: subject.clone(),
                    groups: groups.clone(),
                    org: *org,
                    issued: now,
                    not_after: now + hours * 3600,
                },
            )
            .map_err(anyhow::Error::msg)?;
            println!("{}", serde_json::to_string_pretty(&cert)?);
        }
        Command::Show { file, org_ca } => {
            let cert = cert::read_cert(file).map_err(anyhow::Error::msg)?;
            let org_ca = org_ca.clone().unwrap_or(default_org_ca);
            println!("{}", describe(&cert, &org_ca));
        }
    }
    Ok(())
}

/// A few lines on `cert`, checked against the keys in `org_ca`.
pub fn describe(cert: &NodeCert, org_ca: &std::path::Path) -> String {
    let now = cert::now_secs();
    let who = cert::identity_of(cert);
    let mut out = format!(
        "Node {} ({}), key {}\n{}{}",
        cert.node,
        match cert.kind {
            CertKind::Person => format!("belongs to {}", cert.subject),
            CertKind::Service => format!("a service node owned by team {}", cert.subject),
        },
        cert.key,
        if cert.org { "An org node.\n" } else { "" },
        if cert.groups.is_empty() {
            String::new()
        } else {
            format!("Groups: {}\n", cert.groups.join(", "))
        },
    );
    out.push_str(&format!(
        "Its participants read as {}<participant>.\n",
        who.prefix()
    ));
    if now >= cert.not_after {
        out.push_str(&format!("Expired {} ago.\n", span(now - cert.not_after)));
    } else {
        out.push_str(&format!("Valid for {} more.\n", span(cert.not_after - now)));
    }
    match std::fs::read_to_string(org_ca)
        .map_err(|e| e.to_string())
        .and_then(|t| cert::parse_issuers(&t))
    {
        Ok(issuers) => match cert::verify_cert(cert, &issuers, now) {
            Ok(()) => out.push_str(&format!(
                "Signed by an organisation key in {}.",
                org_ca.display()
            )),
            Err(e) => out.push_str(&format!("Not trusted with {}: {e}.", org_ca.display())),
        },
        Err(e) => out.push_str(&format!("Not checked: {} ({e}).", org_ca.display())),
    }
    out
}

fn span(secs: u64) -> String {
    match secs {
        s if s < 120 => format!("{s} s"),
        s if s < 7200 => format!("{} min", s / 60),
        s if s < 172_800 => format!("{} h", s / 3600),
        s => format!("{} days", s / 86_400),
    }
}
