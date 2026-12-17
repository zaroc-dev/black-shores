//! Replaceable coordinator adapters. Black Shores never runs the coordinator; it submits
//! owner messages to an existing installation and collects the replies.
//!
//! `hermes` uses the Hermes Agent API server Runs API: `POST /v1/runs` with an
//! `Idempotency-Key`, polled through `GET /v1/runs/{id}`. `fake` is a deterministic
//! in-process adapter for tests and development; it is always labelled as not live.
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock, RwLock},
    time::Duration,
};

pub struct Turn<'a> {
    /// Stable per delivery attempt generation; repeating it never runs the work twice.
    pub idempotency_key: &'a str,
    pub session_id: &'a str,
    pub text: &'a str,
    /// Earlier turns to seed a new provider session: (`user` | `assistant`, text).
    pub history: Vec<(&'static str, String)>,
}

#[derive(Debug, PartialEq)]
pub enum Submitted {
    Accepted(String),
    /// Transient: the coordinator is unreachable or busy. Try again later with the same key.
    Retry(String),
    Rejected(String),
}

#[derive(Debug, PartialEq)]
pub enum Polled {
    Running,
    Completed(String),
    Failed(String),
    Retry(String),
    /// The provider no longer knows the run, so its result cannot be collected.
    Lost,
}

pub enum Adapter {
    Hermes(Hermes),
    Fake,
}

pub struct Settings {
    pub name: String,
    pub adapter: Option<Adapter>,
}

static SETTINGS: RwLock<Option<&'static Settings>> = RwLock::new(None);

pub fn settings() -> &'static Settings {
    if let Some(s) = *SETTINGS.read().unwrap() {
        return s;
    }
    static NONE: OnceLock<Settings> = OnceLock::new();
    NONE.get_or_init(|| Settings {
        name: "Shorekeeper".into(),
        adapter: None,
    })
}

pub fn install(settings: Settings) {
    *SETTINGS.write().unwrap() = Some(Box::leak(Box::new(settings)));
}

#[cfg(test)]
pub fn uninstall() {
    *SETTINGS.write().unwrap() = None;
}

/// Read adapter configuration from the environment. The API key comes from a file so
/// it never appears in process arguments, unit files or the database.
pub fn from_env(stub_mode: bool) -> crate::Result<Settings> {
    let var = |n: &str| std::env::var(n).ok().filter(|v| !v.trim().is_empty());
    let name = var("BS_COORDINATOR_NAME").unwrap_or_else(|| "Shorekeeper".into());
    let adapter = match var("BS_COORDINATOR").as_deref() {
        None | Some("none") => None,
        Some("fake") if stub_mode => Some(Adapter::Fake),
        Some("fake") => {
            return Err("BS_COORDINATOR=fake requires BS_AUTH_MODE=local_test_stub".into());
        }
        Some("hermes") => {
            let base = var("BS_COORDINATOR_URL").unwrap_or_else(|| "http://127.0.0.1:8642".into());
            if !(base.starts_with("http://") || base.starts_with("https://")) {
                return Err("BS_COORDINATOR_URL must be an http(s) URL".into());
            }
            let key_file = var("BS_COORDINATOR_KEY_FILE")
                .ok_or("BS_COORDINATOR=hermes requires BS_COORDINATOR_KEY_FILE")?;
            let key = std::fs::read_to_string(&key_file)
                .map_err(|e| format!("cannot read BS_COORDINATOR_KEY_FILE: {e}"))?
                .trim()
                .to_owned();
            if key.is_empty() {
                return Err("BS_COORDINATOR_KEY_FILE is empty".into());
            }
            Some(Adapter::Hermes(Hermes::new(
                base.trim_end_matches('/'),
                key,
            )?))
        }
        Some(other) => return Err(format!("unknown BS_COORDINATOR: {other}").into()),
    };
    Ok(Settings { name, adapter })
}

impl Adapter {
    pub fn label(&self) -> &'static str {
        match self {
            Adapter::Hermes(_) => "hermes",
            Adapter::Fake => "fake",
        }
    }

    pub async fn submit(&self, turn: &Turn<'_>) -> Submitted {
        match self {
            Adapter::Hermes(h) => h.submit(turn).await,
            Adapter::Fake => fake_submit(turn),
        }
    }

    pub async fn poll(&self, run_id: &str) -> Polled {
        match self {
            Adapter::Hermes(h) => h.poll(run_id).await,
            Adapter::Fake => fake_poll(run_id),
        }
    }

    pub async fn healthy(&self) -> bool {
        match self {
            Adapter::Hermes(h) => h.healthy().await,
            Adapter::Fake => !fake().lock().unwrap().offline,
        }
    }
}

pub struct Hermes {
    base: String,
    key: String,
    client: reqwest::Client,
}

impl Hermes {
    pub fn new(base: &str, key: String) -> crate::Result<Self> {
        Ok(Self {
            base: base.to_owned(),
            key,
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .connect_timeout(Duration::from_secs(5))
                .build()?,
        })
    }

    async fn submit(&self, turn: &Turn<'_>) -> Submitted {
        let mut body = json!({"input": turn.text, "session_id": turn.session_id});
        if !turn.history.is_empty() {
            body["conversation_history"] = turn
                .history
                .iter()
                .map(|(role, content)| json!({"role": role, "content": content}))
                .collect();
        }
        let res = self
            .client
            .post(format!("{}/v1/runs", self.base))
            .bearer_auth(&self.key)
            .header("Idempotency-Key", turn.idempotency_key)
            .json(&body)
            .send()
            .await;
        let res = match res {
            Ok(res) => res,
            Err(e) => return Submitted::Retry(transport_error(&e)),
        };
        let status = res.status();
        let json: Value = res.json().await.unwrap_or(Value::Null);
        if status.is_success() {
            return match json["run_id"].as_str() {
                Some(id) => Submitted::Accepted(id.to_owned()),
                None => Submitted::Rejected("coordinator response had no run id".into()),
            };
        }
        let detail = error_detail(&json, status);
        if status.as_u16() == 429 || status.is_server_error() {
            Submitted::Retry(detail)
        } else {
            Submitted::Rejected(detail)
        }
    }

    async fn poll(&self, run_id: &str) -> Polled {
        let res = self
            .client
            .get(format!("{}/v1/runs/{}", self.base, urlencode(run_id)))
            .bearer_auth(&self.key)
            .send()
            .await;
        let res = match res {
            Ok(res) => res,
            Err(e) => return Polled::Retry(transport_error(&e)),
        };
        let status = res.status();
        if status.as_u16() == 404 {
            return Polled::Lost;
        }
        let json: Value = res.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            return Polled::Retry(error_detail(&json, status));
        }
        match json["status"].as_str().unwrap_or("") {
            "completed" => Polled::Completed(output_text(&json["output"])),
            s @ ("failed" | "cancelled" | "interrupted") => {
                let detail = json["error"]
                    .as_str()
                    .or_else(|| json["error"]["message"].as_str())
                    .unwrap_or(s);
                Polled::Failed(format!("The coordinator run {s}: {detail}"))
            }
            _ => Polled::Running,
        }
    }

    async fn healthy(&self) -> bool {
        matches!(
            self.client
                .get(format!("{}/health", self.base))
                .timeout(Duration::from_secs(5))
                .send()
                .await,
            Ok(res) if res.status().is_success()
        )
    }
}

fn transport_error(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "the coordinator did not respond in time".into()
    } else if e.is_connect() {
        "the coordinator is unreachable".into()
    } else {
        "the coordinator request failed".into()
    }
}

fn error_detail(json: &Value, status: reqwest::StatusCode) -> String {
    let code = json["error"]["code"]
        .as_str()
        .or_else(|| json["error"].as_str())
        .or_else(|| json["code"].as_str());
    match code {
        Some(code) => format!("coordinator returned {} ({code})", status.as_u16()),
        None => format!("coordinator returned {}", status.as_u16()),
    }
}

fn output_text(output: &Value) -> String {
    match output {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn urlencode(raw: &str) -> String {
    raw.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Deterministic test coordinator. Like Hermes, a repeated idempotency key returns the
/// original run instead of running again. Message markers control the outcome:
/// `[fail]` fails the run, `[reject]` refuses it, `[slow]` stays running until released.
#[derive(Default)]
pub struct FakeState {
    pub offline: bool,
    pub runs: HashMap<String, (String, Result<String, String>)>,
    pub by_key: HashMap<String, String>,
    pub submissions: Vec<(String, String, usize)>,
    pub held: bool,
}

pub fn fake() -> &'static Mutex<FakeState> {
    static FAKE: OnceLock<Mutex<FakeState>> = OnceLock::new();
    FAKE.get_or_init(Mutex::default)
}

fn fake_submit(turn: &Turn<'_>) -> Submitted {
    let mut f = fake().lock().unwrap();
    if f.offline {
        return Submitted::Retry("the coordinator is unreachable".into());
    }
    if let Some(run) = f.by_key.get(turn.idempotency_key) {
        return Submitted::Accepted(run.clone());
    }
    if turn.text.contains("[reject]") {
        return Submitted::Rejected("coordinator returned 400 (invalid_params)".into());
    }
    let run = format!("fake-run-{}", f.runs.len() + 1);
    let outcome = if turn.text.contains("[fail]") {
        Err("The coordinator run failed: fake failure".into())
    } else {
        Ok(format!(
            "Test reply {} in {}: {}",
            f.runs.len() + 1,
            turn.session_id,
            turn.text
        ))
    };
    f.submissions.push((
        turn.session_id.to_owned(),
        turn.text.to_owned(),
        turn.history.len(),
    ));
    f.by_key
        .insert(turn.idempotency_key.to_owned(), run.clone());
    f.runs.insert(run.clone(), (turn.text.to_owned(), outcome));
    Submitted::Accepted(run)
}

fn fake_poll(run_id: &str) -> Polled {
    let f = fake().lock().unwrap();
    if f.offline {
        return Polled::Retry("the coordinator is unreachable".into());
    }
    match f.runs.get(run_id) {
        None => Polled::Lost,
        Some((text, _)) if text.contains("[slow]") && f.held => Polled::Running,
        Some((_, Ok(reply))) => Polled::Completed(reply.clone()),
        Some((_, Err(e))) => Polled::Failed(e.clone()),
    }
}
