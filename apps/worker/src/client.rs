//! Authenticated HTTP client for the worker protocol.
use black_shores_protocol as p;
use serde::{Serialize, de::DeserializeOwned};

#[derive(Debug, Clone, PartialEq)]
pub enum ClientError {
    /// The lease no longer accepts this epoch: stop the task and write nothing more.
    Fenced { state: String },
    /// The server refused the request for another reason; retrying will not help.
    Rejected { status: u16, error: String },
    /// No answer. The request may or may not have applied; retry it unchanged.
    Transport(String),
}

#[derive(Clone)]
pub struct Client {
    base: String,
    token: String,
    http: reqwest::Client,
}

impl Client {
    pub fn new(base: &str, token: &str) -> Self {
        Self {
            base: base.trim_end_matches('/').to_owned(),
            token: token.trim().to_owned(),
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .expect("HTTP client"),
        }
    }

    async fn post<B: Serialize, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, ClientError> {
        let res = self
            .http
            .post(format!("{}{path}", self.base))
            .bearer_auth(&self.token)
            .json(body)
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.without_url().to_string()))?;
        let status = res.status();
        let bytes = res
            .bytes()
            .await
            .map_err(|e| ClientError::Transport(e.without_url().to_string()))?;
        if status.is_success() {
            return serde_json::from_slice(&bytes).map_err(|e| ClientError::Rejected {
                status: status.as_u16(),
                error: format!("unreadable response: {e}"),
            });
        }
        let err: p::ErrorBody = serde_json::from_slice(&bytes).unwrap_or_default();
        if status.as_u16() == 409 && err.error == p::STALE_EPOCH {
            return Err(ClientError::Fenced {
                state: err.state.unwrap_or_default(),
            });
        }
        if status.is_server_error() {
            return Err(ClientError::Transport(format!("server error {status}")));
        }
        Err(ClientError::Rejected {
            status: status.as_u16(),
            error: err.reason.or(Some(err.error)).unwrap_or_default(),
        })
    }

    pub async fn claim(&self, key: &str) -> Result<p::ClaimResponse, ClientError> {
        let req = p::ClaimRequest {
            idempotency_key: key.to_owned(),
        };
        self.post(p::CLAIM_PATH, &req).await
    }

    pub async fn heartbeat(
        &self,
        run: &str,
        req: &p::HeartbeatRequest,
    ) -> Result<p::HeartbeatResponse, ClientError> {
        self.post(&p::heartbeat_path(run), req).await
    }

    pub async fn event(
        &self,
        run: &str,
        req: &p::EventRequest,
    ) -> Result<serde_json::Value, ClientError> {
        self.post(&p::events_path(run), req).await
    }

    pub async fn output(
        &self,
        run: &str,
        req: &p::OutputRequest,
    ) -> Result<serde_json::Value, ClientError> {
        self.post(&p::outputs_path(run), req).await
    }

    pub async fn complete(
        &self,
        run: &str,
        req: &p::CompleteRequest,
    ) -> Result<serde_json::Value, ClientError> {
        self.post(&p::complete_path(run), req).await
    }
}
