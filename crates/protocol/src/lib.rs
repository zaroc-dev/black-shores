//! Messages exchanged between the Black Shores server and an outbound worker.
//!
//! Requests reject unknown fields so a worker cannot smuggle extra intent past the
//! server. Responses tolerate additions so an older worker keeps working.
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Seconds a lease survives without a heartbeat.
pub const LEASE_SECONDS: u64 = 30;
/// The deterministic adapter over trusted synthetic fixtures.
pub const ORIGIN_FAKE: &str = "fake";
/// A provider adapter. The server refuses its claims until the isolation trial passes.
pub const ORIGIN_REAL: &str = "real";
/// The only runtime a fake-origin worker may serve.
pub const FAKE_RUNTIME: &str = "fake";
/// Error code for a write that does not carry the current epoch of a live lease.
pub const STALE_EPOCH: &str = "stale_epoch";
/// Largest output the server accepts, in bytes.
pub const MAX_OUTPUT_BYTES: usize = 1 << 20;
/// Outputs the server retains until general outputs land, with their media types.
pub const OUTPUT_FILES: &[(&str, &str)] =
    &[("index.html", "text/html"), ("report.md", "text/markdown")];

pub fn media_type(name: &str) -> Option<&'static str> {
    OUTPUT_FILES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, m)| *m)
}

pub const CLAIM_PATH: &str = "/api/worker/claim";

pub fn heartbeat_path(run: &str) -> String {
    format!("/api/worker/runs/{run}/heartbeat")
}
pub fn events_path(run: &str) -> String {
    format!("/api/worker/runs/{run}/events")
}
pub fn outputs_path(run: &str) -> String {
    format!("/api/worker/runs/{run}/outputs")
}
pub fn complete_path(run: &str) -> String {
    format!("/api/worker/runs/{run}/complete")
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClaimRequest {
    pub idempotency_key: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ClaimResponse {
    pub lease: Option<Lease>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Lease {
    pub run_id: String,
    pub issue_id: String,
    pub epoch: i64,
    pub expires_at: Value,
    pub adapter_origin: String,
    /// The pinned manifest. Its text fields are data for the runtime, never commands.
    pub manifest: Value,
    pub manifest_digest: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HeartbeatRequest {
    pub epoch: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HeartbeatResponse {
    pub expires_at: Value,
    pub stop_requested: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EventRequest {
    pub epoch: i64,
    pub seq: i32,
    /// `progress`, `tool`, `log` or `usage`.
    pub kind: String,
    pub message: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OutputRequest {
    pub epoch: i64,
    pub name: String,
    pub media_type: String,
    pub content: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompleteRequest {
    pub epoch: i64,
    pub exit_code: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

/// The server's error envelope. `state` and `currentEpoch` accompany `stale_epoch`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ErrorBody {
    pub error: String,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub current_epoch: Option<i64>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn requests_reject_unknown_fields_and_use_camel_case() {
        let ok: CompleteRequest =
            serde_json::from_value(json!({"epoch": 2, "exitCode": 0})).unwrap();
        assert_eq!(ok.exit_code, 0);
        assert!(
            serde_json::from_value::<CompleteRequest>(
                json!({"epoch": 2, "exitCode": 0, "actorId": "owner"})
            )
            .is_err()
        );
        let hb = serde_json::to_value(HeartbeatRequest {
            epoch: 1,
            message: None,
        })
        .unwrap();
        assert_eq!(hb, json!({"epoch": 1}));
    }

    #[test]
    fn only_trusted_output_names_have_media_types() {
        assert_eq!(media_type("report.md"), Some("text/markdown"));
        assert_eq!(media_type("index.html"), Some("text/html"));
        assert_eq!(media_type("../report.md"), None);
        assert_eq!(heartbeat_path("r1"), "/api/worker/runs/r1/heartbeat");
    }
}
