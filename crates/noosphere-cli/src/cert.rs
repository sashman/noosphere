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
        #[command(flatten)]
        signer: SignerArgs,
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
    /// Revokes certificates: every one issued until now for the person or
    /// team, node or key named (all that are given must match). Appends the
    /// signed revocation to --to; an org node run with `--revocations` on
    /// that file passes it on, and links on what it covers close
    /// everywhere. Enrolling again afterwards gets a new certificate.
    Revoke {
        #[command(flatten)]
        signer: SignerArgs,
        /// A person (`ann`) or, for service nodes, `team:<team>`.
        #[arg(long)]
        subject: Option<String>,
        #[arg(long)]
        node: Option<String>,
        /// A node's public key, as for a stolen key.
        #[arg(long)]
        key: Option<String>,
        #[arg(long, default_value = "")]
        reason: String,
        /// The revocations file the org node reads.
        #[arg(long)]
        to: PathBuf,
    },
    /// Signs stdin with the key file and prints the signature in base64: a
    /// signer command for another machine that holds the key, as
    /// `["ssh","admin-box","noosphere","cert","sign","--signing-key",…]`.
    Sign {
        #[arg(long)]
        signing_key: PathBuf,
    },
    /// Says what a certificate is for, until when, and whether the
    /// organisation keys in --org-ca signed it.
    Show {
        file: PathBuf,
        #[arg(long)]
        org_ca: Option<PathBuf>,
    },
}

/// The organisation's signing key: a file, or a command that signs with a
/// key kept in a KMS or on a hardware key.
#[derive(clap::Args, Debug)]
pub struct SignerArgs {
    /// The signing key file (`noosphere cert init`).
    #[arg(long, conflicts_with = "signer_command")]
    signing_key: Option<PathBuf>,
    /// A command that reads the bytes to sign on stdin and prints the
    /// Ed25519 signature, as a JSON array: `["aws","kms","sign",…]`.
    #[arg(long, requires = "public_key")]
    signer_command: Option<String>,
    /// The signer's public key, as in org-ca or PEM; a file or the key.
    #[arg(long)]
    public_key: Option<String>,
}

impl SignerArgs {
    pub fn open(&self) -> Result<Box<dyn cert::Signer>> {
        match (&self.signing_key, &self.signer_command) {
            (Some(path), _) => Ok(Box::new(read_signing_key(path)?)),
            (None, Some(command)) => {
                let command: Vec<String> = serde_json::from_str(command)
                    .context("--signer-command is a JSON array of strings")?;
                let public = self.public_key.as_deref().unwrap_or_default();
                let public = std::fs::read_to_string(public).unwrap_or_else(|_| public.to_owned());
                Ok(Box::new(
                    cert::CommandSigner::new(command, &public).map_err(anyhow::Error::msg)?,
                ))
            }
            (None, None) => bail!("give --signing-key or --signer-command"),
        }
    }
}

/// The signing key in `path`, which must exist.
pub fn read_signing_key(path: &std::path::Path) -> Result<NodeKey> {
    if !path.exists() {
        bail!(
            "{} holds no signing key; `noosphere cert init --signing-key {0}` makes one",
            path.display()
        );
    }
    NodeKey::load_or_create(path).with_context(|| format!("reading {}", path.display()))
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
            signer,
            node,
            key,
            subject,
            service,
            org,
            groups,
            hours,
        } => {
            let signer = signer.open()?;
            let hours = hours.unwrap_or(if *service {
                SERVICE_HOURS
            } else {
                PERSON_HOURS
            });
            let now = cert::now_secs();
            let cert = cert::issue(
                signer.as_ref(),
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
        Command::Revoke {
            signer,
            subject,
            node,
            key,
            reason,
            to,
        } => {
            let signer = signer.open()?;
            // A second later than now, so a certificate issued this second
            // is covered too.
            let r = cert::revoke(
                signer.as_ref(),
                subject.clone(),
                node.clone(),
                key.clone(),
                cert::now_secs() + 1,
                reason,
            )
            .map_err(anyhow::Error::msg)?;
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(to)
                .with_context(|| format!("opening {}", to.display()))?;
            std::io::Write::write_all(&mut file, (serde_json::to_string(&r)? + "\n").as_bytes())?;
            eprintln!(
                "Revoked; appended to {}. The org node passes it on at its next trust reload.",
                to.display()
            );
        }
        Command::Sign { signing_key } => {
            use base64::Engine;
            let key = read_signing_key(signing_key)?;
            let mut message = Vec::new();
            std::io::Read::read_to_end(&mut std::io::stdin(), &mut message)?;
            let sig = cert::Signer::sign(&key, &message).map_err(anyhow::Error::msg)?;
            // Padded, as KMS tools print it.
            let raw = base64::engine::general_purpose::STANDARD_NO_PAD.decode(sig)?;
            println!("{}", base64::engine::general_purpose::STANDARD.encode(raw));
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
