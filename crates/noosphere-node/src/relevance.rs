//! The relevance check: decides whether an envelope reaches a participant.
//!
//! The node calls it once per candidate participant. The default
//! implementation runs the cheap stages from the design (rules, structural
//! overlap, keywords) and skips any stage the candidate's config turns off.
//! Embeddings and model triage are not implemented yet; asking for them is
//! accepted and ignored.

use std::collections::BTreeSet;

use noosphere_core::config::RelevanceStage;
use noosphere_core::{Config, Envelope, Presence};

/// What a candidate participant has made known: its presence and the
/// envelopes it has published recently, newest first.
pub struct Profile<'a> {
    pub presence: &'a Presence,
    pub published: &'a [&'a Envelope],
}

/// The outcome of checking one envelope against one candidate.
#[derive(Debug, Clone, PartialEq)]
pub struct Scored {
    /// From 0 to 1.
    pub score: f32,
    /// Plain reasons, such as "same repo: github.com/bob/api".
    pub reasons: Vec<String>,
}

/// A relevance check. Replaceable as a whole.
pub trait Relevance: Send + Sync {
    /// Scores `envelope` for the candidate. `None` means a rule excluded
    /// it outright, whatever the score would have been.
    fn score(
        &self,
        envelope: &Envelope,
        candidate: &Profile<'_>,
        config: &Config,
    ) -> Option<Scored>;
}

/// The default check: stages 1 to 3.
#[derive(Debug, Clone)]
pub struct Staged {
    /// Score for working in the same repository.
    pub same_repo: f32,
    /// Score for depending on the repository the work is in.
    pub uses_repo: f32,
    /// Score for touching overlapping paths in the same repository.
    pub path_overlap: f32,
    /// Score for each shared concern.
    pub shared_concern: f32,
    /// Score per shared term in summaries and concerns.
    pub strong_term: f32,
    /// Score per shared term found only in longer text such as plans.
    pub weak_term: f32,
    /// Most the keyword stage can add.
    pub keyword_cap: f32,
}

impl Default for Staged {
    fn default() -> Self {
        Self {
            same_repo: 0.3,
            uses_repo: 0.3,
            path_overlap: 0.3,
            shared_concern: 0.3,
            strong_term: 0.2,
            weak_term: 0.05,
            keyword_cap: 0.6,
        }
    }
}

/// The parts of an envelope or profile the stages look at.
#[derive(Default)]
struct Facets {
    repos: BTreeSet<String>,
    /// Repositories depended on, from presence.
    uses: BTreeSet<String>,
    /// (repo, path) pairs; repo may be empty when not given.
    paths: BTreeSet<(String, String)>,
    concerns: BTreeSet<String>,
    strong: BTreeSet<String>,
    weak: BTreeSet<String>,
}

fn str_field<'a>(v: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(|x| x.as_str())
}

fn str_list(v: &serde_json::Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// Reduces the usual spellings of a repository to one form, so that
/// `https://github.com/bob/api.git`, `git@github.com:bob/api` and
/// `github.com/bob/api` all match.
fn norm_repo(r: &str) -> String {
    let mut r = r.trim().to_lowercase();
    for scheme in ["https://", "http://", "ssh://", "git://"] {
        if let Some(rest) = r.strip_prefix(scheme) {
            r = rest.to_owned();
        }
    }
    if let Some(rest) = r.strip_prefix("git@") {
        r = rest.replacen(':', "/", 1);
    }
    r.trim_end_matches('/').trim_end_matches(".git").to_owned()
}

fn norm_path(p: &str) -> String {
    p.trim()
        .trim_start_matches("./")
        .trim_start_matches('/')
        .to_owned()
}

const STOPWORDS: &[&str] = &[
    "the",
    "and",
    "for",
    "with",
    "that",
    "this",
    "from",
    "into",
    "onto",
    "will",
    "about",
    "add",
    "adds",
    "added",
    "use",
    "uses",
    "using",
    "make",
    "new",
    "build",
    "building",
    "should",
    "then",
    "than",
    "when",
    "where",
    "which",
    "while",
    "also",
    "are",
    "was",
    "were",
    "has",
    "have",
    "had",
    "its",
    "our",
    "your",
    "their",
    "them",
    "they",
    "not",
    "but",
    "all",
    "any",
    "can",
    "each",
    "per",
    "via",
    "out",
    "off",
    "over",
    "under",
    "step",
    "steps",
    "first",
    "second",
    "next",
    "plan",
    "implement",
    "implementation",
    "update",
    "change",
    "changes",
    "file",
    "files",
    "code",
    "test",
    "tests",
    "support",
    "existing",
    "create",
    "write",
];

/// Lowercase words of three letters or more, minus stopwords, with a plural
/// "s" stripped. Crude on purpose: it is the cheap stage.
fn terms(text: &str, into: &mut BTreeSet<String>) {
    for word in text
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
    {
        if word.len() < 3 || word.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let plain = word.chars().all(|c| c.is_alphabetic());
        let word = match word.strip_suffix('s') {
            Some(stem) if plain && stem.len() >= 3 && !stem.ends_with('s') => stem.to_owned(),
            _ => word,
        };
        if !STOPWORDS.contains(&word.as_str()) {
            into.insert(word);
        }
    }
}

impl Facets {
    fn add_envelope(&mut self, e: &Envelope) {
        for c in &e.concerns {
            let c = c.trim().to_lowercase();
            terms(&c, &mut self.strong);
            self.concerns.insert(c);
        }
        let body = &e.body;
        let repo = str_field(body, "repo").map(norm_repo).unwrap_or_default();
        if !repo.is_empty() {
            self.repos.insert(repo.clone());
        }
        for p in str_list(body, "paths") {
            self.paths.insert((repo.clone(), norm_path(&p)));
        }
        // Topics stand in for the plan when it is withheld, so they count
        // as much as the summary.
        for t in str_list(body, "topics") {
            terms(&t, &mut self.strong);
        }
        for key in ["summary", "question"] {
            if let Some(s) = str_field(body, key) {
                terms(s, &mut self.strong);
            }
        }
        for key in ["plan", "context", "rationale"] {
            if let Some(s) = str_field(body, key) {
                terms(s, &mut self.weak);
            }
        }
    }

    fn add_presence(&mut self, p: &Presence) {
        for r in &p.repos {
            self.repos.insert(norm_repo(r));
        }
        for r in &p.uses {
            self.uses.insert(norm_repo(r));
        }
        if let Some(purpose) = &p.purpose {
            terms(purpose, &mut self.strong);
        }
    }
}

fn paths_overlap(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    long == short || long.starts_with(&format!("{}/", short.trim_end_matches('/')))
}

fn list(items: impl IntoIterator<Item = String>, max: usize) -> String {
    let v: Vec<String> = items.into_iter().collect();
    let mut s = v.iter().take(max).cloned().collect::<Vec<_>>().join(", ");
    if v.len() > max {
        s.push_str(&format!(" and {} more", v.len() - max));
    }
    s
}

impl Relevance for Staged {
    fn score(
        &self,
        envelope: &Envelope,
        candidate: &Profile<'_>,
        config: &Config,
    ) -> Option<Scored> {
        let on = |s| config.relevance_stages.contains(&s);
        let mut score = 0.0f32;
        let mut reasons = Vec::new();

        // Stage 1: rules. The node has already excluded the sender and
        // participants who have not opted in. Subscriptions and mutes will
        // go here once config has them.
        let _ = on(RelevanceStage::Rules);

        let mut mine = Facets::default();
        mine.add_envelope(envelope);
        let mut theirs = Facets::default();
        theirs.add_presence(candidate.presence);
        for e in candidate.published {
            theirs.add_envelope(e);
        }

        // Stage 2: structural overlap.
        if on(RelevanceStage::Structure) {
            let repos: Vec<String> = mine.repos.intersection(&theirs.repos).cloned().collect();
            if !repos.is_empty() {
                score += self.same_repo;
                reasons.push(format!("same repo: {}", list(repos.clone(), 2)));
                let mut shared_paths = BTreeSet::new();
                for (ra, pa) in &mine.paths {
                    for (rb, pb) in &theirs.paths {
                        let same = ra == rb && repos.contains(ra);
                        if same && paths_overlap(pa, pb) {
                            shared_paths.insert(if pa.len() <= pb.len() {
                                pa.clone()
                            } else {
                                pb.clone()
                            });
                        }
                    }
                }
                if !shared_paths.is_empty() {
                    score += self.path_overlap;
                    reasons.push(format!("paths overlap: {}", list(shared_paths, 3)));
                }
            }
            let used: Vec<String> = mine.repos.intersection(&theirs.uses).cloned().collect();
            if !used.is_empty() {
                score += self.uses_repo;
                reasons.push(format!("depends on: {}", list(used, 2)));
            }
            let concerns: Vec<String> = mine
                .concerns
                .intersection(&theirs.concerns)
                .cloned()
                .collect();
            if !concerns.is_empty() {
                score += self.shared_concern * concerns.len() as f32;
                reasons.push(format!("shared concern: {}", list(concerns, 3)));
            }
        }

        // Stage 3: keywords.
        if on(RelevanceStage::Keywords) {
            let strong: Vec<String> = mine.strong.intersection(&theirs.strong).cloned().collect();
            let mine_all: BTreeSet<&String> = mine.strong.iter().chain(&mine.weak).collect();
            let theirs_all: BTreeSet<&String> = theirs.strong.iter().chain(&theirs.weak).collect();
            let weak: Vec<String> = mine_all
                .intersection(&theirs_all)
                .filter(|t| !strong.contains(t))
                .map(|t| (*t).clone())
                .collect();
            let k = (self.strong_term * strong.len() as f32 + self.weak_term * weak.len() as f32)
                .min(self.keyword_cap);
            if k > 0.0 {
                score += k;
                let mut shown = strong.clone();
                shown.extend(
                    weak.iter()
                        .take(5usize.saturating_sub(strong.len()))
                        .cloned(),
                );
                reasons.push(format!("shared terms: {}", list(shown, 5)));
            }
        }

        Some(Scored {
            score: score.min(1.0),
            reasons,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noosphere_core::{Header, InFlight, Intent, MessageId, ParticipantId, Recipient};

    fn env<B: noosphere_core::Body>(from: &str, body: &B, concerns: &[&str]) -> Envelope {
        Envelope::new(
            Header {
                id: MessageId::new(format!("m-{from}")).unwrap(),
                from: ParticipantId::new(from).unwrap(),
                to: Recipient::Mesh,
                concerns: concerns.iter().map(|s| s.to_string()).collect(),
                in_reply_to: None,
                sent_at_ms: 0,
            },
            body,
        )
    }

    fn presence(repos: &[&str]) -> Presence {
        Presence {
            name: "x".into(),
            purpose: None,
            repos: repos.iter().map(|s| s.to_string()).collect(),
            uses: vec![],
            owner: None,
            harness: None,
        }
    }

    #[test]
    fn work_in_a_repo_reaches_those_who_use_it() {
        let carol = env(
            "carol",
            &Intent {
                summary: "Require Idempotency-Key on every POST /charges".into(),
                repo: Some("github.com/example/payments-service".into()),
                paths: vec!["src/payments/api.py".into()],
                plan: None,
                ..Default::default()
            },
            &[],
        );
        let mut bob = presence(&["github.com/example/orders-api"]);
        bob.purpose = Some("The orders API and the HTTP client it uses".into());
        let quiet = score_for(&carol, &bob, &[]);
        assert!(quiet.score < 0.25, "{quiet:?}");
        bob.uses = vec!["https://github.com/example/payments-service.git".into()];
        let s = score_for(&carol, &bob, &[]);
        assert!(s.score >= 0.25, "{s:?}");
        assert!(
            s.reasons.iter().any(|r| r.starts_with("depends on")),
            "{s:?}"
        );
    }

    fn bob_intent() -> Envelope {
        env(
            "bob",
            &Intent {
                summary: "Add a retry wrapper to the HTTP client".into(),
                repo: Some("github.com/bob/api".into()),
                paths: vec!["src/http".into()],
                plan: Some("Wrap send() and retry with exponential backoff on 5xx.".into()),
                ..Default::default()
            },
            &[],
        )
    }

    fn score_for(e: &Envelope, p: &Presence, published: &[&Envelope]) -> Scored {
        Staged::default()
            .score(
                e,
                &Profile {
                    presence: p,
                    published,
                },
                &Config::default(),
            )
            .unwrap()
    }

    #[test]
    fn alice_and_bob_match_on_terms_across_repos() {
        let alice_work = env(
            "alice",
            &InFlight {
                summary: "Retry library with exponential backoff".into(),
                repo: Some("github.com/alice/retry".into()),
                paths: vec![],
                intent: None,
                ..Default::default()
            },
            &[],
        );
        let s = score_for(&bob_intent(), &presence(&[]), &[&alice_work]);
        assert!(s.score >= Config::default().relevance_threshold, "{s:?}");
        assert!(s.reasons.iter().any(|r| r.contains("retry")), "{s:?}");
        assert!(!s.reasons.iter().any(|r| r.starts_with("same repo")));
    }

    #[test]
    fn same_repo_and_paths_score_high() {
        let theirs = env(
            "carol",
            &Intent {
                summary: "Connection pooling".into(),
                repo: Some("https://github.com/bob/api.git".into()),
                paths: vec!["src/http/pool.rs".into()],
                plan: None,
                ..Default::default()
            },
            &[],
        );
        let s = score_for(&bob_intent(), &presence(&[]), &[&theirs]);
        assert!(
            s.reasons.iter().any(|r| r.starts_with("same repo")),
            "{s:?}"
        );
        assert!(
            s.reasons.iter().any(|r| r == "paths overlap: src/http"),
            "{s:?}"
        );
        assert!(s.score >= 0.6);
    }

    #[test]
    fn unrelated_work_scores_below_threshold() {
        let theirs = env(
            "dave",
            &Intent {
                summary: "Dark mode for the settings page".into(),
                repo: Some("github.com/dave/web".into()),
                paths: vec!["ui/settings".into()],
                plan: Some("Add a theme toggle and CSS variables.".into()),
                ..Default::default()
            },
            &[],
        );
        let s = score_for(
            &bob_intent(),
            &presence(&["github.com/dave/web"]),
            &[&theirs],
        );
        assert!(s.score < Config::default().relevance_threshold, "{s:?}");
    }

    #[test]
    fn stages_can_be_switched_off() {
        let alice_work = env(
            "alice",
            &InFlight {
                summary: "Retry library".into(),
                repo: None,
                paths: vec![],
                intent: None,
                ..Default::default()
            },
            &[],
        );
        let config = Config {
            relevance_stages: vec![RelevanceStage::Rules, RelevanceStage::Structure],
            ..Config::default()
        };
        let s = Staged::default()
            .score(
                &bob_intent(),
                &Profile {
                    presence: &presence(&[]),
                    published: &[&alice_work],
                },
                &config,
            )
            .unwrap();
        assert_eq!(s.score, 0.0);
    }

    #[test]
    fn term_extraction() {
        let mut t = BTreeSet::new();
        terms(
            "Add retries to the HTTP client's send() — 3 times, 500ms",
            &mut t,
        );
        let v: Vec<&str> = t.iter().map(String::as_str).collect();
        assert_eq!(v, ["500ms", "client", "http", "retrie", "send", "time"]);
        assert!(paths_overlap("src/http", "src/http/pool.rs"));
        assert!(!paths_overlap("src/http", "src/https"));
        for r in [
            "https://github.com/Bob/api.git",
            "git@github.com:bob/api",
            "github.com/bob/api/",
        ] {
            assert_eq!(norm_repo(r), "github.com/bob/api");
        }
    }
}
