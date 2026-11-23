use std::{
    env, fs,
    io::{self, Read},
    path::PathBuf,
    process,
};

use app_template_lib::evidence::probe::{record_probe, ProbeInput};

fn main() {
    let mut args = env::args().skip(1);
    let mut root = PathBuf::from(".agent/evidence/api");
    let mut input_path: Option<PathBuf> = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--root" => {
                let Some(value) = args.next() else {
                    fail("--root requires a directory");
                };
                root = PathBuf::from(value);
            }
            "--input" => {
                let Some(value) = args.next() else {
                    fail("--input requires a JSON file");
                };
                input_path = Some(PathBuf::from(value));
            }
            _ => fail(format!("unknown argument: {}", arg).as_str()),
        }
    }

    let content = match input_path {
        Some(path) => fs::read_to_string(path).unwrap_or_else(|error| {
            fail(format!("cannot read probe input: {}", error).as_str());
        }),
        None => {
            let mut buffer = String::new();
            io::stdin()
                .read_to_string(&mut buffer)
                .unwrap_or_else(|error| {
                    fail(format!("cannot read stdin: {}", error).as_str());
                });
            buffer
        }
    };

    let input: ProbeInput = serde_json::from_str(&content).unwrap_or_else(|error| {
        fail(format!("invalid probe input JSON: {}", error).as_str());
    });

    let case = record_probe(&root, input).unwrap_or_else(|error| {
        fail(format!("cannot record probe evidence: {}", error).as_str());
    });

    let summary = serde_json::json!({
        "case_id": case.case_id,
        "source": case.source,
        "endpoint": case.endpoint,
        "outcome": case.outcome
    });
    println!("{}", summary);
}

fn fail(message: &str) -> ! {
    eprintln!("{}", message);
    process::exit(1);
}
