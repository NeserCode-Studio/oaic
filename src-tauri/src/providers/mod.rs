use std::time::Duration;

use serde_json::Value;

pub mod netease;
pub mod qq;

#[derive(Debug, Clone)]
pub struct ApiResponse {
    pub status: u16,
    pub headers: Value,
    pub body: Value,
    pub latency_ms: u64,
}

pub(crate) fn parse_response(
    response: reqwest::blocking::Response,
    elapsed: Duration,
) -> Result<ApiResponse, reqwest::Error> {
    let status = response.status().as_u16();
    let headers = response_headers(&response);
    let latency_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
    let body: Value = response.json()?;
    Ok(ApiResponse {
        status,
        headers,
        body,
        latency_ms,
    })
}

pub(crate) fn response_headers(response: &reqwest::blocking::Response) -> Value {
    let headers = response
        .headers()
        .iter()
        .map(|(name, value)| {
            (
                name.to_string(),
                Value::String(value.to_str().unwrap_or_default().to_string()),
            )
        })
        .collect::<serde_json::Map<_, _>>();
    Value::Object(headers)
}
