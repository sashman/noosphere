//! A SCIM 2.0 endpoint on the org node, so the identity provider tells it
//! at once when someone leaves (DESIGN.md, Sign-in).
//!
//! The provider pushes users and groups here as it does to any app it
//! provisions. Noosphere keeps only what it needs to act on a later change:
//! each user's id, name and whether they are active, and each group's
//! members. It acts on three changes by signing a revocation and passing it
//! on, so every node closes the links in seconds:
//!
//! - a user deactivated or deleted: every certificate of that person;
//! - a user removed from the group that may enroll: the same;
//! - a service team's group emptied or deleted: every certificate of
//!   `team:<team>`.
//!
//! Enrolling again later gets a new certificate, which is not covered.
//!
//! The person revoked is the one who enrolled under any of the user's names
//! (`userName`, `emails`), as the enroller recorded them
//! ([`crate::enroll::People`]); only someone who has not enrolled since
//! that record began is found by the name enrollment would give `userName`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use noosphere_node::Node;
use noosphere_node::cert::{self, Signer};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex;

/// `scim` in the enrollment settings.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ScimConfig {
    /// Where to listen, as host:port. Put it behind the organisation's
    /// TLS proxy; the provider needs HTTPS.
    pub listen: String,
    /// A file holding the bearer token the provider sends. Relative paths
    /// are read from the settings file's folder.
    pub token_file: PathBuf,
    /// Where to keep users and groups between restarts. Defaults to
    /// `scim-state.json` in the node's `--state-dir`, else next to the
    /// settings; a relative path is taken from the same folder.
    #[serde(default)]
    pub state_file: Option<PathBuf>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct Store {
    users: BTreeMap<String, User>,
    groups: BTreeMap<String, Group>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct User {
    user_name: String,
    #[serde(default)]
    emails: Vec<String>,
    active: bool,
}

impl User {
    /// Every name the provider knows this user by.
    fn names(&self) -> Vec<String> {
        std::iter::once(&self.user_name)
            .chain(&self.emails)
            .map(|n| n.to_lowercase())
            .collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Group {
    display_name: String,
    members: BTreeSet<String>,
}

/// What a change means for Noosphere.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Revoke {
    Person(String),
    Team(String),
}

struct Scim {
    node: Arc<Node>,
    signer: Arc<dyn Signer>,
    token: String,
    required_group: Option<String>,
    teams: BTreeSet<String>,
    state_file: PathBuf,
    store: Mutex<Store>,
    people: Arc<crate::enroll::People>,
}

const USER_SCHEMA: &str = "urn:ietf:params:scim:schemas:core:2.0:User";
const GROUP_SCHEMA: &str = "urn:ietf:params:scim:schemas:core:2.0:Group";
const LIST_SCHEMA: &str = "urn:ietf:params:scim:api:messages:2.0:ListResponse";
const ERROR_SCHEMA: &str = "urn:ietf:params:scim:api:messages:2.0:Error";

/// Starts the endpoint for `node`, revoking with `signer` the people
/// `people` says enrolled.
pub async fn serve(
    node: Arc<Node>,
    signer: Arc<dyn Signer>,
    people: Arc<crate::enroll::People>,
    settings: &crate::enroll::EnrollConfig,
    settings_dir: &std::path::Path,
    state_dir: &std::path::Path,
) -> Result<()> {
    let Some(config) = &settings.scim else {
        return Ok(());
    };
    let resolve = |p: &PathBuf| {
        if p.is_relative() {
            settings_dir.join(p)
        } else {
            p.clone()
        }
    };
    let token_path = resolve(&config.token_file);
    let token = std::fs::read_to_string(&token_path)
        .with_context(|| format!("reading the SCIM token in {}", token_path.display()))?
        .trim()
        .to_owned();
    anyhow::ensure!(
        token.len() >= 32,
        "the SCIM token in {} is shorter than 32 characters",
        token_path.display()
    );
    // Written, so relative to the state folder (--state-dir), which is the
    // settings folder unless that is given.
    let state_file = match &config.state_file {
        Some(p) if p.is_absolute() => p.clone(),
        Some(p) => state_dir.join(p),
        None => state_dir.join("scim-state.json"),
    };
    // Lost state would leave the provider's ids pointing at no one, so a
    // file that does not read stops the node rather than starting empty.
    let store: Store = match std::fs::read_to_string(&state_file) {
        Ok(text) => serde_json::from_str(&text).with_context(|| {
            format!(
                "{} is damaged: fix it, or move it away and have the identity provider provision again",
                state_file.display()
            )
        })?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            tracing::warn!(path = %state_file.display(), "no SCIM state yet: starting empty");
            Store::default()
        }
        Err(e) => return Err(e).with_context(|| format!("reading {}", state_file.display())),
    };
    let scim = Arc::new(Scim {
        node,
        signer,
        token,
        required_group: settings.required_group.clone(),
        teams: settings.services.iter().map(|r| r.team.clone()).collect(),
        state_file,
        store: Mutex::new(store),
        people,
    });
    let listener = tokio::net::TcpListener::bind(&config.listen)
        .await
        .with_context(|| format!("binding the SCIM endpoint to {}", config.listen))?;
    tracing::info!(addr = %config.listen, "SCIM endpoint listening");
    tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, router(scim)).await {
            tracing::warn!(error = %e, "SCIM endpoint stopped");
        }
    });
    Ok(())
}

fn router(scim: Arc<Scim>) -> axum::Router {
    axum::Router::new()
        .route("/scim/v2/Users", get(list_users).post(create_user))
        .route(
            "/scim/v2/Users/{id}",
            get(get_user)
                .put(put_user)
                .patch(patch_user)
                .delete(delete_user),
        )
        .route("/scim/v2/Groups", get(list_groups).post(create_group))
        .route(
            "/scim/v2/Groups/{id}",
            get(get_group)
                .put(put_group)
                .patch(patch_group)
                .delete(delete_group),
        )
        .with_state(scim)
}

fn error(status: StatusCode, detail: &str) -> Response {
    (
        status,
        axum::Json(json!({"schemas": [ERROR_SCHEMA], "status": status.as_u16().to_string(), "detail": detail})),
    )
        .into_response()
}

/// The provider's bearer token, compared in constant time.
fn authorised(scim: &Scim, headers: &HeaderMap) -> bool {
    let Some(given) = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            v.strip_prefix("Bearer ")
                .or_else(|| v.strip_prefix("bearer "))
        })
    else {
        return false;
    };
    let (a, b) = (given.as_bytes(), scim.token.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

macro_rules! guard {
    ($scim:expr, $headers:expr) => {
        if !authorised(&$scim, &$headers) {
            return error(StatusCode::UNAUTHORIZED, "a bearer token is required");
        }
    };
}

fn user_json(id: &str, u: &User) -> Value {
    json!({
        "schemas": [USER_SCHEMA], "id": id, "userName": u.user_name, "active": u.active,
        "emails": u.emails.iter().map(|e| json!({"value": e})).collect::<Vec<_>>(),
        "meta": {"resourceType": "User"},
    })
}

/// The addresses in an `emails` value: `[{"value": "a@b"}, …]`.
fn emails_of(v: &Value) -> Option<Vec<String>> {
    v.as_array().map(|items| {
        items
            .iter()
            .filter_map(|m| m["value"].as_str().map(String::from))
            .take(16)
            .collect()
    })
}

fn group_json(id: &str, g: &Group) -> Value {
    json!({
        "schemas": [GROUP_SCHEMA], "id": id, "displayName": g.display_name,
        "members": g.members.iter().map(|m| json!({"value": m})).collect::<Vec<_>>(),
        "meta": {"resourceType": "Group"},
    })
}

fn list(resources: Vec<Value>) -> Response {
    axum::Json(json!({
        "schemas": [LIST_SCHEMA], "totalResults": resources.len(),
        "startIndex": 1, "itemsPerPage": resources.len(), "Resources": resources,
    }))
    .into_response()
}

/// `attr eq "value"`, the only filter providers send before creating.
fn eq_filter(filter: Option<&String>, attr: &str) -> Option<String> {
    let f = filter?;
    let (name, rest) = f.trim().split_once(' ')?;
    if !name.eq_ignore_ascii_case(attr) {
        return None;
    }
    let value = rest.trim().strip_prefix("eq ")?.trim();
    Some(value.trim_matches('"').to_owned())
}

/// SCIM booleans arrive as `false` or, from some providers, `"False"`.
fn as_bool(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::String(s) => s.parse::<bool>().ok().or(match s.as_str() {
            "False" => Some(false),
            "True" => Some(true),
            _ => None,
        }),
        _ => None,
    }
}

/// Member ids in a `members` value: `[{"value": id}, …]`.
fn member_ids(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|m| m["value"].as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

impl Scim {
    async fn save(&self, store: &Store) {
        let tmp = self.state_file.with_extension("tmp");
        let text = serde_json::to_string_pretty(store).expect("the SCIM state serialises");
        if let Err(e) =
            std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, &self.state_file))
        {
            tracing::warn!(error = %e, path = %self.state_file.display(), "SCIM state not saved");
        }
    }

    /// A new id: random, so ids never repeat, even after the state is
    /// lost and the provider still holds the old ones.
    fn new_id() -> String {
        let mut b = [0u8; 16];
        getrandom::fill(&mut b).expect("randomness");
        format!(
            "ns-{}",
            b.iter().map(|x| format!("{x:02x}")).collect::<String>()
        )
    }

    /// The people `user` enrolled as: whoever enrolled under any of the
    /// user's names, else, for someone who has not enrolled since the
    /// record began, the name enrollment would give `userName`, unless
    /// another account holds that name.
    fn people_of(&self, user: &User) -> Vec<Revoke> {
        let names = user.names();
        let found = self.people.find(&names);
        if !found.is_empty() {
            return found.into_iter().map(Revoke::Person).collect();
        }
        let guess = crate::enroll::person_name(&user.user_name);
        let guessed = |guess: String| {
            // The name may not be the one they enrolled under: say so, so
            // a miss is found.
            tracing::warn!(user = %user.user_name, person = %guess, "no record of this SCIM user's enrollment; revoking the name their userName gives");
            self.node.audit(
                "scim",
                json!({"user": user.user_name, "person": guess, "state": "guessed", "reason": "enrolled before the record of enrolled people began; check the person enrolled under this name"}),
            );
            vec![Revoke::Person(guess)]
        };
        match self.people.get(&guess) {
            // Not enrolled since the record began, or recorded with no
            // names to tell its holder by.
            None if !guess.is_empty() => guessed(guess),
            Some(e) if e.names.is_empty() => guessed(guess),
            _ => {
                tracing::warn!(user = %user.user_name, "no enrolled person matches this SCIM user");
                self.node.audit(
                    "scim",
                    json!({"user": user.user_name, "state": "no-person", "reason": "no enrolled person has this user's names"}),
                );
                vec![]
            }
        }
    }

    /// A change for a user id this endpoint does not know: nothing to
    /// revoke, but worth knowing about (the state may have been lost).
    fn unknown_user(&self, id: &str, change: &str) -> Response {
        tracing::warn!(%id, %change, "the provider changed a SCIM user this node does not know; nothing revoked");
        self.node.audit(
            "scim",
            json!({"id": id, "state": "unknown-user", "change": change}),
        );
        error(StatusCode::NOT_FOUND, "no such user")
    }

    /// What `user` leaving `group` means.
    fn left_group(&self, store: &Store, group: &Group, user: &str) -> Vec<Revoke> {
        if self.required_group.as_deref() == Some(group.display_name.as_str()) {
            return store
                .users
                .get(user)
                .map(|u| self.people_of(u))
                .unwrap_or_default();
        }
        vec![]
    }

    /// What a team's group being left with `members` means.
    fn team_left(&self, group: &Group) -> Option<Revoke> {
        (self.teams.contains(&group.display_name) && group.members.is_empty())
            .then(|| Revoke::Team(group.display_name.clone()))
    }

    async fn revoke(&self, what: Vec<Revoke>, reason: &str) {
        let mut signed = Vec::new();
        for w in what {
            let subject = match &w {
                Revoke::Person(p) => p.clone(),
                Revoke::Team(t) => format!("{}{t}", cert::TEAM_PREFIX),
            };
            match cert::revoke(
                self.signer.as_ref(),
                Some(subject.clone()),
                None,
                None,
                cert::now_secs() + 1,
                reason,
            ) {
                Ok(r) => {
                    tracing::warn!(%subject, %reason, "revoking at the provider's word");
                    signed.push(r);
                }
                Err(e) => tracing::warn!(%subject, error = %e, "could not sign a revocation"),
            }
        }
        if !signed.is_empty() {
            self.node.take_revocations(signed, "scim").await;
        }
    }
}

#[derive(Deserialize)]
struct ListQuery {
    filter: Option<String>,
}

async fn list_users(
    State(scim): State<Arc<Scim>>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> Response {
    guard!(scim, headers);
    let store = scim.store.lock().await;
    let want = eq_filter(q.filter.as_ref(), "userName");
    list(
        store
            .users
            .iter()
            .filter(|(_, u)| {
                want.as_ref()
                    .is_none_or(|w| u.user_name.eq_ignore_ascii_case(w))
            })
            .map(|(id, u)| user_json(id, u))
            .collect(),
    )
}

async fn get_user(
    State(scim): State<Arc<Scim>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    guard!(scim, headers);
    let store = scim.store.lock().await;
    match store.users.get(&id) {
        Some(u) => axum::Json(user_json(&id, u)).into_response(),
        None => error(StatusCode::NOT_FOUND, "no such user"),
    }
}

async fn create_user(
    State(scim): State<Arc<Scim>>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    guard!(scim, headers);
    let Some(name) = body["userName"].as_str() else {
        return error(StatusCode::BAD_REQUEST, "userName is required");
    };
    let mut store = scim.store.lock().await;
    if store
        .users
        .values()
        .any(|u| u.user_name.eq_ignore_ascii_case(name))
    {
        return error(StatusCode::CONFLICT, "a user with that userName exists");
    }
    let id = Scim::new_id();
    let user = User {
        user_name: name.to_owned(),
        emails: emails_of(&body["emails"]).unwrap_or_default(),
        active: as_bool(&body["active"]).unwrap_or(true),
    };
    let out = user_json(&id, &user);
    store.users.insert(id, user);
    scim.save(&store).await;
    (StatusCode::CREATED, axum::Json(out)).into_response()
}

/// A change to a user: any of its `active`, name and emails.
#[derive(Default)]
struct UserChange {
    active: Option<bool>,
    name: Option<String>,
    emails: Option<Vec<String>>,
}

/// Applies `change` to user `id`, revoking if it turned inactive.
async fn update_user(scim: &Scim, id: &str, change: UserChange) -> Response {
    let mut store = scim.store.lock().await;
    let Some(user) = store.users.get_mut(id) else {
        drop(store);
        return scim.unknown_user(id, "update");
    };
    let was = user.active;
    // The names it had when it enrolled count too.
    let before = user.clone();
    if let Some(a) = change.active {
        user.active = a;
    }
    if let Some(n) = change.name {
        user.user_name = n;
    }
    if let Some(e) = change.emails {
        user.emails = e;
    }
    let (out, now, after) = (user_json(id, user), user.active, user.clone());
    scim.save(&store).await;
    drop(store);
    if was && !now {
        let mut what = scim.people_of(&before);
        for w in scim.people_of(&after) {
            if !what.contains(&w) {
                what.push(w);
            }
        }
        scim.revoke(what, "deactivated at the identity provider")
            .await;
    }
    axum::Json(out).into_response()
}

async fn put_user(
    State(scim): State<Arc<Scim>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    guard!(scim, headers);
    update_user(
        &scim,
        &id,
        UserChange {
            active: Some(as_bool(&body["active"]).unwrap_or(true)),
            name: body["userName"].as_str().map(String::from),
            emails: emails_of(&body["emails"]),
        },
    )
    .await
}

async fn patch_user(
    State(scim): State<Arc<Scim>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    guard!(scim, headers);
    let mut change = UserChange::default();
    for op in body["Operations"].as_array().into_iter().flatten() {
        if !op["op"]
            .as_str()
            .is_some_and(|o| o.eq_ignore_ascii_case("replace") || o.eq_ignore_ascii_case("add"))
        {
            continue;
        }
        let value = &op["value"];
        match op["path"].as_str() {
            Some(p) if p.eq_ignore_ascii_case("active") => {
                change.active = as_bool(value).or(change.active)
            }
            Some(p) if p.eq_ignore_ascii_case("userName") => {
                change.name = value.as_str().map(String::from).or(change.name)
            }
            Some(p) if p.eq_ignore_ascii_case("emails") => {
                change.emails = emails_of(value).or(change.emails)
            }
            None => {
                change.active = as_bool(&value["active"]).or(change.active);
                change.name = value["userName"].as_str().map(String::from).or(change.name);
                change.emails = emails_of(&value["emails"]).or(change.emails);
            }
            _ => {}
        }
    }
    update_user(&scim, &id, change).await
}

async fn delete_user(
    State(scim): State<Arc<Scim>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    guard!(scim, headers);
    let mut store = scim.store.lock().await;
    let Some(user) = store.users.remove(&id) else {
        drop(store);
        return scim.unknown_user(&id, "delete");
    };
    let mut emptied = Vec::new();
    let groups: Vec<String> = store.groups.keys().cloned().collect();
    for gid in groups {
        let g = store.groups.get_mut(&gid).expect("listed");
        if g.members.remove(&id) {
            let g = g.clone();
            emptied.extend(scim.team_left(&g));
        }
    }
    scim.save(&store).await;
    drop(store);
    let people = scim.people_of(&user);
    let mut what = people.clone();
    what.extend(emptied);
    scim.revoke(what, "deleted at the identity provider").await;
    // The account is gone: its names are free for another.
    for p in people {
        if let Revoke::Person(p) = p {
            scim.people.forget(&p);
        }
    }
    StatusCode::NO_CONTENT.into_response()
}

async fn list_groups(
    State(scim): State<Arc<Scim>>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> Response {
    guard!(scim, headers);
    let store = scim.store.lock().await;
    let want = eq_filter(q.filter.as_ref(), "displayName");
    list(
        store
            .groups
            .iter()
            .filter(|(_, g)| want.as_ref().is_none_or(|w| &g.display_name == w))
            .map(|(id, g)| group_json(id, g))
            .collect(),
    )
}

async fn get_group(
    State(scim): State<Arc<Scim>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    guard!(scim, headers);
    let store = scim.store.lock().await;
    match store.groups.get(&id) {
        Some(g) => axum::Json(group_json(&id, g)).into_response(),
        None => error(StatusCode::NOT_FOUND, "no such group"),
    }
}

async fn create_group(
    State(scim): State<Arc<Scim>>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    guard!(scim, headers);
    let Some(name) = body["displayName"].as_str() else {
        return error(StatusCode::BAD_REQUEST, "displayName is required");
    };
    let mut store = scim.store.lock().await;
    let id = Scim::new_id();
    let group = Group {
        display_name: name.to_owned(),
        members: member_ids(&body["members"]).into_iter().collect(),
    };
    let out = group_json(&id, &group);
    store.groups.insert(id, group);
    scim.save(&store).await;
    (StatusCode::CREATED, axum::Json(out)).into_response()
}

/// Sets group `id`'s members to `members` (and its name to `name`), and
/// revokes for whoever that took out.
async fn set_members(
    scim: &Scim,
    id: &str,
    members: BTreeSet<String>,
    name: Option<&str>,
) -> Response {
    let mut store = scim.store.lock().await;
    let Some(group) = store.groups.get_mut(id) else {
        return error(StatusCode::NOT_FOUND, "no such group");
    };
    let removed: Vec<String> = group.members.difference(&members).cloned().collect();
    group.members = members;
    if let Some(n) = name {
        group.display_name = n.to_owned();
    }
    let group = group.clone();
    let mut what: Vec<Revoke> = removed
        .iter()
        .flat_map(|u| scim.left_group(&store, &group, u))
        .collect();
    if !removed.is_empty() {
        what.extend(scim.team_left(&group));
    }
    scim.save(&store).await;
    drop(store);
    if !what.is_empty() {
        scim.revoke(what, &format!("removed from group {}", group.display_name))
            .await;
    }
    axum::Json(group_json(id, &group)).into_response()
}

async fn put_group(
    State(scim): State<Arc<Scim>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    guard!(scim, headers);
    let members = member_ids(&body["members"]).into_iter().collect();
    set_members(&scim, &id, members, body["displayName"].as_str()).await
}

async fn patch_group(
    State(scim): State<Arc<Scim>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    guard!(scim, headers);
    let Some(mut members) = scim
        .store
        .lock()
        .await
        .groups
        .get(&id)
        .map(|g| g.members.clone())
    else {
        return error(StatusCode::NOT_FOUND, "no such group");
    };
    let mut name = None;
    for op in body["Operations"].as_array().into_iter().flatten() {
        let kind = op["op"].as_str().unwrap_or_default().to_ascii_lowercase();
        let path = op["path"].as_str().unwrap_or_default();
        match (kind.as_str(), path) {
            ("add", p) if p.eq_ignore_ascii_case("members") => {
                members.extend(member_ids(&op["value"]))
            }
            ("replace", p) if p.eq_ignore_ascii_case("members") => {
                members = member_ids(&op["value"]).into_iter().collect();
            }
            ("remove", p) if p.eq_ignore_ascii_case("members") => {
                let ids = member_ids(&op["value"]);
                if ids.is_empty() {
                    members.clear();
                } else {
                    for i in ids {
                        members.remove(&i);
                    }
                }
            }
            // members[value eq "id"]
            ("remove", p) if p.to_ascii_lowercase().starts_with("members[") => {
                if let Some(v) = p.split('"').nth(1) {
                    members.remove(v);
                }
            }
            ("replace", "") => {
                if let Some(n) = op["value"]["displayName"].as_str() {
                    name = Some(n.to_owned());
                }
            }
            ("replace", p) if p.eq_ignore_ascii_case("displayName") => {
                name = op["value"].as_str().map(String::from);
            }
            _ => {}
        }
    }
    set_members(&scim, &id, members, name.as_deref()).await
}

async fn delete_group(
    State(scim): State<Arc<Scim>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    guard!(scim, headers);
    let mut store = scim.store.lock().await;
    let Some(mut group) = store.groups.remove(&id) else {
        return error(StatusCode::NOT_FOUND, "no such group");
    };
    let members: Vec<String> = std::mem::take(&mut group.members).into_iter().collect();
    let mut what: Vec<Revoke> = members
        .iter()
        .flat_map(|u| scim.left_group(&store, &group, u))
        .collect();
    what.extend(scim.team_left(&group));
    scim.save(&store).await;
    drop(store);
    if !what.is_empty() {
        scim.revoke(what, &format!("group {} deleted", group.display_name))
            .await;
    }
    StatusCode::NO_CONTENT.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use noosphere_node::NodeKey;

    struct Setup {
        dir: tempfile::TempDir,
        org: Arc<Node>,
        url: String,
        http: reqwest::Client,
        token: String,
    }

    async fn setup() -> Setup {
        setup_with(
            tempfile::tempdir().unwrap(),
            Arc::new(crate::enroll::People::in_memory()),
        )
        .await
        .unwrap()
    }

    /// An org node with a SCIM endpoint, its state in `dir`, and nodes
    /// `laptop` (ann), `ci` (team payments), `desk` (alice.lee) and `old`
    /// (alice) enrolled.
    async fn setup_with(
        dir: tempfile::TempDir,
        people: Arc<crate::enroll::People>,
    ) -> Result<Setup> {
        let signing = NodeKey::generate();
        let org_ca = dir.path().join("org-ca");
        std::fs::write(&org_ca, format!("{}\n", signing.public())).unwrap();
        let trust =
            cert::CertTrust::open(&org_ca, Some(dir.path().join("certs.jsonl")), None).unwrap();
        let org = Node::builder()
            .name("org")
            .person("platform")
            .key(NodeKey::generate())
            .trust(Arc::new(trust))
            .audit(noosphere_node::audit::Audit::open(&dir.path().join("audit.jsonl")).unwrap())
            .build();
        // Nodes with certificates: Ann's, the payments team's CI, and two
        // people whose names both start with alice.
        let now = cert::now_secs();
        for (node, kind, subject) in [
            ("laptop", cert::CertKind::Person, "ann"),
            ("ci", cert::CertKind::Service, "payments"),
            ("desk", cert::CertKind::Person, "alice.lee"),
            ("old", cert::CertKind::Person, "alice"),
        ] {
            let c = cert::issue(
                &signing,
                cert::CertRequest {
                    node: node.into(),
                    key: NodeKey::generate().public(),
                    kind,
                    subject: subject.into(),
                    groups: vec![],
                    org: false,
                    issued: now - 10,
                    not_after: now + 3600,
                },
            )
            .unwrap();
            assert!(
                org.identity_source().unwrap().take_certificate(&c) == cert::CertOutcome::Taken
            );
        }
        let token = "t".repeat(40);
        std::fs::write(dir.path().join("scim-token"), &token).unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        drop(listener);
        let settings: crate::enroll::EnrollConfig = serde_json::from_value(json!({
            "issuer": "https://idp.invalid", "client-id": "noosphere", "signing-key": "unused",
            "services": [{"issuer": "https://ci.invalid", "claims": {"repository": "acme/payments"}, "team": "payments"}],
            "scim": {"listen": addr, "token-file": "scim-token"},
        }))
        .unwrap();
        serve(
            org.clone(),
            Arc::new(signing),
            people,
            &settings,
            dir.path(),
            dir.path(),
        )
        .await?;
        Ok(Setup {
            dir,
            org,
            url: format!("http://{addr}/scim/v2"),
            http: reqwest::Client::new(),
            token,
        })
    }

    impl Setup {
        async fn send(&self, method: reqwest::Method, path: &str, body: Value) -> (u16, Value) {
            let r = self
                .http
                .request(method, format!("{}{path}", self.url))
                .bearer_auth(&self.token)
                .json(&body)
                .send()
                .await
                .unwrap();
            let status = r.status().as_u16();
            (status, r.json().await.unwrap_or(Value::Null))
        }
        fn trusted(&self, node: &str) -> bool {
            self.org.identity_source().unwrap().by_name(node).is_some()
        }
    }

    #[tokio::test]
    async fn a_deactivated_user_is_revoked_and_others_are_not() {
        let s = setup().await;
        let (code, ann) = s
            .send(
                reqwest::Method::POST,
                "/Users",
                json!({"userName": "ann@acme.example", "active": true}),
            )
            .await;
        assert_eq!(code, 201);
        let id = ann["id"].as_str().unwrap().to_owned();
        let (_, found) = s
            .send(
                reqwest::Method::GET,
                "/Users?filter=userName%20eq%20%22ann@acme.example%22",
                Value::Null,
            )
            .await;
        assert_eq!(found["totalResults"], 1);
        assert!(s.trusted("laptop"));

        // Entra's way: a string "False".
        let (code, _) = s
            .send(
                reqwest::Method::PATCH,
                &format!("/Users/{id}"),
                json!({"Operations": [{"op": "Replace", "path": "active", "value": "False"}]}),
            )
            .await;
        assert_eq!(code, 200);
        assert!(!s.trusted("laptop"), "ann's node is revoked");
        assert!(s.trusted("ci"), "the team's node is not");
        // Ann enrolled before the record of enrolled people: the name was
        // guessed from userName, and the journal says so.
        let audit = noosphere_node::audit::read(&s.dir.path().join("audit.jsonl"));
        assert!(
            audit
                .iter()
                .any(|e| e["state"] == "guessed" && e["person"] == "ann"),
            "{audit:?}"
        );
    }

    #[tokio::test]
    async fn leaving_the_group_or_emptying_a_team_revokes() {
        let s = setup().await;
        let (_, ann) = s
            .send(reqwest::Method::POST, "/Users", json!({"userName": "ann"}))
            .await;
        let (_, bob) = s
            .send(reqwest::Method::POST, "/Users", json!({"userName": "bob"}))
            .await;
        let (ann, bob) = (
            ann["id"].as_str().unwrap().to_owned(),
            bob["id"].as_str().unwrap().to_owned(),
        );
        let (_, members) = s
            .send(
                reqwest::Method::POST,
                "/Groups",
                json!({"displayName": "noosphere-members", "members": [{"value": ann}, {"value": bob}]}),
            )
            .await;
        let (_, team) = s
            .send(
                reqwest::Method::POST,
                "/Groups",
                json!({"displayName": "payments", "members": [{"value": bob}]}),
            )
            .await;
        let (members, team) = (
            members["id"].as_str().unwrap().to_owned(),
            team["id"].as_str().unwrap().to_owned(),
        );

        // Adding is harmless.
        s.send(
            reqwest::Method::PATCH,
            &format!("/Groups/{team}"),
            json!({"Operations": [{"op": "add", "path": "members", "value": [{"value": ann}]}]}),
        )
        .await;
        assert!(s.trusted("laptop") && s.trusted("ci"));

        // Okta's way of removing one member.
        s.send(
            reqwest::Method::PATCH,
            &format!("/Groups/{members}"),
            json!({"Operations": [{"op": "remove", "path": format!("members[value eq \"{ann}\"]")}]}),
        )
        .await;
        assert!(!s.trusted("laptop"), "ann left the group that may enroll");

        // The payments group loses its last member.
        s.send(
            reqwest::Method::PUT,
            &format!("/Groups/{team}"),
            json!({"displayName": "payments", "members": [{"value": bob}]}),
        )
        .await;
        assert!(s.trusted("ci"));
        s.send(
            reqwest::Method::PUT,
            &format!("/Groups/{team}"),
            json!({"displayName": "payments", "members": []}),
        )
        .await;
        assert!(!s.trusted("ci"), "no one owns the team's service node");
    }

    #[tokio::test]
    async fn without_the_token_nothing_changes() {
        let s = setup().await;
        let r = s
            .http
            .post(format!("{}/Users", s.url))
            .bearer_auth("t".repeat(39) + "x")
            .json(&json!({"userName": "eve"}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 401);
        let r = s.http.get(format!("{}/Users", s.url)).send().await.unwrap();
        assert_eq!(r.status().as_u16(), 401);
    }

    #[tokio::test]
    async fn the_person_revoked_is_the_one_who_enrolled_under_the_users_names() {
        // Alice enrolled as alice.lee (her preferred_username); the
        // provider's SCIM userName is her email, which alone would give
        // `alice`, someone else's name.
        let people = Arc::new(crate::enroll::People::in_memory());
        people
            .bind(
                "alice.lee",
                "sub-alice",
                vec!["alice.lee".into(), "alice@acme.example".into()],
            )
            .unwrap();
        people
            .bind("alice", "sub-other", vec!["alice".into()])
            .unwrap();
        let s = setup_with(tempfile::tempdir().unwrap(), people.clone())
            .await
            .unwrap();
        let (_, user) = s
            .send(
                reqwest::Method::POST,
                "/Users",
                json!({"userName": "Alice@acme.example", "emails": [{"value": "alice@acme.example", "primary": true}]}),
            )
            .await;
        let id = user["id"].as_str().unwrap().to_owned();
        s.send(
            reqwest::Method::PATCH,
            &format!("/Users/{id}"),
            json!({"Operations": [{"op": "replace", "value": {"active": false}}]}),
        )
        .await;
        assert!(!s.trusted("desk"), "alice.lee is revoked");
        assert!(s.trusted("old"), "the other alice is not");

        // Deleting the user frees the name for another account.
        s.send(
            reqwest::Method::DELETE,
            &format!("/Users/{id}"),
            Value::Null,
        )
        .await;
        assert!(people.get("alice.lee").is_none());
    }

    #[tokio::test]
    async fn a_user_no_one_enrolled_as_revokes_no_one_and_is_audited() {
        let people = Arc::new(crate::enroll::People::in_memory());
        people
            .bind("alice", "sub-other", vec!["alice@other.example".into()])
            .unwrap();
        let s = setup_with(tempfile::tempdir().unwrap(), people)
            .await
            .unwrap();
        let (_, user) = s
            .send(
                reqwest::Method::POST,
                "/Users",
                json!({"userName": "alice@acme.example"}),
            )
            .await;
        let id = user["id"].as_str().unwrap();
        s.send(
            reqwest::Method::PATCH,
            &format!("/Users/{id}"),
            json!({"Operations": [{"op": "replace", "path": "active", "value": false}]}),
        )
        .await;
        assert!(s.trusted("old"), "alice belongs to another account");
        // An id this node never handed out (its state was lost, say).
        let (code, _) = s
            .send(reqwest::Method::DELETE, "/Users/ns-unknown", Value::Null)
            .await;
        assert_eq!(code, 404);
        let audit = noosphere_node::audit::read(&s.dir.path().join("audit.jsonl"));
        let states: Vec<&str> = audit.iter().filter_map(|e| e["state"].as_str()).collect();
        assert!(states.contains(&"no-person"), "{audit:?}");
        assert!(states.contains(&"unknown-user"), "{audit:?}");
    }

    #[tokio::test]
    async fn damaged_state_stops_the_node_and_ids_never_repeat() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("scim-state.json"), "{\"users\": {").unwrap();
        let people = Arc::new(crate::enroll::People::in_memory());
        let err = setup_with(dir, people.clone())
            .await
            .err()
            .expect("refused");
        assert!(format!("{err:#}").contains("damaged"), "{err:#}");

        // Two starts with no state hand out different ids.
        let mut ids = BTreeSet::new();
        for _ in 0..2 {
            let s = setup_with(tempfile::tempdir().unwrap(), people.clone())
                .await
                .unwrap();
            let (_, user) = s
                .send(reqwest::Method::POST, "/Users", json!({"userName": "ann"}))
                .await;
            let id = user["id"].as_str().unwrap().to_owned();
            assert_ne!(id, "ns-1");
            assert!(ids.insert(id));
        }
    }
}
