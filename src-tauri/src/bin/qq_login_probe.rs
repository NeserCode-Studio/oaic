use std::{collections::BTreeSet, env, fs, io, path::Path, process, thread, time::Duration};

use app_template_lib::{
    evidence::{
        recorder::{EvidenceRecorder, RawEvidence},
        store::EvidenceStore,
    },
    providers::{
        qq::{decode_data_image, session_from_login_response, QqLoginClient, SignedApiResponse},
        ApiResponse,
    },
    security::session::AccountSessionStore,
};
use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};

const REFERENCE_REVISION: &str = "next-d05420b+qr-login-reference";

fn main() {
    let persist = env::args().any(|arg| arg == "--persist");
    let poll = env::args().any(|arg| arg == "--poll");
    if persist && !poll {
        eprintln!("--persist requires --poll");
        process::exit(2);
    }
    let client = QqLoginClient::new();
    let result = client.create_qr_code().unwrap_or_else(|error| {
        eprintln!("create QQ QR code failed: {error}");
        process::exit(1);
    });
    let response = &result.response;
    let outer_code = response.body["code"].as_i64().unwrap_or_default();
    let inner_code = response.body["req_0"]["code"].as_i64().unwrap_or_default();
    let data = &response.body["req_0"]["data"];
    let qr_id = data["qrcodeID"].as_str().unwrap_or_default();
    let qr_value = data["qrcode"].as_str().unwrap_or_default();
    let expires_in = data["expiresIn"].as_u64().unwrap_or_default();
    let succeeded = outer_code == 0 && inner_code == 0 && !qr_id.is_empty() && !qr_value.is_empty();

    record_create_evidence(&result, succeeded, outer_code, inner_code);
    if !succeeded {
        eprintln!("QQ CreateQRCode returned codes {outer_code}/{inner_code}");
        process::exit(2);
    }

    let image = match decode_data_image(qr_value) {
        Ok(Some(image)) => image,
        Ok(None) => client.fetch_qr_image(qr_value).unwrap_or_else(|error| {
            eprintln!("fetch QQ QR image failed: {error}");
            process::exit(1);
        }),
        Err(error) => {
            eprintln!("{error}");
            process::exit(1);
        }
    };
    let path = project_root().join(".agent/tmp/qq-create-qrcode.png");
    write_image(&path, &image).unwrap_or_else(|error| {
        eprintln!("cannot save QQ QR image: {error}");
        process::exit(1);
    });
    println!(
        "QQ QR code created at {}; expires in {} seconds.",
        path.display(),
        expires_in
    );
    if poll {
        open_qr_file(&path);
        poll_login(&client, qr_id, persist);
    } else {
        println!("Run with --poll to wait for scan confirmation.");
    }
}

fn poll_login(client: &QqLoginClient, qr_id: &str, persist: bool) {
    let mut recorded_events = BTreeSet::new();
    let mut last_msg_id = 0_u64;
    for _ in 0..15 {
        let response = client
            .poll_qr_login(qr_id, last_msg_id)
            .unwrap_or_else(|error| {
                eprintln!("QQ QR long poll failed: {error}");
                process::exit(1);
            });
        let packets = response.body["packets"].as_array();
        if packets.is_none_or(|packets| packets.is_empty()) {
            record_poll_once(&response, "empty", true, &mut recorded_events);
            println!("waiting for scan...");
            thread::sleep(Duration::from_millis(250));
            continue;
        }

        for packet in packets.into_iter().flatten() {
            let payload = packet["payload"].as_str().unwrap_or_default();
            let decoded = BASE64_STANDARD.decode(payload).unwrap_or_else(|error| {
                eprintln!("cannot decode QQ QR event: {error}");
                process::exit(1);
            });
            let payload: serde_json::Value =
                serde_json::from_slice(&decoded).unwrap_or_else(|error| {
                    eprintln!("cannot parse QQ QR event: {error}");
                    process::exit(1);
                });
            let event_type = packet["metadata"]["type"]
                .as_str()
                .or_else(|| payload["type"].as_str())
                .unwrap_or("unknown")
                .to_string();
            if let Some(msg_id) = packet["metadata"]["msgID"]
                .as_str()
                .and_then(|value| value.parse::<u64>().ok())
            {
                last_msg_id = last_msg_id.max(msg_id);
            }
            let succeeded = event_type != "canceled" && event_type != "loginFailed";
            record_poll_once(&response, &event_type, succeeded, &mut recorded_events);
            match event_type.as_str() {
                "scanned" => println!("scanned; waiting for confirmation..."),
                "cookies" => {
                    println!("login cookies received; exchanging for a music session...");
                    exchange_login(client, &payload, persist);
                    return;
                }
                "canceled" => {
                    eprintln!("QQ QR login was canceled");
                    process::exit(2);
                }
                "loginFailed" => {
                    eprintln!("QQ QR login failed");
                    process::exit(2);
                }
                other => println!("received QQ QR event type {other}"),
            }
        }
    }
    eprintln!("timed out waiting for QQ QR confirmation");
    process::exit(2);
}

fn exchange_login(client: &QqLoginClient, payload: &serde_json::Value, persist: bool) {
    let cookies = &payload["cookies"];
    let music_id = cookie_value(cookies, "qqmusic_uin");
    let qr_code_id = cookie_value(cookies, "qrcode_id");
    let token = cookie_value(cookies, "qqmusic_key");
    if music_id.is_empty() || qr_code_id.is_empty() || token.is_empty() {
        eprintln!("QQ cookie event is missing required login fields");
        process::exit(2);
    }

    let result = client
        .login_with_qr(&music_id, &qr_code_id, &token)
        .unwrap_or_else(|error| {
            eprintln!("QQ Login exchange failed: {error}");
            process::exit(1);
        });
    let response = &result.response;
    let outer_code = response.body["code"].as_i64().unwrap_or_default();
    let inner_code = response.body["req_0"]["code"].as_i64().unwrap_or_default();
    let music_key = response.body["req_0"]["data"]["musickey"]
        .as_str()
        .unwrap_or_default();
    let succeeded = outer_code == 0 && inner_code == 0 && !music_key.is_empty();
    record_exchange_evidence(&result, succeeded, outer_code, inner_code);
    if succeeded {
        if persist {
            let saved_at_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            let session =
                session_from_login_response(response, saved_at_ms).unwrap_or_else(|error| {
                    eprintln!("cannot map QQ account session: {error}");
                    process::exit(2);
                });
            let store = AccountSessionStore::new(project_root().join(".agent/session-vault"))
                .unwrap_or_else(|error| {
                    eprintln!("cannot open QQ session vault: {error}");
                    process::exit(1);
                });
            store.save(&session).unwrap_or_else(|error| {
                eprintln!("cannot save QQ account session: {error}");
                process::exit(1);
            });
            println!("QQ QR login succeeded; the session was saved in the DPAPI vault.");
        } else {
            println!("QQ QR login succeeded; session credentials were not printed or persisted.");
        }
    } else {
        eprintln!("QQ Login exchange returned codes {outer_code}/{inner_code}");
        process::exit(2);
    }
}

fn cookie_value(cookies: &serde_json::Value, key: &str) -> String {
    let value = &cookies[key];
    value
        .as_str()
        .or_else(|| value["value"].as_str())
        .unwrap_or_default()
        .to_string()
}

fn record_exchange_evidence(
    result: &SignedApiResponse,
    succeeded: bool,
    outer_code: i64,
    inner_code: i64,
) {
    let root = project_root().join(".agent/evidence/api");
    let store = EvidenceStore::new(root).unwrap_or_else(|error| {
        eprintln!("cannot open evidence store: {error}");
        process::exit(1);
    });
    let recorder = EvidenceRecorder::new(store);
    let response = &result.response;
    let mut raw = RawEvidence::new(
        "qq",
        "login-qrcode-exchange",
        "POST",
        "qr-cookie-exchange",
        REFERENCE_REVISION,
    )
    .request(
        "/cgi-bin/musics.fcg",
        serde_json::json!({
            "_webcgikey": "Login",
            "sign": "redacted-before-capture",
            "_": result.requested_at_ms
        }),
        result.request_body.clone(),
        serde_json::json!({
            "User-Agent": "QQMusic Android WebView",
            "Origin": "https://y.qq.com",
            "Referer": "https://y.qq.com/m/client/qr_code_login/index.html",
            "Content-Type": "application/x-www-form-urlencoded"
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
    raw.signing_inputs = vec!["compact-request-json".to_string(), "zzc-sha1".to_string()];
    raw.error_code = (!succeeded).then(|| format!("QQ_QR_LOGIN_{outer_code}_{inner_code}"));
    raw.notes = "LoginServer.Login exchange after a real QR cookie event. Temporary QR tokens, musickey, refresh keys, cookies, and account credentials are redacted from evidence. Optional real-session persistence uses the separate DPAPI vault.".to_string();
    if let Err(error) = recorder.record(raw) {
        eprintln!("cannot record evidence: {error}");
    }
}

fn record_poll_once(
    response: &ApiResponse,
    event_type: &str,
    succeeded: bool,
    recorded_events: &mut BTreeSet<String>,
) {
    if !recorded_events.insert(event_type.to_string()) {
        return;
    }
    let root = project_root().join(".agent/evidence/api");
    let store = EvidenceStore::new(root).unwrap_or_else(|error| {
        eprintln!("cannot open evidence store: {error}");
        process::exit(1);
    });
    let recorder = EvidenceRecorder::new(store);
    let mut raw = RawEvidence::new(
        "qq",
        "login-qrcode-poll",
        "POST",
        "anonymous",
        REFERENCE_REVISION,
    )
    .request(
        "/longpolling/api/v1/subscribe",
        serde_json::json!({}),
        serde_json::json!({
            "topicFilter": "management.qrcode_login/<redacted>",
            "userID": "redacted-before-capture",
            "lastMsgID": "number-as-string",
            "clientTag": "management.user",
            "hashTag": "redacted-before-capture"
        }),
        serde_json::json!({
            "User-Agent": "QQMusic Android WebView",
            "Origin": "https://y.qq.com",
            "Referer": "https://y.qq.com/m/client/qr_code_login/index.html",
            "Content-Type": "text/plain;charset=UTF-8",
            "x-goms-serial": "json"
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
    raw.notes = format!(
        "HTTP long-poll event {event_type}. Base64 payloads and metadata remain shape-only; decoded cookies and QR identifiers are not persisted."
    );
    if let Err(error) = recorder.record(raw) {
        eprintln!("cannot record evidence: {error}");
    }
}

fn record_create_evidence(
    result: &SignedApiResponse,
    succeeded: bool,
    outer_code: i64,
    inner_code: i64,
) {
    let root = project_root().join(".agent/evidence/api");
    let store = EvidenceStore::new(root).unwrap_or_else(|error| {
        eprintln!("cannot open evidence store: {error}");
        process::exit(1);
    });
    let recorder = EvidenceRecorder::new(store);
    let response = &result.response;
    let mut raw = RawEvidence::new(
        "qq",
        "login-qrcode-create",
        "POST",
        "anonymous",
        REFERENCE_REVISION,
    )
    .request(
        "/cgi-bin/musics.fcg",
        serde_json::json!({
            "_webcgikey": "CreateQRCode",
            "sign": "redacted-before-capture",
            "_": result.requested_at_ms
        }),
        result.request_body.clone(),
        serde_json::json!({
            "User-Agent": "QQMusic Android WebView",
            "Origin": "https://y.qq.com",
            "Referer": "https://y.qq.com/m/client/qr_code_login/index.html",
            "Content-Type": "application/x-www-form-urlencoded"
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
    raw.signing_inputs = vec!["compact-request-json".to_string(), "zzc-sha1".to_string()];
    raw.error_code = (!succeeded).then(|| format!("QQ_CREATE_QR_{outer_code}_{inner_code}"));
    raw.notes = "Direct CreateQRCode probe using the pinned zzc reference algorithm. QR ID, QR payload, signature, cookies, and account material are redacted. Scan confirmation uses the verified HTTP long-poll flow.".to_string();
    if let Err(error) = recorder.record(raw) {
        eprintln!("cannot record evidence: {error}");
    }
}

fn write_image(path: &Path, image: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, image)
}

fn project_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("src-tauri must have a project root")
        .to_path_buf()
}

fn open_qr_file(path: &Path) {
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let path_arg = canonical.to_string_lossy().to_string();
    let _ = process::Command::new("cmd")
        .args(["/C", "start", "", path_arg.as_str()])
        .spawn();
}
