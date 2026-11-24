use std::{
    env,
    path::Path,
    process,
    time::{SystemTime, UNIX_EPOCH},
};

use app_template_lib::security::session::AccountSessionStore;

fn main() {
    let arguments = env::args().skip(1).collect::<Vec<_>>();
    let [operation, provider] = arguments.as_slice() else {
        eprintln!("usage: session_vault_probe <status|logout> <provider>");
        process::exit(2);
    };
    if provider.is_empty()
        || !provider
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        eprintln!("provider must be a safe slug");
        process::exit(2);
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("src-tauri must have a project root")
        .join(".agent/session-vault");
    let store = AccountSessionStore::new(root).unwrap_or_else(|error| {
        eprintln!("cannot open session vault: {error}");
        process::exit(1);
    });
    match operation.as_str() {
        "status" => {
            let now_ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            let status = store.status(provider, now_ms).unwrap_or_else(|error| {
                eprintln!("cannot read local session status: {error}");
                process::exit(1);
            });
            println!(
                "{}",
                serde_json::to_string_pretty(&status).expect("serialize public session status")
            );
            println!("Note: stored means locally present, not validated by the provider.");
        }
        "logout" => match store.logout(provider) {
            Ok(true) => println!("Local {provider} session removed."),
            Ok(false) => println!("No local {provider} session was stored."),
            Err(error) => {
                eprintln!("cannot remove local session: {error}");
                process::exit(1);
            }
        },
        _ => {
            eprintln!("operation must be status or logout");
            process::exit(2);
        }
    }
}
