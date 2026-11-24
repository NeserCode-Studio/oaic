use std::{env, path::Path, process};

use app_template_lib::{
    evidence::{
        recorder::{EvidenceRecorder, RawEvidence},
        store::EvidenceStore,
    },
    providers::{
        netease::{NeteaseDeviceClient, RegistrationStatus},
        ApiResponse,
    },
    security::session::AccountSessionStore,
};

const REFERENCE_REVISION: &str =
    "NeteaseCloudMusicApiEnhanced/api-enhanced@23d9e9d7ee5dfeccfc3b15916ccd9da1f76d3ea4";

fn main() {
    let action = env::args().nth(1).unwrap_or_else(|| {
        fail(
            "usage: netease_device_probe <status|register|record-failure>; only register performs live requests",
        )
    });
    let store = AccountSessionStore::new(project_root().join(".agent/session-vault"))
        .unwrap_or_else(|error| fail(&format!("cannot open Netease device vault: {error}")));
    let mut client = NeteaseDeviceClient::with_session_store(store)
        .unwrap_or_else(|error| fail(&format!("cannot restore Netease device: {error}")));

    match action.as_str() {
        "status" => {
            match client.registration_status() {
                RegistrationStatus::Registered => {
                    println!("Netease anonymous device is stored and registered.")
                }
                RegistrationStatus::RetryAllowed => println!(
                    "Netease anonymous device is stored but not registered; registration may be attempted explicitly."
                ),
                RegistrationStatus::Cooldown { retry_after_ms } => {
                    let now_ms = local_now_ms();
                    println!(
                        "Netease anonymous device is stored but not registered; registration cooldown has {} seconds remaining.",
                        retry_after_ms.saturating_sub(now_ms).div_ceil(1_000)
                    );
                }
            }
        }
        "record-failure" => {
            client.record_registration_failure().unwrap_or_else(|error| {
                fail(&format!("cannot record Netease registration failure: {error}"))
            });
            println!("Recorded a registration failure locally; no network request was sent.");
        }
        "register" => {
            if client.is_registered() {
                println!("Netease anonymous device is already registered; no request was sent.");
                return;
            }
            let registration = client.register().unwrap_or_else(|error| {
                fail(&format!("Netease device registration failed: {error}"))
            });
            record_key_evidence(&registration.key_response, registration.key_error);
            if let Some(error) = registration.key_error {
                fail(&format!("Netease XEAPI key state was rejected: {error}"));
            }
            let response = registration
                .registration_response
                .as_ref()
                .expect("validated key state must attempt registration");
            let succeeded = response.body["code"].as_i64() == Some(200) && client.is_registered();
            record_evidence(response, succeeded);
            if succeeded {
                println!("Netease anonymous device registered and saved in the DPAPI vault.");
            } else {
                fail(&format!(
                    "Netease device registration returned body code {}",
                    response.body["code"].as_i64().unwrap_or_default()
                ));
            }
        }
        _ => fail("unknown action; use status, register, or record-failure"),
    }
}

fn local_now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn record_evidence(response: &ApiResponse, succeeded: bool) {
    let store = EvidenceStore::new(project_root().join(".agent/evidence/api"))
        .unwrap_or_else(|error| fail(&format!("cannot open evidence store: {error}")));
    let recorder = EvidenceRecorder::new(store);
    let code = response.body["code"].as_i64().unwrap_or_default();
    let mut raw = RawEvidence::new(
        "netease",
        "register-anonymous",
        "POST",
        "device-registration",
        REFERENCE_REVISION,
    )
    .request(
        "/xeapi/register/anonimous",
        serde_json::json!({}),
        serde_json::json!({
            "username": "redacted-before-capture",
            "e_r": true
        }),
        serde_json::json!({
            "User-Agent": "NeteaseMusic/9.5.61",
            "X-Client-Enc-State": "ENCRYPTED",
            "x-aeapi": true,
            "x-deviceid": "redacted-before-capture",
            "x-sdeviceid": "redacted-before-capture",
            "x-os": "android",
            "x-osver": "16",
            "x-appver": "9.1.65",
            "Cookie": "redacted-before-capture"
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
    raw.error_code = (!succeeded).then(|| format!("NETEASE_DEVICE_{code}"));
    raw.notes = "Anonymous Netease device registration using the pinned reference algorithm. The device ID, derived username, cookies, MUSIC_A, and tokens are redacted from evidence and stored only in the DPAPI vault.".to_string();
    if let Err(error) = recorder.record(raw) {
        fail(&format!("cannot record device evidence: {error}"));
    }
}

fn record_key_evidence(response: &ApiResponse, key_error: Option<&str>) {
    let store = EvidenceStore::new(project_root().join(".agent/evidence/api"))
        .unwrap_or_else(|error| fail(&format!("cannot open evidence store: {error}")));
    let recorder = EvidenceRecorder::new(store);
    let code = response.body["code"].as_i64().unwrap_or_default();
    let succeeded = code == 200 && key_error.is_none();
    let mut raw = RawEvidence::new(
        "netease",
        "xeapi-key-state",
        "POST",
        "device-registration",
        REFERENCE_REVISION,
    )
    .request(
        "/api/bsr/sk/get",
        serde_json::json!({}),
        serde_json::json!({
            "appVersion": "9.5.61",
            "currentKeyVersion": "",
            "deviceId": "redacted-before-capture",
            "nonce": "redacted-before-capture",
            "os": "android",
            "requestType": "active",
            "signature": "redacted-before-capture",
            "t1": "",
            "t2": "",
            "timestamp": "redacted-before-capture",
            "uid": ""
        }),
        serde_json::json!({
            "User-Agent": "NeteaseMusic/9.5.61",
            "Cookie": "redacted-before-capture"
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
    raw.error_code = (!succeeded).then(|| format!("NETEASE_XEAPI_KEY_{code}"));
    raw.notes = "XEAPI public-key state exchange. The response signature is verified before decryption. Device IDs, nonce, signatures, encrypted key state, public keys, and sk are not retained as evidence values.".to_string();
    if let Err(error) = recorder.record(raw) {
        fail(&format!("cannot record XEAPI key evidence: {error}"));
    }
}

fn project_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("src-tauri must have a project root")
        .to_path_buf()
}

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    process::exit(1)
}
