use std::{
    fs,
    path::{Path, PathBuf},
    process,
};

use app_template_lib::{
    diagnostics::{
        logging::{JsonLogger, LogLevel, LogQuery, LogRecord, RuntimeLogger},
        redaction,
    },
    evidence::{recorder::RawEvidence, store::EvidenceStore},
    mcp::server::McpServer,
};
use serde_json::{json, Value};

fn test_root(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join(".agent")
        .join("tmp")
        .join("mcp-tests")
        .join(format!("{}-{}", name, process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create test root");
    root
}

fn write_capability_matrix(root: &Path) {
    let matrix = root.join("research");
    fs::create_dir_all(&matrix).expect("create research directory");
    fs::write(
        matrix.join("provider-capability-matrix.md"),
        "# Provider Capability Matrix\n\nM0 test matrix\n",
    )
    .expect("write capability matrix");
}

fn recorded_store(root: &Path) -> EvidenceStore {
    write_capability_matrix(root);
    let evidence_root = root.join("evidence").join("api");
    let store = EvidenceStore::new(&evidence_root).expect("create evidence store");
    let recorder = app_template_lib::evidence::recorder::EvidenceRecorder::new(store.clone());
    recorder
        .record(
            RawEvidence::new("netease", "search", "POST", "guest", "npm-4.34.1")
                .request(
                    "/weapi/cloudsearch/get/web",
                    json!({ "keywords": "test" }),
                    json!({
                        "s": "test",
                        "type": 1,
                        "limit": 30,
                        "offset": 0,
                        "cookie": "secret"
                    }),
                    json!({ "Cookie": "secret" }),
                )
                .response(
                    200,
                    json!({ "Set-Cookie": "secret" }),
                    json!({
                        "code": 0,
                        "result": {
                            "songs": [
                                {
                                    "id": 1,
                                    "name": "safe",
                                    "ar": [{ "id": 2, "name": "artist" }],
                                    "url": "https://example.com/a.mp3?sign=secret"
                                }
                            ],
                            "songCount": 1
                        }
                    }),
                )
                .outcome(120, "success"),
        )
        .expect("record evidence");
    store
}

fn call_tool(server: &McpServer, name: &str, arguments: Value) -> Value {
    let response = server
        .handle_message(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": name,
                "arguments": arguments
            }
        }))
        .expect("tool response");
    response["result"].clone()
}

#[test]
fn logger_writes_redacted_structured_jsonl() {
    let root = test_root("logger");
    let logger = JsonLogger::new(&root).expect("create logger");
    logger
        .log(
            &LogRecord::new(LogLevel::Info, "test", "request completed")
                .with_request("netease", "search"),
        )
        .expect("write log");

    let file = fs::read_dir(&root)
        .expect("read log directory")
        .filter_map(Result::ok)
        .find(|entry| entry.file_name().to_string_lossy().starts_with("oaic.log."))
        .expect("log file");
    let content = fs::read_to_string(file.path()).expect("read log");
    let record: Value = serde_json::from_str(content.trim()).expect("parse log");

    assert_eq!(record["level"], json!("info"));
    assert_eq!(record["provider"], json!("netease"));
    assert_eq!(record["endpoint"], json!("search"));
    assert_eq!(
        record["redaction_version"],
        json!(redaction::REDACTION_VERSION)
    );
    assert!(record["timestamp"].as_str().unwrap().ends_with('Z'));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn runtime_logger_filters_redacts_and_persists_settings() {
    let root = test_root("runtime-logger");
    let logger = RuntimeLogger::new(&root).expect("create runtime logger");
    logger
        .info("runtime.test", "https://example.com/audio?sign=secret")
        .expect("write runtime log");

    let page = logger
        .read(LogQuery {
            target: Some("runtime".to_string()),
            ..LogQuery::default()
        })
        .expect("read runtime logs");
    assert_eq!(page.entries.len(), 1);
    assert_eq!(
        page.entries[0].message,
        "https://example.com/audio?<redacted:query>"
    );

    let empty = logger
        .read(LogQuery {
            level: Some(LogLevel::Error),
            ..LogQuery::default()
        })
        .expect("filter runtime logs");
    assert!(empty.entries.is_empty());

    logger
        .set_level(LogLevel::Error)
        .expect("persist runtime log level");
    logger
        .info("runtime.test", "suppressed")
        .expect("skip info");
    let restored = RuntimeLogger::new(&root).expect("restore runtime logger");
    assert_eq!(restored.settings().level, LogLevel::Error);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn evidence_store_saves_sanitized_case_and_manifest() {
    let root = test_root("store");
    let store = recorded_store(&root);
    let cases = store.load_all().expect("load cases");

    assert_eq!(cases.len(), 1);
    assert!(cases[0].case_id.starts_with("netease-search-success-"));
    assert_eq!(
        cases[0].request.header_shape["Cookie"],
        json!("<redacted:cookie>")
    );
    assert_eq!(
        cases[0].response.header_shape["Set-Cookie"],
        json!("<redacted:cookie>")
    );
    assert_eq!(
        cases[0].response.body_shape["result"]["songs"][0]["url"],
        json!("string(length=37)")
    );

    let manifest = store.read_manifest().expect("read manifest");
    assert_eq!(manifest.case_count, 1);
    assert_eq!(manifest.cases[0].source, "netease");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn mcp_lists_searches_and_reads_sanitized_evidence() {
    let root = test_root("mcp");
    let store = recorded_store(&root);
    let server = McpServer::new(store, 1024 * 1024);

    let providers = call_tool(&server, "list_providers", json!({}));
    assert_eq!(providers["isError"], json!(false));

    let search = call_tool(
        &server,
        "search_evidence",
        json!({ "query": "netease", "provider": "netease" }),
    );
    assert_eq!(search["isError"], json!(false));

    let cases = server
        .handle_message(json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list"
        }))
        .expect("tools list");
    assert!(cases["result"].to_string().contains("search_evidence"));

    let response = server
        .handle_message(json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "initialize"
        }))
        .expect("initialize");
    assert_eq!(
        response["result"]["serverInfo"]["name"],
        json!("oaic-evidence-mcp")
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn mcp_rejects_unsafe_case_ids_and_large_output() {
    let root = test_root("safety");
    let store = recorded_store(&root);
    let server = McpServer::new(store, 64);

    let traversal = call_tool(
        &server,
        "get_evidence_case",
        json!({ "case_id": "../manifest" }),
    );
    assert_eq!(traversal["isError"], json!(true));

    let too_large = call_tool(&server, "list_providers", json!({}));
    assert_eq!(too_large["isError"], json!(true));

    let _ = fs::remove_dir_all(&root);
}
