use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    process, thread,
    time::{Duration, Instant},
};

use app_template_lib::{
    evidence::{
        recorder::{EvidenceRecorder, RawEvidence},
        store::EvidenceStore,
    },
    providers::{netease::QrLoginClient, ApiResponse},
};

const REFERENCE_REVISION: &str = "npm-4.34.1";

fn main() {
    let project_root = project_root();
    let store =
        EvidenceStore::new(project_root.join(".agent/evidence/api")).unwrap_or_else(|error| {
            eprintln!("cannot open evidence store: {error}");
            process::exit(1);
        });
    let recorder = EvidenceRecorder::new(store);
    let client = QrLoginClient::new();
    let started = Instant::now();
    let key_response = client.create_qr_key().unwrap_or_else(|error| {
        eprintln!("create QR key failed: {error}");
        process::exit(1);
    });

    let key = key_response.body["unikey"].as_str().unwrap_or_default();
    if key.is_empty() {
        eprintln!("create QR key returned an empty token");
        process::exit(1);
    }

    record_key_evidence(&recorder, &key_response);

    let login_url = client.login_qr_url(key);
    let svg = QrLoginClient::qr_svg(&login_url).unwrap_or_else(|error| {
        eprintln!("cannot render QR code: {error}");
        process::exit(1);
    });
    let qr_path = project_root.join(".agent/tmp/netease-login-qr.svg");
    write_qr_file(&qr_path, &svg).unwrap_or_else(|error| {
        eprintln!("cannot write QR code: {error}");
        process::exit(1);
    });
    open_qr_file(&qr_path);

    println!("QR code generated at {}", qr_path.display());
    println!("Waiting for scan...");

    let mut recorded_codes = BTreeSet::new();
    for attempt in 1..=180 {
        let check = client.check_qr_login(key).unwrap_or_else(|error| {
            eprintln!("check QR login failed: {error}");
            process::exit(1);
        });
        let code = check.body["code"].as_i64().unwrap_or_default();
        println!("attempt {attempt}: status code {code}");
        let should_record = recorded_codes.insert(code);
        match code {
            800 => {
                println!("QR expired");
                if should_record {
                    record_check_evidence(&recorder, &check);
                }
                return;
            }
            801 => {
                if should_record {
                    record_check_evidence(&recorder, &check);
                }
            }
            802 => {
                println!("scanned, waiting for confirmation");
                if should_record {
                    record_check_evidence(&recorder, &check);
                }
            }
            803 => {
                if should_record {
                    record_check_evidence(&recorder, &check);
                }
                println!(
                    "login confirmed after {} seconds",
                    started.elapsed().as_secs()
                );
                return;
            }
            8821 => {
                if should_record {
                    record_check_evidence(&recorder, &check);
                }
                println!("behavior verification required; polling stopped without opening the invalid redirect");
                return;
            }
            other => {
                let message = check.body["message"].as_str().unwrap_or("no message");
                println!("unexpected code {other}: {message}");
                if should_record {
                    record_check_evidence(&recorder, &check);
                }
            }
        }
        thread::sleep(Duration::from_secs(1));
    }

    println!("timed out waiting for scan");
}

fn record_key_evidence(recorder: &EvidenceRecorder, response: &ApiResponse) {
    let raw = RawEvidence::new(
        "netease",
        "login-qrcode-key",
        "POST",
        "anonymous",
        REFERENCE_REVISION,
    )
    .request(
        "/eapi/login/qrcode/unikey",
        serde_json::json!({}),
        serde_json::json!({ "params": "redacted-before-capture" }),
        request_headers(),
    )
    .response(
        response.status,
        response.headers.clone(),
        response.body.clone(),
    )
    .outcome(response.latency_ms, "success");

    record_evidence(
        recorder,
        raw,
        "QR key creation passed; token and cookies are redacted.",
    );
}

fn record_check_evidence(recorder: &EvidenceRecorder, response: &ApiResponse) {
    let code = response.body["code"].as_i64().unwrap_or_default();
    let outcome = if code == 803 { "success" } else { "failure" };
    let mut raw = RawEvidence::new(
        "netease",
        "login-qrcode-check",
        "POST",
        "anonymous",
        REFERENCE_REVISION,
    )
    .request(
        "/eapi/login/qrcode/client/login",
        serde_json::json!({}),
        serde_json::json!({ "params": "redacted-before-capture" }),
        request_headers(),
    )
    .response(
        response.status,
        response.headers.clone(),
        response.body.clone(),
    )
    .outcome(response.latency_ms, outcome);

    if !matches!(code, 800..=803) {
        raw.error_code = Some(format!("QR_{code}"));
    }

    let note = if code == 8821 {
        "EAPI QR login returned behavior-verification code 8821 and polling stopped without opening the known-invalid redirect or automatically retrying. Cookies, tokens, signatures, captcha identifiers, and QR material are redacted."
        .to_string()
    } else {
        format!("QR login polling returned status {code}; cookie material is redacted.")
    };
    record_evidence(recorder, raw, &note);
}

fn request_headers() -> serde_json::Value {
    serde_json::json!({
        "User-Agent": "NeteaseMusic 9.0.90/5038 (iPhone; iOS 16.2; zh_CN)",
        "Cookie": "redacted-before-capture"
    })
}

fn record_evidence(recorder: &EvidenceRecorder, raw: RawEvidence, note: &str) {
    let mut raw = raw;
    raw.notes = note.to_string();
    if let Err(error) = recorder.record(raw) {
        eprintln!("cannot record evidence: {error}");
    }
}

fn write_qr_file(path: &Path, svg: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, svg)
}

fn open_qr_file(path: &Path) {
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let path_arg = canonical.to_string_lossy().to_string();
    let _ = process::Command::new("cmd")
        .args(["/C", "start", "", path_arg.as_str()])
        .spawn();
}

fn project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("src-tauri must have a project root")
        .to_path_buf()
}
