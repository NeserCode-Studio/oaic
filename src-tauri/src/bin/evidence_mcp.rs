use std::{
    env,
    io::{self, BufRead, Write},
    path::PathBuf,
    process,
};

use app_template_lib::{
    evidence::store::EvidenceStore,
    mcp::{server::McpServer, tools::DEFAULT_MAX_OUTPUT_BYTES},
};

fn main() {
    let mut args = env::args().skip(1);
    let mut root = PathBuf::from(".agent/evidence/api");
    let mut max_output_bytes = DEFAULT_MAX_OUTPUT_BYTES;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--root" => {
                let Some(value) = args.next() else {
                    fail("--root requires a directory");
                };
                root = PathBuf::from(value);
            }
            "--max-output-bytes" => {
                let Some(value) = args.next() else {
                    fail("--max-output-bytes requires a number");
                };
                max_output_bytes = value.parse().unwrap_or_else(|_| {
                    fail("--max-output-bytes requires a number");
                });
            }
            _ => fail(format!("unknown argument: {}", arg).as_str()),
        }
    }

    let store = EvidenceStore::new(&root).unwrap_or_else(|error| {
        fail(format!("cannot open evidence root: {}", error).as_str());
    });
    let server = McpServer::new(store, max_output_bytes);

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut writer = stdout.lock();

    for line in stdin.lock().lines() {
        let line = match line {
            Ok(line) => line,
            Err(error) => fail(format!("cannot read stdin: {}", error).as_str()),
        };
        if line.trim().is_empty() {
            continue;
        }

        let message = match serde_json::from_str(&line) {
            Ok(message) => message,
            Err(error) => {
                let _ = writeln!(writer, "{}", parse_error(error));
                let _ = writer.flush();
                continue;
            }
        };

        if let Some(response) = server.handle_message(message) {
            let _ = writeln!(writer, "{}", response);
            let _ = writer.flush();
        }
    }
}

fn parse_error(error: serde_json::Error) -> serde_json::Value {
    serde_json::json!({
        "jsonrpc": "2.0",
        "id": null,
        "error": {
            "code": -32700,
            "message": error.to_string()
        }
    })
}

fn fail(message: &str) -> ! {
    eprintln!("{}", message);
    process::exit(1);
}
