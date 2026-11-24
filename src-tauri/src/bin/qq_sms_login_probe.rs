use std::{env, path::Path, process};

use app_template_lib::{
    evidence::{
        recorder::{EvidenceRecorder, RawEvidence},
        store::EvidenceStore,
    },
    providers::qq::{session_from_login_response, QqLoginClient, SignedApiResponse},
    security::session::AccountSessionStore,
};

const REFERENCE_REVISION: &str = "L-1124/QQMusicApi@c046788dd1f11daacc74da487cbbf1bcd8ac6f33";

fn main() {
    let action = env::args().nth(1).unwrap_or_else(|| {
        fail("usage: qq_sms_login_probe <send|login> [--persist]; credentials are read from environment variables")
    });
    let persist = env::args().any(|arg| arg == "--persist");
    let open_verification = env::args().any(|arg| arg == "--open-verification");
    if persist && action != "login" {
        fail("--persist is only valid for the login action");
    }
    if open_verification && action != "send" {
        fail("--open-verification is only valid for the send action");
    }
    let phone = required_env("OAIC_QQ_PHONE");
    let country_code = env::var("OAIC_QQ_COUNTRY_CODE").unwrap_or_else(|_| "86".to_string());
    let client = QqLoginClient::new();

    match action.as_str() {
        "send" => {
            let result = client
                .send_sms_code(&phone, &country_code)
                .unwrap_or_else(|error| fail(&format!("send QQ SMS request failed: {error}")));
            let (outer_code, inner_code) = response_codes(&result);
            let succeeded = result.response.status == 200 && outer_code == 0 && inner_code == 0;
            record_sms_evidence("send", &result, succeeded, outer_code, inner_code);
            match inner_code {
                0 if succeeded => {
                    println!("QQ SMS code request accepted; phone and response credentials were not persisted.")
                }
                20276 => {
                    if open_verification {
                        let url = result.response.body["req_0"]["data"]["securityURL"]
                            .as_str()
                            .unwrap_or_default();
                        open_behavior_verification(url);
                        println!("Behavior verification opened in the browser; no SMS was sent. Complete it, then choose when to retry.");
                    } else {
                        fail("QQ requires behavior verification before sending the SMS code; rerun with --open-verification when ready");
                    }
                }
                100001 => fail("QQ SMS rate limit reached; do not retry immediately"),
                _ => fail(&format!(
                    "QQ SMS send returned HTTP {} and codes {outer_code}/{inner_code}",
                    result.response.status
                )),
            }
        }
        "login" => {
            let captcha = required_env("OAIC_QQ_SMS_CODE");
            let result = client
                .login_with_sms(&phone, &country_code, &captcha)
                .unwrap_or_else(|error| fail(&format!("QQ SMS login request failed: {error}")));
            let (outer_code, inner_code) = response_codes(&result);
            let music_key = result.response.body["req_0"]["data"]["musickey"]
                .as_str()
                .unwrap_or_default();
            let succeeded = result.response.status == 200
                && outer_code == 0
                && inner_code == 0
                && !music_key.is_empty();
            record_sms_evidence("login", &result, succeeded, outer_code, inner_code);
            if !succeeded {
                fail(&format!(
                    "QQ SMS login returned HTTP {} and codes {outer_code}/{inner_code}",
                    result.response.status
                ));
            }
            if persist {
                let saved_at_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64;
                let session = session_from_login_response(&result.response, saved_at_ms)
                    .unwrap_or_else(|error| fail(&format!("cannot map QQ SMS session: {error}")));
                let store = AccountSessionStore::new(project_root().join(".agent/session-vault"))
                    .unwrap_or_else(|error| {
                        fail(&format!("cannot open QQ session vault: {error}"))
                    });
                store
                    .save(&session)
                    .unwrap_or_else(|error| fail(&format!("cannot save QQ SMS session: {error}")));
                println!("QQ SMS login succeeded; the session was saved in the DPAPI vault.");
            } else {
                println!(
                    "QQ SMS login succeeded; session credentials were not printed or persisted."
                );
            }
        }
        _ => fail("unknown action; use send or login"),
    }
}

fn response_codes(result: &SignedApiResponse) -> (i64, i64) {
    (
        result.response.body["code"].as_i64().unwrap_or(-1),
        result.response.body["req_0"]["code"].as_i64().unwrap_or(-1),
    )
}

fn record_sms_evidence(
    action: &str,
    result: &SignedApiResponse,
    succeeded: bool,
    outer_code: i64,
    inner_code: i64,
) {
    let store = EvidenceStore::new(project_root().join(".agent/evidence/api"))
        .unwrap_or_else(|error| fail(&format!("cannot open evidence store: {error}")));
    let recorder = EvidenceRecorder::new(store);
    let response = &result.response;
    let is_login = action == "login";
    let mut request_body = result.request_body.clone();
    request_body["req_0"]["param"]["phoneNo"] =
        serde_json::Value::String("redacted-before-capture".to_string());
    if is_login {
        request_body["req_0"]["param"]["code"] =
            serde_json::Value::String("redacted-before-capture".to_string());
    }
    let mut raw = RawEvidence::new(
        "qq",
        if is_login {
            "login-sms"
        } else {
            "login-sms-send"
        },
        "POST",
        "sms-login",
        REFERENCE_REVISION,
    )
    .request(
        "/cgi-bin/musicu.fcg",
        serde_json::json!({}),
        request_body,
        serde_json::json!({
            "User-Agent": "QQMusic Android WebView",
            "Origin": "https://y.qq.com",
            "Referer": "https://y.qq.com/m/client/qr_code_login/index.html",
            "Content-Type": "application/json"
        }),
    )
    .response(
        response.status,
        response.headers.clone(),
        response.body.clone(),
    )
    .outcome(
        response.latency_ms,
        if succeeded { "success" } else { "failure" },
    );
    raw.error_code = (!succeeded).then(|| {
        format!(
            "QQ_SMS_{}_{}_{}",
            if is_login { "LOGIN" } else { "SEND" },
            outer_code,
            inner_code
        )
    });
    raw.notes = format!(
        "QQ {action} probe using the pinned Android protocol reference. Phone and SMS code are redacted before capture. Behavior-verification URLs, cookies, tokens, and account credentials are sanitized. Optional real-session persistence uses the separate DPAPI vault."
    );
    if let Err(error) = recorder.record(raw) {
        eprintln!("cannot record evidence: {error}");
    }
}

fn required_env(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| fail(&format!("required environment variable: {name}")))
}

fn project_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("src-tauri must have a project root")
        .to_path_buf()
}

fn open_behavior_verification(url: &str) {
    let parsed = reqwest::Url::parse(url)
        .unwrap_or_else(|_| fail("QQ behavior-verification URL is invalid"));
    if parsed.scheme() != "https" || parsed.host_str().is_none() || url.len() > 4_096 {
        fail("QQ behavior-verification URL must be a bounded HTTPS URL");
    }
    let mut child = process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn()
        .unwrap_or_else(|error| fail(&format!("cannot open behavior verification: {error}")));
    let status = child.wait().unwrap_or_else(|error| {
        fail(&format!(
            "cannot finish behavior-verification launch: {error}"
        ))
    });
    if !status.success() {
        fail("Windows could not open the behavior-verification URL");
    }
}

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    process::exit(1)
}
