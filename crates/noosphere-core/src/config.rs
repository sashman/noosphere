//! Layered configuration.
//!
//! Each layer may set any value or leave it unset. Resolution takes, for
//! each value, the most specific layer that sets it: instance, then user,
//! then organisation, then the built-in defaults. The resolved config also
//! records which layer each value came from, so a person can ask why.
//!
//! Core only resolves. Reading layers from files or a server is up to the
//! crates that do I/O.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::id::ParticipantId;

/// Where a value came from, from most to least specific.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Layer {
    Instance,
    User,
    Org,
    Default,
}

impl Layer {
    /// The layers that can be supplied, most specific first. `Default` is
    /// built in and always last.
    pub const SUPPLIED: [Layer; 3] = [Layer::Instance, Layer::User, Layer::Org];
}

/// How the ambassador may learn about its own factory's workers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InwardChannel {
    /// Passively read plans, task queues and commits.
    Observe,
    /// Workers tell the ambassador what they are doing.
    ReportUp,
    /// The ambassador asks a worker directly.
    Query,
}

/// How findings reach the human.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Delivery {
    /// Raised by the ambassador in the session the person is using.
    InSession,
    /// Collected for the person to read when they choose.
    Digest,
}

/// The stages of the relevance check, cheapest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RelevanceStage {
    Rules,
    Structure,
    Keywords,
    Embeddings,
    ModelTriage,
}

/// Whether a person approves what an interactive session sends to the mesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SessionSends {
    /// The human approves each message in a dialog the Noosphere MCP
    /// server raises itself, so no permission mode can approve it for them.
    Ask,
    /// The session sends without asking.
    Allow,
}

/// What a session may do in a turn that mesh messages started while it was
/// idle, rather than its human.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WokenTurn {
    /// Read, answer through the mesh tools and report; every tool that
    /// changes files or runs commands is refused until the human's next prompt.
    ReportOnly,
    /// The same tools as any other turn.
    Full,
}

/// Where a participant's purpose, the sentence others' relevance checks
/// match against, comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PurposeFrom {
    /// `purpose` in `.noosphere.json`, as written.
    File,
    /// A headless agent run that reads the project and its recent commits,
    /// kept fresh as the project changes; `purpose` in the file is its
    /// starting point, and stands until the first run.
    Agent,
}

/// How much of a participant's plans leaves its machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SharePlans {
    /// Other machines get the summary, repo, paths and topics; a machine
    /// where a participant matches then gets the plan from the sender's node.
    OnMatch,
    /// Every linked machine gets the whole intent, plan included.
    Full,
    /// Other machines get the summary, repo, paths and topics, and never the
    /// plan, even where a participant matches: for a factory whose plans
    /// must stay on its own machine.
    Never,
}

/// One layer's settings. Every field is optional; unset means "no opinion".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct PartialConfig {
    pub participate: Option<bool>,
    pub wait_window_secs: Option<u32>,
    pub inward_channels: Option<Vec<InwardChannel>>,
    pub may_instruct: Option<Vec<ParticipantId>>,
    pub delivery: Option<Delivery>,
    pub interrupt_only_for_work_in_flight: Option<bool>,
    pub relevance_stages: Option<Vec<RelevanceStage>>,
    pub relevance_threshold: Option<f32>,
    pub relevance_hourly_budget: Option<u32>,
    pub session_sends: Option<SessionSends>,
    pub wake_idle_session: Option<bool>,
    pub woken_turn: Option<WokenTurn>,
    pub share_plans: Option<SharePlans>,
    pub read_ignore: Option<Vec<String>>,
    pub read_gitignore: Option<bool>,
    pub purpose_from: Option<PurposeFrom>,
    pub purpose_refresh_hours: Option<u32>,
}

/// Fully resolved settings, with nothing left unset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Config {
    /// Whether this participant is on the mesh at all. Off until opted in.
    pub participate: bool,
    /// How long a session holds before running its plan, waiting for replies.
    pub wait_window_secs: u32,
    pub inward_channels: Vec<InwardChannel>,
    /// Peers whose messages this participant treats as instructions. Empty
    /// means every message from the mesh is information or a request.
    pub may_instruct: Vec<ParticipantId>,
    pub delivery: Delivery,
    pub interrupt_only_for_work_in_flight: bool,
    pub relevance_stages: Vec<RelevanceStage>,
    /// Score from 0 to 1 an envelope needs to be delivered.
    pub relevance_threshold: f32,
    /// Most relevance-checked envelopes delivered per hour; `None` is no cap.
    pub relevance_hourly_budget: Option<u32>,
    /// Whether the human approves each message an interactive session sends.
    pub session_sends: SessionSends,
    /// Whether messages that arrive while a session is idle start a turn
    /// in it, instead of waiting for its human's next prompt.
    pub wake_idle_session: bool,
    /// What a turn the mesh started may do.
    pub woken_turn: WokenTurn,
    /// How much of this participant's plans leaves its machine.
    pub share_plans: SharePlans,
    /// Paths, in `.gitignore` syntax, that the runs Noosphere starts to read
    /// a project (the headless ambassador, a hosted factory's judge) may not
    /// read. Every layer's patterns apply together: a layer can hide more,
    /// never show what another hides. Patterns that show (`!`) belong in the
    /// project's `.noosphereignore`.
    pub read_ignore: Vec<String>,
    /// Whether those runs also skip what git ignores.
    pub read_gitignore: bool,
    /// Where the participant's purpose comes from.
    pub purpose_from: PurposeFrom,
    /// With `purpose_from: agent`, how old the purpose may get before it is
    /// worked out again, if the project has changed since.
    pub purpose_refresh_hours: u32,
}

impl Default for Config {
    /// The built-in defaults.
    fn default() -> Self {
        Self {
            participate: false,
            wait_window_secs: 20,
            inward_channels: vec![InwardChannel::Observe],
            may_instruct: Vec::new(),
            delivery: Delivery::InSession,
            interrupt_only_for_work_in_flight: true,
            relevance_stages: vec![
                RelevanceStage::Rules,
                RelevanceStage::Structure,
                RelevanceStage::Keywords,
            ],
            relevance_threshold: 0.25,
            relevance_hourly_budget: None,
            session_sends: SessionSends::Ask,
            wake_idle_session: true,
            woken_turn: WokenTurn::ReportOnly,
            share_plans: SharePlans::OnMatch,
            read_ignore: Vec::new(),
            read_gitignore: true,
            purpose_from: PurposeFrom::File,
            purpose_refresh_hours: 24,
        }
    }
}

/// A setting that cannot be used as given.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ConfigError {
    #[error("{layer:?} layer: relevance-threshold {value} is outside 0 to 1")]
    ThresholdOutOfRange { layer: Layer, value: f32 },
    #[error("{layer:?} layer: wait-window-secs {value} is over the limit of {max}")]
    WaitTooLong { layer: Layer, value: u32, max: u32 },
    #[error(
        "{layer:?} layer: read-ignore pattern {pattern:?} shows a path; settings only hide, so put it in the project's .noosphereignore"
    )]
    ReadIgnoreShows { layer: Layer, pattern: String },
    #[error("{layer:?} layer: purpose-refresh-hours must be at least 1")]
    PurposeRefreshZero { layer: Layer },
}

/// Longest wait window accepted. Claude Code hooks time out after 600 s by
/// default; staying well under that keeps a held plan from being cut off.
pub const MAX_WAIT_WINDOW_SECS: u32 = 300;

/// The settings that have been supplied, by layer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Layers {
    supplied: BTreeMap<Layer, PartialConfig>,
}

/// A resolved config and where each value came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resolved {
    pub config: Config,
    /// Setting name (as in the config file) to the layer that set it.
    pub origins: BTreeMap<String, Layer>,
}

impl Layers {
    pub fn new() -> Self {
        Self::default()
    }

    /// Supplies one layer, replacing anything supplied for it before.
    /// Supplying `Layer::Default` is ignored: the defaults are built in.
    pub fn set(&mut self, layer: Layer, partial: PartialConfig) -> &mut Self {
        if layer != Layer::Default {
            self.supplied.insert(layer, partial);
        }
        self
    }

    /// The settings supplied for one layer, if any.
    pub fn get(&self, layer: Layer) -> Option<&PartialConfig> {
        self.supplied.get(&layer)
    }

    pub fn with(mut self, layer: Layer, partial: PartialConfig) -> Self {
        self.set(layer, partial);
        self
    }

    /// Resolves every setting to its most specific value.
    pub fn resolve(&self) -> Result<Resolved, ConfigError> {
        for (layer, p) in &self.supplied {
            if let Some(t) = p.relevance_threshold
                && !(0.0..=1.0).contains(&t)
            {
                return Err(ConfigError::ThresholdOutOfRange {
                    layer: *layer,
                    value: t,
                });
            }
            if let Some(bad) = p
                .read_ignore
                .iter()
                .flatten()
                .find(|pat| pat.trim_start().starts_with('!'))
            {
                return Err(ConfigError::ReadIgnoreShows {
                    layer: *layer,
                    pattern: bad.clone(),
                });
            }
            if p.purpose_refresh_hours == Some(0) {
                return Err(ConfigError::PurposeRefreshZero { layer: *layer });
            }
            if let Some(w) = p.wait_window_secs
                && w > MAX_WAIT_WINDOW_SECS
            {
                return Err(ConfigError::WaitTooLong {
                    layer: *layer,
                    value: w,
                    max: MAX_WAIT_WINDOW_SECS,
                });
            }
        }

        let mut config = Config::default();
        let mut origins = BTreeMap::new();

        macro_rules! pick {
            ($field:ident, $name:literal) => {{
                let found = Layer::SUPPLIED.iter().find_map(|l| {
                    self.supplied
                        .get(l)
                        .and_then(|p| p.$field.clone())
                        .map(|v| (*l, v))
                });
                let layer = match found {
                    Some((l, v)) => {
                        config.$field = v;
                        l
                    }
                    None => Layer::Default,
                };
                origins.insert($name.to_owned(), layer);
            }};
        }
        macro_rules! pick_opt {
            ($field:ident, $name:literal) => {{
                let found = Layer::SUPPLIED.iter().find_map(|l| {
                    self.supplied
                        .get(l)
                        .and_then(|p| p.$field.clone())
                        .map(|v| (*l, v))
                });
                let layer = match found {
                    Some((l, v)) => {
                        config.$field = Some(v);
                        l
                    }
                    None => Layer::Default,
                };
                origins.insert($name.to_owned(), layer);
            }};
        }

        pick!(participate, "participate");
        pick!(wait_window_secs, "wait-window-secs");
        pick!(session_sends, "session-sends");
        pick!(wake_idle_session, "wake-idle-session");
        pick!(woken_turn, "woken-turn");
        pick!(share_plans, "share-plans");
        pick!(inward_channels, "inward-channels");
        pick!(may_instruct, "may-instruct");
        pick!(delivery, "delivery");
        pick!(
            interrupt_only_for_work_in_flight,
            "interrupt-only-for-work-in-flight"
        );
        pick!(relevance_stages, "relevance-stages");
        pick!(relevance_threshold, "relevance-threshold");
        pick_opt!(relevance_hourly_budget, "relevance-hourly-budget");
        pick!(read_gitignore, "read-gitignore");
        pick!(purpose_from, "purpose-from");
        pick!(purpose_refresh_hours, "purpose-refresh-hours");
        // Every layer's patterns, the org's first: a layer adds to what is
        // hidden. The origin is the most specific layer that added any.
        let mut ignore_origin = Layer::Default;
        for l in Layer::SUPPLIED.iter().rev() {
            if let Some(pats) = self.supplied.get(l).and_then(|p| p.read_ignore.as_ref()) {
                config.read_ignore.extend(pats.iter().cloned());
                ignore_origin = *l;
            }
        }
        origins.insert("read-ignore".to_owned(), ignore_origin);

        config.inward_channels.sort();
        config.inward_channels.dedup();
        config.relevance_stages.sort();
        config.relevance_stages.dedup();

        Ok(Resolved { config, origins })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_ignore_adds_up_across_layers_and_never_shows() {
        let org = PartialConfig {
            read_ignore: Some(vec!["secrets/".into()]),
            ..Default::default()
        };
        let mine = PartialConfig {
            read_ignore: Some(vec!["notes/*.md".into()]),
            read_gitignore: Some(false),
            ..Default::default()
        };
        let r = Layers::new()
            .with(Layer::Org, org.clone())
            .with(Layer::Instance, mine)
            .resolve()
            .unwrap();
        assert_eq!(r.config.read_ignore, vec!["secrets/", "notes/*.md"]);
        assert!(!r.config.read_gitignore);
        assert_eq!(r.origins["read-ignore"], Layer::Instance);

        let shows = PartialConfig {
            read_ignore: Some(vec!["!secrets/".into()]),
            ..Default::default()
        };
        let err = Layers::new()
            .with(Layer::Org, org)
            .with(Layer::User, shows)
            .resolve()
            .unwrap_err();
        assert!(matches!(
            err,
            ConfigError::ReadIgnoreShows {
                layer: Layer::User,
                ..
            }
        ));
    }

    #[test]
    fn nothing_supplied_gives_defaults() {
        let r = Layers::new().resolve().unwrap();
        assert_eq!(r.config, Config::default());
        assert!(!r.config.participate);
        assert_eq!(r.config.wait_window_secs, 20);
        assert_eq!(r.config.relevance_stages.len(), 3);
        assert!(r.origins.values().all(|l| *l == Layer::Default));
        assert_eq!(r.config.session_sends, SessionSends::Ask);
        assert_eq!(r.config.woken_turn, WokenTurn::ReportOnly);
        assert_eq!(r.config.share_plans, SharePlans::OnMatch);
        assert_eq!(r.origins.len(), 17, "every setting has an origin");
    }

    #[test]
    fn most_specific_layer_wins_per_setting() {
        let r = Layers::new()
            .with(
                Layer::Org,
                PartialConfig {
                    wait_window_secs: Some(60),
                    delivery: Some(Delivery::Digest),
                    ..Default::default()
                },
            )
            .with(
                Layer::User,
                PartialConfig {
                    participate: Some(true),
                    may_instruct: Some(vec![ParticipantId::new("my-orchestrator").unwrap()]),
                    ..Default::default()
                },
            )
            .with(
                Layer::Instance,
                PartialConfig {
                    wait_window_secs: Some(0),
                    inward_channels: Some(vec![InwardChannel::ReportUp, InwardChannel::Observe]),
                    ..Default::default()
                },
            )
            .resolve()
            .unwrap();

        assert!(r.config.participate);
        assert_eq!(r.origins["participate"], Layer::User);
        assert_eq!(r.config.wait_window_secs, 0);
        assert_eq!(r.origins["wait-window-secs"], Layer::Instance);
        assert_eq!(r.config.delivery, Delivery::Digest);
        assert_eq!(r.origins["delivery"], Layer::Org);
        assert_eq!(
            r.config.inward_channels,
            vec![InwardChannel::Observe, InwardChannel::ReportUp]
        );
        assert_eq!(r.config.relevance_threshold, 0.25);
        assert_eq!(r.origins["relevance-threshold"], Layer::Default);
    }

    #[test]
    fn removing_a_layer_falls_through() {
        let mut layers = Layers::new()
            .with(
                Layer::Org,
                PartialConfig {
                    wait_window_secs: Some(60),
                    ..Default::default()
                },
            )
            .with(
                Layer::Instance,
                PartialConfig {
                    wait_window_secs: Some(5),
                    ..Default::default()
                },
            );
        assert_eq!(layers.resolve().unwrap().config.wait_window_secs, 5);
        layers.set(Layer::Instance, PartialConfig::default());
        let r = layers.resolve().unwrap();
        assert_eq!(r.config.wait_window_secs, 60);
        assert_eq!(r.origins["wait-window-secs"], Layer::Org);
    }

    #[test]
    fn invalid_values_name_their_layer() {
        let err = Layers::new()
            .with(
                Layer::User,
                PartialConfig {
                    relevance_threshold: Some(1.5),
                    ..Default::default()
                },
            )
            .resolve()
            .unwrap_err();
        assert_eq!(
            err,
            ConfigError::ThresholdOutOfRange {
                layer: Layer::User,
                value: 1.5
            }
        );
        assert!(
            Layers::new()
                .with(
                    Layer::Org,
                    PartialConfig {
                        wait_window_secs: Some(900),
                        ..Default::default()
                    }
                )
                .resolve()
                .is_err()
        );
    }

    #[test]
    fn partial_config_reads_kebab_case_and_rejects_typos() {
        let p: PartialConfig = serde_json::from_str(
            r#"{"participate": true, "relevance-stages": ["rules", "embeddings"]}"#,
        )
        .unwrap();
        assert_eq!(p.participate, Some(true));
        assert_eq!(
            p.relevance_stages,
            Some(vec![RelevanceStage::Rules, RelevanceStage::Embeddings])
        );
        assert!(serde_json::from_str::<PartialConfig>(r#"{"participat": true}"#).is_err());
    }
}
