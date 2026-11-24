use std::{path::Path, process};

use app_template_lib::{
    evidence::{
        recorder::{EvidenceRecorder, RawEvidence},
        store::EvidenceStore,
    },
    providers::qq::{QqLoginClient, SignedApiResponse},
    security::session::AccountSessionStore,
};

const REFERENCE_REVISION: &str = "L-1124/QQMusicApi@c046788dd1f11daacc74da487cbbf1bcd8ac6f33";

fn main() {
    let root = project_root();
    let store =
        AccountSessionStore::new(root.join(".agent/session-vault")).unwrap_or_else(|error| {
            eprintln!("cannot open QQ session vault: {error}");
            process::exit(1);
        });
    let session = store.load("qq").unwrap_or_else(|error| {
        eprintln!("cannot decrypt QQ session: {error}");
        process::exit(1);
    });
    let Some(session) = session else {
        eprintln!("no stored QQ session; run qq_login_probe -- --poll --persist first");
        process::exit(2);
    };
    let client = QqLoginClient::new();
    let result = client
        .validate_stored_session(&session)
        .unwrap_or_else(|error| {
            eprintln!("QQ stored-session request failed: {error}");
            process::exit(1);
        });
    let response = &result.response;
    let outer_code = response.body["code"].as_i64().unwrap_or_default();
    let inner_code = response.body["req_0"]["code"].as_i64().unwrap_or_default();
    let succeeded = response.status == 200 && outer_code == 0 && inner_code == 0;
    record_evidence(&result, succeeded, outer_code, inner_code);
    if succeeded {
        println!("QQ stored session was accepted by the authenticated account endpoint.");
    } else {
        eprintln!(
            "QQ account endpoint returned HTTP {} and codes {outer_code}/{inner_code}",
            response.status
        );
        process::exit(2);
    }
}

fn record_evidence(result: &SignedApiResponse, succeeded: bool, outer_code: i64, inner_code: i64) {
    let store =
        EvidenceStore::new(project_root().join(".agent/evidence/api")).unwrap_or_else(|error| {
            eprintln!("cannot open evidence store: {error}");
            process::exit(1);
        });
    let recorder = EvidenceRecorder::new(store);
    let response = &result.response;
    let mut raw = RawEvidence::new(
        "qq",
        "account-status",
        "POST",
        "stored-session",
        REFERENCE_REVISION,
    )
    .request(
        "/cgi-bin/musicu.fcg",
        serde_json::json!({}),
        result.request_body.clone(),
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
    raw.error_code = (!succeeded).then(|| format!("QQ_ACCOUNT_STATUS_{outer_code}_{inner_code}"));
    raw.notes = "Restored a DPAPI-protected QQ session and called the authenticated VipLogin.VipLoginInter.vip_login_base endpoint. authst, cookies, tokens, account profile fields, and other credentials are redacted from evidence.".to_string();
    if let Err(error) = recorder.record(raw) {
        eprintln!("cannot record evidence: {error}");
    }
}

fn project_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("src-tauri must have a project root")
        .to_path_buf()
}
