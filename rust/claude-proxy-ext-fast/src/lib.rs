pub mod quota;
pub mod redact;

#[cfg(not(test))]
mod bindings {
    use napi::bindgen_prelude::Uint32Array;
    use napi_derive::napi;

    use crate::{quota, redact};

    #[napi(object)]
    pub struct JsWmicProcessInfo {
        pub pid: u32,
        pub csrf_token: String,
        pub command_line: String,
    }

    /// Parses and aggregates `/account-limits` JSON in a single streaming Rust pass, returning
    /// the compact aggregated JSON in one N-API boundary crossing (avoids thousands of per-property
    /// N-API calls for large account pools).
    #[napi]
    pub fn process_quota_json(raw_json: String) -> napi::Result<String> {
        let q = quota::process_quota_json(&raw_json).map_err(napi::Error::from_reason)?;
        serde_json::to_string(&q).map_err(|e| napi::Error::from_reason(e.to_string()))
    }

    #[napi]
    pub fn parse_wmic_output(stdout: String) -> Option<JsWmicProcessInfo> {
        quota::parse_wmic_output(&stdout).map(|info| JsWmicProcessInfo {
            pid: info.pid,
            csrf_token: info.csrf_token,
            command_line: info.command_line,
        })
    }

    #[napi]
    pub fn parse_netstat_ports(stdout: String, wanted_pid: Option<i64>) -> Uint32Array {
        Uint32Array::new(quota::parse_netstat_ports(&stdout, wanted_pid))
    }

    #[napi]
    pub fn redact_secrets(text: String) -> String {
        redact::redact_secrets(&text)
    }

    #[napi]
    pub fn redact_secrets_batch(texts: Vec<String>) -> Vec<String> {
        texts.iter().map(|s| redact::redact_secrets(s)).collect()
    }
}
