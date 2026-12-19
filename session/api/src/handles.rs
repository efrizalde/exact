//! Long work retained by the session, independently of its starting connection.
use serde::{Deserialize, Serialize};

/// Each invocation supplies its own walk bounds and fixtures to the resident session.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VerifyRequest {
    pub depth: Option<u32>,
    pub states: Option<u64>,
    pub merge: Option<String>,
    #[serde(default)]
    pub offline_images: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OpenVerdict {
    pub result: serde_json::Value,
    pub text: String,
    pub findings: Vec<exact_session_host::Diagnostic>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkHandle {
    pub handle: String,
    pub kind: String,
    pub host: String,
    pub url: String,
    pub started_at_ms: u64,
    /// running, passed, or refused; refused retains the blocking form's verdict.
    pub state: String,
    pub stage: String,
    pub stage_elapsed_ms: u64,
    pub verdict: Option<OpenVerdict>,
}
