//! Replaceable coordinator adapters. Black Shores never runs the coordinator; it submits
//! owner messages to an existing installation and collects the replies.
//!
//! `hermes` uses the Hermes Agent API server Runs API: `POST /v1/runs` with an
//! `Idempotency-Key`, polled through `GET /v1/runs/{id}`. A run that waits on a human
//! decision reports its prompts, answered with `POST /v1/runs/{id}/approval`; tool activity
//! is read from `GET /v1/runs/{id}/events` with `Last-Event-ID` replay. `fake` is a
//! deterministic in-process adapter for tests and development; it is always labelled as not
//! live.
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
    /// The run is paused on one or more approval prompts.
    WaitingForApproval(Vec<Prompt>),
    Completed(String),
    Failed(String),
    Retry(String),
    /// The provider no longer knows the run, so its result cannot be collected.
    Lost,
}

/// One approval the provider is waiting for. `generation` fences the answer to the exact
/// execution that asked, when the provider reports one.
#[derive(Clone, Debug, PartialEq)]
pub struct Prompt {
    pub id: String,
    pub generation: Option<i64>,
    pub command: String,
    pub description: String,
    pub choices: Vec<String>,
}

/// Decisions Black Shores relays. `always` would change the provider's permanent allowlist
/// beyond this conversation, so it is never offered or sent.
pub const CHOICES: [&str; 3] = ["once", "session", "deny"];

#[derive(Debug, PartialEq)]
pub enum Responded {
    Accepted,
    /// The provider no longer waits for this prompt (answered, timed out or run ended).
    Gone(String),
    /// Transient: try the same answer again later.
    Retry(String),
    Rejected(String),
}

/// A tool lifecycle event of a run, in provider sequence order.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolEvent {
    pub seq: i64,
    pub started: bool,
    pub tool: String,
    pub call_id: Option<String>,
    pub preview: String,
    pub error: bool,
    pub duration_ms: Option<i64>,
}

/// Result of a connection test, shown to the owner.
#[derive(Debug, PartialEq)]
pub struct Check {
    pub reachable: bool,
    /// `None` when the key could not be tested because the coordinator is unreachable.
    pub authorized: Option<bool>,
    pub detail: String,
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

    pub async fn respond(&self, run_id: &str, prompt: &Prompt, choice: &str) -> Responded {
        match self {
            Adapter::Hermes(h) => h.respond(run_id, prompt, choice).await,
            Adapter::Fake => fake_respond(run_id, prompt, choice),
        }
    }

    /// Whether the coordinator answers and accepts the configured key.
    pub async fn check(&self) -> Check {
        match self {
            Adapter::Hermes(h) => h.check().await,
            Adapter::Fake => Check {
                reachable: !fake().lock().unwrap().offline,
                authorized: Some(true),
                detail: "Test coordinator".into(),
            },
        }
    }

    /// Tool events after `after_seq` that are available now. Best effort: an empty list may
    /// also mean the provider no longer keeps the run's events.
    pub async fn events(&self, run_id: &str, after_seq: i64) -> Vec<ToolEvent> {
        match self {
            Adapter::Hermes(h) => h.events(run_id, after_seq).await,
            Adapter::Fake => fake_events(run_id, after_seq),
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
            "waiting_for_approval" => match prompts(&json) {
                prompts if prompts.is_empty() => Polled::Running,
                prompts => Polled::WaitingForApproval(prompts),
            },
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

    pub fn base(&self) -> &str {
        &self.base
    }

    async fn respond(&self, run_id: &str, prompt: &Prompt, choice: &str) -> Responded {
        // The canonical owner accepts exactly these fields; older servers take the id alone.
        let body = match prompt.generation {
            Some(generation) => json!({
                "request_id": prompt.id, "execution_generation": generation, "choice": choice,
            }),
            None => json!({"request_id": prompt.id, "choice": choice}),
        };
        let res = self
            .client
            .post(format!(
                "{}/v1/runs/{}/approval",
                self.base,
                urlencode(run_id)
            ))
            .bearer_auth(&self.key)
            .json(&body)
            .send()
            .await;
        let res = match res {
            Ok(res) => res,
            Err(e) => return Responded::Retry(transport_error(&e)),
        };
        let status = res.status();
        let json: Value = res.json().await.unwrap_or(Value::Null);
        match status.as_u16() {
            200..=299 => Responded::Accepted,
            404 | 409 => Responded::Gone(error_detail(&json, status)),
            429 | 500..=599 => Responded::Retry(error_detail(&json, status)),
            _ => Responded::Rejected(error_detail(&json, status)),
        }
    }

    /// Replay the run's event stream from `after_seq` and stop once it goes quiet. The
    /// stream stays open while the run lives, so it is read only as far as it has data.
    async fn events(&self, run_id: &str, after_seq: i64) -> Vec<ToolEvent> {
        let mut req = self
            .client
            .get(format!(
                "{}/v1/runs/{}/events",
                self.base,
                urlencode(run_id)
            ))
            .bearer_auth(&self.key)
            .header("Accept", "text/event-stream");
        if after_seq >= 0 {
            req = req.header("Last-Event-ID", after_seq.to_string());
        }
        let Ok(Ok(mut res)) = tokio::time::timeout(Duration::from_secs(5), req.send()).await else {
            return Vec::new();
        };
        if !res.status().is_success() {
            return Vec::new();
        }
        let started = tokio::time::Instant::now();
        let mut parser = SseParser::default();
        let mut events = Vec::new();
        while started.elapsed() < Duration::from_secs(3) {
            match tokio::time::timeout(Duration::from_millis(300), res.chunk()).await {
                Ok(Ok(Some(bytes))) => {
                    for data in parser.push(&bytes) {
                        if let Some(event) = tool_event(&data)
                            && event.seq > after_seq
                        {
                            events.push(event);
                        }
                    }
                }
                // Closed, failed or quiet: everything available now has been read.
                _ => break,
            }
        }
        events
    }

    async fn check(&self) -> Check {
        if !self.healthy().await {
            return Check {
                reachable: false,
                authorized: None,
                detail: format!("No answer from {}/health.", self.base),
            };
        }
        let res = self
            .client
            .get(format!("{}/v1/models", self.base))
            .bearer_auth(&self.key)
            .timeout(Duration::from_secs(5))
            .send()
            .await;
        let (authorized, detail) = match res {
            Ok(r) if r.status().is_success() => (Some(true), "Connected.".to_owned()),
            Ok(r) if matches!(r.status().as_u16(), 401 | 403) => (
                Some(false),
                "The coordinator refused the API key.".to_owned(),
            ),
            Ok(r) => (
                None,
                format!("The coordinator returned {}.", r.status().as_u16()),
            ),
            Err(e) => (None, transport_error(&e)),
        };
        Check {
            reachable: true,
            authorized,
            detail,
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

/// Approval prompts from a run status: the canonical owner's `pending_controls`, or the
/// single `approval` of older servers. Clarification prompts are not relayed yet.
pub fn prompts(status: &Value) -> Vec<Prompt> {
    let text = |v: &Value| v.as_str().unwrap_or("").to_owned();
    let choices = |v: &Value| -> Vec<String> {
        let offered: Vec<&str> = v
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        CHOICES
            .iter()
            .filter(|c| offered.is_empty() || offered.contains(c))
            .map(|c| (*c).to_owned())
            .collect()
    };
    if let Some(pending) = status["pending_controls"].as_array() {
        return pending
            .iter()
            .filter(|p| p["kind"] == "approval")
            .filter_map(|p| {
                Some(Prompt {
                    id: p["prompt_id"]
                        .as_str()
                        .filter(|id| !id.is_empty())?
                        .to_owned(),
                    generation: p["execution_generation"]
                        .as_i64()
                        .or_else(|| status["execution_generation"].as_i64()),
                    command: text(&p["command"]),
                    description: text(&p["description"]),
                    choices: choices(&p["choices"]),
                })
            })
            .collect();
    }
    let a = &status["approval"];
    match a["request_id"].as_str().filter(|id| !id.is_empty()) {
        Some(id) => vec![Prompt {
            id: id.to_owned(),
            generation: None,
            command: text(&a["command"]),
            description: text(&a["description"]),
            choices: choices(&a["choices"]),
        }],
        None => Vec::new(),
    }
}

/// Incremental Server-Sent Events framing: returns the `data` of each complete event.
#[derive(Default)]
pub struct SseParser {
    buf: Vec<u8>,
}

impl SseParser {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        // Split on raw bytes so a character cut across chunks is decoded only once whole.
        self.buf.retain(|b| *b != b'\r');
        while let Some(end) = self.buf.windows(2).position(|w| w == b"\n\n") {
            let frame: Vec<u8> = self.buf.drain(..end + 2).collect();
            let frame = String::from_utf8_lossy(&frame[..end]);
            let data: Vec<&str> = frame
                .lines()
                .filter_map(|l| l.strip_prefix("data:"))
                .map(|d| d.strip_prefix(' ').unwrap_or(d))
                .collect();
            if !data.is_empty() {
                out.push(data.join("\n"));
            }
        }
        out
    }
}

/// A `tool.started` or `tool.completed` run event; other events are ignored.
pub fn tool_event(data: &str) -> Option<ToolEvent> {
    let v: Value = serde_json::from_str(data).ok()?;
    let started = match v["event"].as_str()? {
        "tool.started" => true,
        "tool.completed" => false,
        _ => return None,
    };
    Some(ToolEvent {
        seq: v["seq"].as_i64()?,
        started,
        tool: v["tool"].as_str().unwrap_or("tool").to_owned(),
        call_id: v["tool_call_id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        preview: v["preview"].as_str().unwrap_or("").to_owned(),
        error: v["error"].as_bool().unwrap_or(false),
        duration_ms: v["duration"].as_f64().map(|d| (d * 1000.0).round() as i64),
    })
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
/// `[fail]` fails the run, `[reject]` refuses it, `[slow]` stays running until released,
/// `[approve]` waits for one approval prompt and `[tools]` reports two tool calls.
#[derive(Default)]
pub struct FakeState {
    pub offline: bool,
    pub runs: HashMap<String, (String, Result<String, String>)>,
    pub by_key: HashMap<String, String>,
    pub submissions: Vec<(String, String, usize)>,
    pub held: bool,
    /// Approval prompts by run: (prompt, answer once given).
    pub prompts: HashMap<String, (Prompt, Option<String>)>,
    /// Every answer received: (run, prompt id, choice).
    pub answers: Vec<(String, String, String)>,
    pub events: HashMap<String, Vec<ToolEvent>>,
    /// Lets a test expire a prompt as if the provider's approval timeout elapsed.
    pub expired: bool,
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
    if turn.text.contains("[approve]") {
        let prompt = Prompt {
            id: format!("{run}-prompt"),
            generation: Some(1),
            command: "rm -rf build/".into(),
            description: "recursive delete".into(),
            choices: CHOICES.iter().map(|c| (*c).to_owned()).collect(),
        };
        f.prompts.insert(run.clone(), (prompt, None));
    }
    if turn.text.contains("[tools]") {
        let event = |seq, started, preview: &str| ToolEvent {
            seq,
            started,
            tool: "terminal".into(),
            call_id: Some(format!("{run}-call")),
            preview: preview.into(),
            error: false,
            duration_ms: (!started).then_some(1250),
        };
        f.events.insert(
            run.clone(),
            vec![event(0, true, "ls -la"), event(1, false, "total 0")],
        );
    }
    f.runs.insert(run.clone(), (turn.text.to_owned(), outcome));
    Submitted::Accepted(run)
}

fn fake_respond(run_id: &str, prompt: &Prompt, choice: &str) -> Responded {
    let mut f = fake().lock().unwrap();
    if f.offline {
        return Responded::Retry("the coordinator is unreachable".into());
    }
    f.answers
        .push((run_id.to_owned(), prompt.id.clone(), choice.to_owned()));
    let expired = f.expired;
    match f.prompts.get_mut(run_id) {
        Some((p, answer @ None)) if p.id == prompt.id && p.generation == prompt.generation => {
            if expired {
                return Responded::Gone("coordinator returned 409 (approval_not_pending)".into());
            }
            *answer = Some(choice.to_owned());
            Responded::Accepted
        }
        _ => Responded::Gone("coordinator returned 409 (approval_not_pending)".into()),
    }
}

fn fake_events(run_id: &str, after_seq: i64) -> Vec<ToolEvent> {
    let f = fake().lock().unwrap();
    f.events
        .get(run_id)
        .map(|e| e.iter().filter(|e| e.seq > after_seq).cloned().collect())
        .unwrap_or_default()
}

fn fake_poll(run_id: &str) -> Polled {
    let f = fake().lock().unwrap();
    if f.offline {
        return Polled::Retry("the coordinator is unreachable".into());
    }
    match f.prompts.get(run_id) {
        Some((_, None)) if f.expired => {
            return Polled::Completed("The command was not approved in time.".into());
        }
        Some((prompt, None)) => return Polled::WaitingForApproval(vec![prompt.clone()]),
        Some((_, Some(choice))) if choice == "deny" => {
            return Polled::Completed("Understood, I did not run it.".into());
        }
        Some((_, Some(choice))) => {
            return Polled::Completed(format!("Approved ({choice}); build/ removed."));
        }
        None => {}
    }
    match f.runs.get(run_id) {
        None => Polled::Lost,
        Some((text, _)) if text.contains("[slow]") && f.held => Polled::Running,
        Some((_, Ok(reply))) => Polled::Completed(reply.clone()),
        Some((_, Err(e))) => Polled::Failed(e.clone()),
    }
}
