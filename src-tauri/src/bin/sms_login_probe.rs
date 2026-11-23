use std::{env, path::Path, process};

use app_template_lib::{
    evidence::{
        recorder::{EvidenceRecorder, RawEvidence},
        store::EvidenceStore,
    },
    providers::{netease::SmsLoginClient, ApiResponse},
};

const REFERENCE_REVISION: &str = "npm-4.34.1";

fn main() {
    let action = env::args().nth(1).unwrap_or_else(|| {
        fail("usage: sms_login_probe <send|login>; credentials are read from environment variables")
    });
    let phone = required_env("OAIC_NETEASE_PHONE");
    let country_code = env::var("OAIC_NETEASE_COUNTRY_CODE").unwrap_or_else(|_| "86".to_string());
    let client = SmsLoginClient::new();
    let recorder = evidence_recorder();

    match action.as_str() {
        "send" => {
            let response = client
                .send_sms_code(&phone, &country_code)
                .unwrap_or_else(|error| {
                    eprintln!("send SMS request failed: {error}");
                    process::exit(1);
                });
            let code = response.body["code"].as_i64().unwrap_or_default();
            record_sms_evidence(&recorder, "send", &response, &country_code, None);
            if code == 200 {
                println!("SMS code request accepted; no phone number or response credential was persisted.");
            } else {
                eprintln!("SMS code request returned body code {code}");
                process::exit(2);
            }
        }
        "login" => {
            let captcha = required_env("OAIC_NETEASE_SMS_CODE");
            let response = client
                .login_with_sms(&phone, &country_code, &captcha)
                .unwrap_or_else(|error| {
                    eprintln!("SMS login request failed: {error}");
                    process::exit(1);
                });
            let code = response.body["code"].as_i64().unwrap_or_default();
            record_sms_evidence(&recorder, "login", &response, &country_code, Some(&captcha));
            if code == 200 {
                println!("SMS login succeeded; session cookies were not persisted.");
            } else {
                eprintln!("SMS login returned body code {code}");
                process::exit(2);
            }
        }
        _ => fail("unknown action; use send or login"),
    }
}

fn required_env(name: &str) -> String {
    env::var(name)
        .unwrap_or_else(|_| fail(format!("required environment variable: {name}").as_str()))
}

fn evidence_recorder() -> EvidenceRecorder {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("src-tauri must have a project root")
        .join(".agent/evidence/api");
    let store = EvidenceStore::new(root).unwrap_or_else(|error| {
        eprintln!("cannot open evidence store: {error}");
        process::exit(1);
    });
    EvidenceRecorder::new(store)
}

fn record_sms_evidence(
    recorder: &EvidenceRecorder,
    action: &str,
    response: &ApiResponse,
    country_code: &str,
    captcha: Option<&str>,
) {
    let is_login = action == "login";
    let code = response.body["code"].as_i64().unwrap_or_default();
    let outcome = if code == 200 { "success" } else { "failure" };
    let endpoint = if is_login {
        "login-sms"
    } else {
        "login-sms-send"
    };
    let path = if is_login {
        "/api/w/login/cellphone"
    } else {
        "/api/sms/captcha/sent"
    };
    let body = if is_login {
        serde_json::json!({
            "type": "1",
            "https": "true",
            "phone": "redacted-before-capture",
            "countrycode": country_code,
            "captcha": captcha.unwrap_or_default(),
            "remember": "true",
            "secureCaptcha": ""
        })
    } else {
        serde_json::json!({
            "ctcode": country_code,
            "secrete": "music_middleuser_pclogin",
            "cellphone": "redacted-before-capture"
        })
    };
    let mut raw = RawEvidence::new("netease", endpoint, "POST", "sms-login", REFERENCE_REVISION)
        .request(
            path,
            serde_json::json!({}),
            body,
            serde_json::json!({
                "Referer": "https://music.163.com",
                "User-Agent": "Mozilla/5.0"
            }),
        )
        .response(
            response.status,
            response.headers.clone(),
            response.body.clone(),
        )
        .outcome(response.latency_ms, outcome);
    raw.error_code = (code != 200).then(|| format!("SMS_{code}"));
    raw.notes = "Direct upstream SMS probe; phone, SMS code, cookies, tokens, and account credentials are redacted and not persisted.".to_string();

    if let Err(error) = recorder.record(raw) {
        eprintln!("cannot record evidence: {error}");
    }
}

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    process::exit(1)
}
