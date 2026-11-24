use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, SystemTime};

use serde::Serialize;

use crate::evidence::{
    recorder::{EvidenceRecorder, RawEvidence},
    store::EvidenceStore,
};
use crate::security::session::{AccountSession, AccountSessionStore, LocalSessionStatus};

use super::{account, ApiResponse, QrLoginClient, SmsLoginClient};

const REFERENCE_REVISION: &str = "npm-4.34.1";
const QR_POLL_INTERVAL: Duration = Duration::from_secs(1);
const QR_POLL_ATTEMPTS: usize = 180;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NeteaseQrPhase {
    Idle,
    Creating,
    Waiting,
    Scanned,
    Verifying,
    Succeeded,
    Expired,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NeteaseQrStatus {
    pub phase: NeteaseQrPhase,
    pub code: Option<i64>,
    pub detail: Option<&'static str>,
}

impl NeteaseQrStatus {
    fn new(phase: NeteaseQrPhase, code: Option<i64>, detail: Option<&'static str>) -> Self {
        Self {
            phase,
            code,
            detail,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct NeteaseQrChallenge {
    pub svg: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct NeteaseSmsActionResult {
    pub code: i64,
    pub persisted: bool,
    pub detail: Option<&'static str>,
}

#[derive(Debug)]
struct ActiveQrLogin {
    id: u64,
    cancel: Arc<AtomicBool>,
}

#[derive(Debug)]
struct QrControllerState {
    status: NeteaseQrStatus,
    active: Option<ActiveQrLogin>,
}

#[derive(Debug)]
pub struct NeteaseQrController {
    next_id: AtomicU64,
    session_revision: AtomicU64,
    session_commit: Mutex<()>,
    state: Mutex<QrControllerState>,
}

impl Default for NeteaseQrController {
    fn default() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            session_revision: AtomicU64::new(1),
            session_commit: Mutex::new(()),
            state: Mutex::new(QrControllerState {
                status: NeteaseQrStatus::new(NeteaseQrPhase::Idle, None, None),
                active: None,
            }),
        }
    }
}

impl NeteaseQrController {
    fn begin(&self) -> (u64, Arc<AtomicBool>) {
        let _commit = self
            .session_commit
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(active) = state.active.take() {
            active.cancel.store(true, Ordering::Release);
        }
        self.session_revision.fetch_add(1, Ordering::AcqRel);
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        state.status = NeteaseQrStatus::new(NeteaseQrPhase::Creating, None, None);
        state.active = Some(ActiveQrLogin {
            id,
            cancel: cancel.clone(),
        });
        (id, cancel)
    }

    fn begin_session_attempt(&self) -> u64 {
        let _commit = self
            .session_commit
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(active) = state.active.take() {
            active.cancel.store(true, Ordering::Release);
            state.status = NeteaseQrStatus::new(NeteaseQrPhase::Cancelled, None, None);
        }
        self.session_revision.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn commit_session(
        &self,
        revision: u64,
        store: &AccountSessionStore,
        session: &AccountSession,
    ) -> Result<bool, String> {
        let _commit = self
            .session_commit
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if self.session_revision.load(Ordering::Acquire) != revision {
            return Ok(false);
        }
        store.save(session).map_err(|error| error.to_string())?;
        Ok(true)
    }

    fn commit_qr_session(
        &self,
        id: u64,
        store: &AccountSessionStore,
        session: &AccountSession,
    ) -> Result<bool, String> {
        let _commit = self
            .session_commit
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if state.active.as_ref().is_none_or(|active| active.id != id) {
            return Ok(false);
        }
        if let Err(error) = store.save(session) {
            state.active = None;
            state.status = NeteaseQrStatus::new(
                NeteaseQrPhase::Failed,
                Some(803),
                Some("session_persistence"),
            );
            return Err(error.to_string());
        }
        state.active = None;
        state.status = NeteaseQrStatus::new(NeteaseQrPhase::Succeeded, Some(803), None);
        Ok(true)
    }

    fn is_active(&self, id: u64) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .active
            .as_ref()
            .is_some_and(|active| active.id == id)
    }

    fn transition(
        &self,
        id: u64,
        phase: NeteaseQrPhase,
        code: Option<i64>,
        detail: Option<&'static str>,
    ) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if state.active.as_ref().is_some_and(|active| active.id == id) {
            state.status = NeteaseQrStatus::new(phase, code, detail);
        }
    }

    fn finish(
        &self,
        id: u64,
        phase: NeteaseQrPhase,
        code: Option<i64>,
        detail: Option<&'static str>,
    ) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if state.active.as_ref().is_some_and(|active| active.id == id) {
            state.active = None;
            state.status = NeteaseQrStatus::new(phase, code, detail);
        }
    }
}

pub fn start_qr_login(
    controller: &Arc<NeteaseQrController>,
    store: AccountSessionStore,
    evidence_root: std::path::PathBuf,
) -> Result<NeteaseQrChallenge, String> {
    let (id, cancel) = controller.begin();
    let client = match QrLoginClient::with_session_store(&store) {
        Ok(client) => client,
        Err(error) => {
            controller.finish(id, NeteaseQrPhase::Failed, None, Some("device_session"));
            return Err(format!("cannot restore Netease device identity: {error}"));
        }
    };
    let key_response = match client.create_qr_key() {
        Ok(response) => response,
        Err(error) => {
            controller.finish(id, NeteaseQrPhase::Failed, None, Some("key_transport"));
            return Err(format!("cannot create Netease QR key: {error}"));
        }
    };
    record_qr_key_evidence(&evidence_root, &key_response);
    let Some(key) = valid_qr_key(&key_response) else {
        controller.finish(id, NeteaseQrPhase::Failed, None, Some("key_response"));
        return Err("Netease QR key response is invalid".to_string());
    };
    let svg = QrLoginClient::qr_svg(&client.login_qr_url(key)).map_err(|error| {
        controller.finish(id, NeteaseQrPhase::Failed, None, Some("qr_render"));
        format!("cannot render Netease QR code: {error}")
    })?;
    if !controller.is_active(id) {
        return Err("Netease QR login was cancelled".to_string());
    }
    controller.transition(id, NeteaseQrPhase::Waiting, Some(801), None);
    let worker_controller = controller.clone();
    let key = key.to_string();
    let spawn = std::thread::Builder::new()
        .name("netease-qr-login".to_string())
        .spawn(move || {
            run_qr_login(
                worker_controller,
                client,
                key,
                store,
                evidence_root,
                id,
                cancel,
            );
        });
    if let Err(error) = spawn {
        controller.finish(id, NeteaseQrPhase::Failed, None, Some("worker_spawn"));
        return Err(format!("cannot start Netease QR polling: {error}"));
    }
    Ok(NeteaseQrChallenge { svg })
}

pub fn cancel_qr_login(controller: &NeteaseQrController) -> NeteaseQrStatus {
    let active = {
        let state = controller
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state
            .active
            .as_ref()
            .map(|active| (active.id, active.cancel.clone()))
    };
    if let Some((id, cancel)) = active {
        cancel.store(true, Ordering::Release);
        controller.finish(id, NeteaseQrPhase::Cancelled, None, None);
    }
    qr_login_status(controller)
}

pub fn qr_login_status(controller: &NeteaseQrController) -> NeteaseQrStatus {
    controller
        .state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .status
        .clone()
}

fn run_qr_login(
    controller: Arc<NeteaseQrController>,
    client: QrLoginClient,
    key: String,
    store: AccountSessionStore,
    evidence_root: std::path::PathBuf,
    id: u64,
    cancel: Arc<AtomicBool>,
) {
    let mut previous_code = None;
    for _ in 0..QR_POLL_ATTEMPTS {
        if cancel.load(Ordering::Acquire) {
            controller.finish(id, NeteaseQrPhase::Cancelled, None, None);
            return;
        }
        let response = match client.check_qr_login(&key) {
            Ok(response) => response,
            Err(_) => {
                controller.finish(id, NeteaseQrPhase::Failed, None, Some("poll_transport"));
                return;
            }
        };
        let code = response.body["code"].as_i64().unwrap_or_default();
        if previous_code != Some(code) {
            record_qr_check_evidence(&evidence_root, &response);
            previous_code = Some(code);
        }
        match code {
            800 => {
                controller.finish(id, NeteaseQrPhase::Expired, Some(code), None);
                return;
            }
            801 => controller.transition(id, NeteaseQrPhase::Waiting, Some(code), None),
            802 => controller.transition(id, NeteaseQrPhase::Scanned, Some(code), None),
            803 => {
                controller.transition(id, NeteaseQrPhase::Verifying, Some(code), None);
                match validate_account(&store, &response, account::LoginOrigin::Qr) {
                    Ok(validation) => {
                        let persisted = match validation.session {
                            Some(session) => controller
                                .commit_qr_session(id, &store, &session)
                                .unwrap_or(false),
                            None => false,
                        };
                        record_account_evidence(
                            &evidence_root,
                            &validation.response,
                            persisted,
                            account::LoginOrigin::Qr,
                        );
                        if !persisted && controller.is_active(id) {
                            controller.finish(
                                id,
                                NeteaseQrPhase::Failed,
                                Some(code),
                                Some("account_verification_rejected"),
                            );
                        }
                    }
                    Err(detail) => {
                        controller.finish(id, NeteaseQrPhase::Failed, Some(code), Some(detail))
                    }
                }
                return;
            }
            8821 => {
                controller.finish(
                    id,
                    NeteaseQrPhase::Failed,
                    Some(code),
                    Some("behavior_verification_required"),
                );
                return;
            }
            _ => {
                controller.finish(
                    id,
                    NeteaseQrPhase::Failed,
                    Some(code),
                    Some("unexpected_code"),
                );
                return;
            }
        }
        std::thread::sleep(QR_POLL_INTERVAL);
    }
    controller.finish(id, NeteaseQrPhase::Expired, None, Some("poll_timeout"));
}

pub fn send_sms_code(
    store: AccountSessionStore,
    evidence_root: std::path::PathBuf,
    phone: &str,
    country_code: &str,
) -> Result<NeteaseSmsActionResult, String> {
    validate_phone(phone, country_code)?;
    let mut client =
        SmsLoginClient::with_session_store(store).map_err(|error| error.to_string())?;
    let response = client
        .send_sms_code(phone, country_code)
        .map_err(|error| error.to_string())?;
    let code = response.body["code"].as_i64().unwrap_or_default();
    record_sms_evidence(&evidence_root, "send", &response, country_code, false);
    Ok(NeteaseSmsActionResult {
        code,
        persisted: false,
        detail: None,
    })
}

pub fn login_with_sms(
    controller: &Arc<NeteaseQrController>,
    store: AccountSessionStore,
    evidence_root: std::path::PathBuf,
    phone: &str,
    country_code: &str,
    captcha: &str,
) -> Result<NeteaseSmsActionResult, String> {
    validate_phone(phone, country_code)?;
    validate_captcha(captcha)?;
    let revision = controller.begin_session_attempt();
    let mut client =
        SmsLoginClient::with_session_store(store.clone()).map_err(|error| error.to_string())?;
    let response = client
        .login_with_sms(phone, country_code, captcha)
        .map_err(|error| error.to_string())?;
    let code = response.body["code"].as_i64().unwrap_or_default();
    let mut persisted = false;
    let mut detail = None;
    if code == 200 {
        match validate_account(&store, &response, account::LoginOrigin::Sms) {
            Ok(validation) => {
                match validation.session {
                    Some(session) => match controller.commit_session(revision, &store, &session) {
                        Ok(true) => persisted = true,
                        Ok(false) => detail = Some("session_superseded"),
                        Err(_) => detail = Some("session_persistence"),
                    },
                    None => detail = Some("account_verification_rejected"),
                }
                record_account_evidence(
                    &evidence_root,
                    &validation.response,
                    persisted,
                    account::LoginOrigin::Sms,
                );
            }
            Err(error) => detail = Some(error),
        }
    }
    record_sms_evidence(&evidence_root, "login", &response, country_code, persisted);
    Ok(NeteaseSmsActionResult {
        code,
        persisted,
        detail,
    })
}

pub fn account_status(store: &AccountSessionStore) -> Result<LocalSessionStatus, String> {
    store
        .status("netease", now_ms())
        .map_err(|error| error.to_string())
}

pub fn logout(
    controller: &Arc<NeteaseQrController>,
    store: &AccountSessionStore,
) -> Result<LocalSessionStatus, String> {
    let _commit = controller
        .session_commit
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut state = controller
        .state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(active) = state.active.take() {
        active.cancel.store(true, Ordering::Release);
        state.status = NeteaseQrStatus::new(NeteaseQrPhase::Cancelled, None, None);
    }
    controller.session_revision.fetch_add(1, Ordering::AcqRel);
    store.logout("netease").map_err(|error| error.to_string())?;
    drop(state);
    account_status(store)
}

fn validate_account(
    store: &AccountSessionStore,
    response: &ApiResponse,
    origin: account::LoginOrigin,
) -> Result<account::AccountValidation, &'static str> {
    let candidate = account::AccountCandidate::from_login_response(response)
        .map_err(|_| "account_cookie_missing")?;
    account::validate_login(store, candidate, origin).map_err(|_| "account_verification_failed")
}

fn valid_qr_key(response: &ApiResponse) -> Option<&str> {
    response.body["unikey"].as_str().filter(|key| {
        (8..=128).contains(&key.len())
            && key
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

fn validate_phone(phone: &str, country_code: &str) -> Result<(), String> {
    let valid_phone =
        (4..=15).contains(&phone.len()) && phone.bytes().all(|byte| byte.is_ascii_digit());
    let valid_country = (1..=4).contains(&country_code.len())
        && country_code.bytes().all(|byte| byte.is_ascii_digit());
    if valid_phone && valid_country {
        Ok(())
    } else {
        Err("Netease phone number or country code is invalid".to_string())
    }
}

fn validate_captcha(captcha: &str) -> Result<(), String> {
    if (4..=8).contains(&captcha.len()) && captcha.bytes().all(|byte| byte.is_ascii_digit()) {
        Ok(())
    } else {
        Err("Netease SMS captcha is invalid".to_string())
    }
}

fn evidence_recorder(root: &std::path::Path) -> Result<EvidenceRecorder, String> {
    EvidenceStore::new(root)
        .map(EvidenceRecorder::new)
        .map_err(|error| error.to_string())
}

fn record_qr_key_evidence(root: &std::path::Path, response: &ApiResponse) {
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
        serde_json::json!({"params": "redacted-before-capture"}),
        request_headers(),
    )
    .response(
        response.status,
        response.headers.clone(),
        response.body.clone(),
    )
    .outcome(response.latency_ms, "success");
    record_evidence(
        root,
        raw,
        "Application EAPI QR key creation with a stable device header; tokens, encrypted params and cookies are redacted.",
    );
}

fn record_qr_check_evidence(root: &std::path::Path, response: &ApiResponse) {
    let code = response.body["code"].as_i64().unwrap_or_default();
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
        serde_json::json!({"params": "redacted-before-capture"}),
        request_headers(),
    )
    .response(
        response.status,
        response.headers.clone(),
        response.body.clone(),
    )
    .outcome(
        response.latency_ms,
        if code == 803 { "success" } else { "failure" },
    );
    raw.error_code = (!matches!(code, 800..=803)).then(|| format!("QR_{code}"));
    record_evidence(
        root,
        raw,
        "Application EAPI QR polling using a Web chainId; credentials, encrypted params and QR material are redacted.",
    );
}

fn record_sms_evidence(
    root: &std::path::Path,
    action: &str,
    response: &ApiResponse,
    country_code: &str,
    persisted: bool,
) {
    let is_login = action == "login";
    let code = response.body["code"].as_i64().unwrap_or_default();
    let success = code == 200 && (!is_login || persisted);
    let (endpoint, path, body) = if is_login {
        (
            "login-sms",
            "/weapi/w/login/cellphone",
            serde_json::json!({
                "type": "1", "https": "true", "phone": "redacted-before-capture",
                "countrycode": country_code, "captcha": "redacted-before-capture",
                "remember": "true", "secureCaptcha": "", "csrf_token": "", "e_r": false
            }),
        )
    } else {
        (
            "login-sms-send",
            "/weapi/sms/captcha/sent",
            serde_json::json!({
                "ctcode": country_code, "secrete": "music_middleuser_pclogin",
                "cellphone": "redacted-before-capture", "csrf_token": "", "e_r": false
            }),
        )
    };
    let mut raw = RawEvidence::new("netease", endpoint, "POST", "sms-login", REFERENCE_REVISION)
        .request(
            path,
            serde_json::json!({}),
            body,
            serde_json::json!({
                "Referer": "https://music.163.com", "User-Agent": "Mozilla/5.0",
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
            if success { "success" } else { "failure" },
        );
    raw.error_code = (!success).then(|| format!("SMS_{code}"));
    record_evidence(
        root,
        raw,
        "Application SMS command; phone, captcha, cookies and account credentials are redacted.",
    );
}

fn record_account_evidence(
    root: &std::path::Path,
    response: &ApiResponse,
    persisted: bool,
    origin: account::LoginOrigin,
) {
    let code = response.body["code"].as_i64().unwrap_or_default();
    let mut raw = RawEvidence::new(
        "netease",
        "account-status",
        "POST",
        origin.as_str(),
        REFERENCE_REVISION,
    )
    .request(
        "/weapi/w/nuser/account/get",
        serde_json::json!({}),
        serde_json::json!({"csrf_token": "redacted-before-capture", "e_r": false}),
        serde_json::json!({
            "Cookie": "redacted-before-capture", "Referer": "https://music.163.com",
            "User-Agent": "Mozilla/5.0"
        }),
    )
    .response(
        response.status,
        response.headers.clone(),
        response.body.clone(),
    )
    .outcome(
        response.latency_ms,
        if persisted { "success" } else { "failure" },
    );
    raw.error_code = (!persisted).then(|| format!("NETEASE_ACCOUNT_{code}"));
    record_evidence(
        root,
        raw,
        "Rust account validation after command login; cookies, tokens and profile credentials are redacted.",
    );
}

fn request_headers() -> serde_json::Value {
    serde_json::json!({
        "User-Agent": "NeteaseMusic 9.0.90/5038 (iPhone; iOS 16.2; zh_CN)",
        "Cookie": "redacted-before-capture"
    })
}

fn record_evidence(root: &std::path::Path, mut raw: RawEvidence, note: &str) {
    raw.notes = note.to_string();
    let result = evidence_recorder(root).and_then(|recorder| {
        recorder
            .record(raw)
            .map(|_| ())
            .map_err(|error| error.to_string())
    });
    if let Err(error) = result {
        tracing::warn!(%error, "cannot record Netease command login evidence");
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_sms_inputs_without_logging_credentials() {
        assert!(validate_phone("13100000000", "86").is_ok());
        assert!(validate_phone("+13100000000", "86").is_err());
        assert!(validate_phone("13100000000", "+86").is_err());
        assert!(validate_captcha("1234").is_ok());
        assert!(validate_captcha("12ab").is_err());
        assert!(validate_captcha("123").is_err());
    }

    #[test]
    fn qr_cancellation_invalidates_the_active_attempt() {
        let controller = Arc::new(NeteaseQrController::default());
        let (id, cancel) = controller.begin();
        assert!(controller.is_active(id));
        let status = cancel_qr_login(&controller);
        assert_eq!(status.phase, NeteaseQrPhase::Cancelled);
        assert!(cancel.load(Ordering::Acquire));
        assert!(!controller.is_active(id));
        controller.finish(id, NeteaseQrPhase::Succeeded, Some(803), None);
        assert_eq!(
            qr_login_status(&controller).phase,
            NeteaseQrPhase::Cancelled
        );
    }

    #[test]
    fn new_qr_attempt_replaces_and_invalidates_the_previous_one() {
        let controller = NeteaseQrController::default();
        let (first_id, first_cancel) = controller.begin();
        let (second_id, _) = controller.begin();
        assert!(first_cancel.load(Ordering::Acquire));
        assert!(!controller.is_active(first_id));
        assert!(controller.is_active(second_id));
        controller.finish(first_id, NeteaseQrPhase::Failed, None, Some("stale"));
        assert_eq!(qr_login_status(&controller).phase, NeteaseQrPhase::Creating);
        controller.transition(second_id, NeteaseQrPhase::Scanned, Some(802), None);
        assert_eq!(qr_login_status(&controller).phase, NeteaseQrPhase::Scanned);
    }

    #[cfg(windows)]
    #[test]
    fn local_logout_preserves_the_device_identity() {
        use crate::providers::netease::device;
        use crate::security::session::{AccountSession, LocalSessionState};

        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join(".agent/tmp/netease-logout-tests")
            .join(std::process::id().to_string());
        let _ = std::fs::remove_dir_all(&root);
        let store = AccountSessionStore::new(&root).expect("create session store");
        let controller = Arc::new(NeteaseQrController::default());
        device::load_or_create_identity(&store).expect("create device identity");
        let mut session = AccountSession::new("netease", 1, None).expect("create session");
        session
            .insert("music_u", "synthetic-session")
            .expect("insert synthetic credential");
        store.save(&session).expect("save account session");

        let (qr_id, _) = controller.begin();
        let revision = controller.begin_session_attempt();
        let status = logout(&controller, &store).expect("remove account session");
        assert_eq!(status.state, LocalSessionState::NotStored);
        assert!(!controller
            .commit_session(revision, &store, &session)
            .expect("check superseded commit"));
        assert!(!controller
            .commit_qr_session(qr_id, &store, &session)
            .expect("check stale QR commit"));
        assert_eq!(
            store
                .status(device::DEVICE_PROVIDER, 2)
                .expect("read device status")
                .state,
            LocalSessionState::Stored
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
