use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use serde_json::Value;

const MAX_REQUEST_BYTES: usize = 1024 * 1024;

pub(crate) struct MockResponse {
    status: u16,
    content_type: &'static str,
    body: String,
    extra_headers: Vec<(&'static str, String)>,
    delay: Duration,
}

impl MockResponse {
    pub(crate) fn json(status: u16, body: Value) -> Self {
        Self {
            status,
            content_type: "application/json",
            body: body.to_string(),
            extra_headers: Vec::new(),
            delay: Duration::ZERO,
        }
    }

    pub(crate) fn bytes(
        status: u16,
        body: &[u8],
        extra_headers: Vec<(&'static str, String)>,
    ) -> Self {
        Self {
            status,
            content_type: "application/octet-stream",
            body: String::from_utf8_lossy(body).into_owned(),
            extra_headers,
            delay: Duration::ZERO,
        }
    }

    pub(crate) fn text(status: u16, body: &str) -> Self {
        Self {
            status,
            content_type: "text/plain",
            body: body.to_string(),
            extra_headers: Vec::new(),
            delay: Duration::ZERO,
        }
    }

    pub(crate) fn delayed_json(body: Value, delay: Duration) -> Self {
        Self {
            status: 200,
            content_type: "application/json",
            body: body.to_string(),
            extra_headers: Vec::new(),
            delay,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct RecordedRequest {
    pub(crate) method: String,
    pub(crate) target: String,
    pub(crate) body: Vec<u8>,
    pub(crate) headers: Vec<(String, String)>,
}

pub(crate) struct MockServer {
    address: SocketAddr,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    stopping: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl MockServer {
    pub(crate) fn start(response: MockResponse) -> Self {
        Self::start_sequence(vec![response])
    }

    pub(crate) fn start_sequence(responses: Vec<MockResponse>) -> Self {
        assert!(!responses.is_empty(), "mock server needs a response");
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local mock server");
        let address = listener.local_addr().expect("mock server address");
        listener
            .set_nonblocking(true)
            .expect("nonblocking mock listener");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stopping = Arc::new(AtomicBool::new(false));
        let worker_requests = Arc::clone(&requests);
        let worker_stopping = Arc::clone(&stopping);
        let responses = Arc::new(responses);
        let worker = thread::spawn(move || {
            let mut response_index = 0;
            while !worker_stopping.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        stream
                            .set_nonblocking(false)
                            .expect("blocking mock connection");
                        let response =
                            &responses[response_index.min(responses.len().saturating_sub(1))];
                        response_index = response_index.saturating_add(1);
                        handle_connection(stream, response, &worker_requests);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            address,
            requests,
            stopping,
            worker: Some(worker),
        }
    }

    pub(crate) fn url(&self) -> String {
        format!("http://{}", self.address)
    }

    pub(crate) fn requests(&self) -> Vec<RecordedRequest> {
        self.requests
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn handle_connection(
    mut stream: TcpStream,
    response: &MockResponse,
    requests: &Mutex<Vec<RecordedRequest>>,
) {
    let Some(request) = read_request(&mut stream) else {
        return;
    };
    requests
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .push(request);
    if !response.delay.is_zero() {
        thread::sleep(response.delay);
    }
    let headers = format!(
        "HTTP/1.1 {} Mock\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
        response.status,
        response.content_type,
        response.body.len()
    );
    let mut response_headers = headers;
    for (name, value) in &response.extra_headers {
        response_headers.push_str(&format!("{name}: {value}\r\n"));
    }
    response_headers.push_str("\r\n");
    let _ = stream.write_all(response_headers.as_bytes());
    let _ = stream.write_all(response.body.as_bytes());
}

fn read_request(stream: &mut TcpStream) -> Option<RecordedRequest> {
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut bytes = Vec::new();
    let mut buffer = [0_u8; 4096];
    let (header_end, content_length) = loop {
        if let Some(header_end) = find_bytes(&bytes, b"\r\n\r\n") {
            let headers = String::from_utf8_lossy(&bytes[..header_end]);
            let content_length = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())?
                })
                .unwrap_or(0);
            break (header_end, content_length);
        }
        if bytes.len() >= MAX_REQUEST_BYTES {
            return None;
        }
        let count = stream.read(&mut buffer).ok()?;
        if count == 0 {
            return None;
        }
        bytes.extend_from_slice(&buffer[..count]);
    };
    let request_end = header_end + 4 + content_length;
    while bytes.len() < request_end && bytes.len() < MAX_REQUEST_BYTES {
        let count = stream.read(&mut buffer).ok()?;
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&buffer[..count]);
    }
    if bytes.len() < request_end {
        return None;
    }
    let request_line = String::from_utf8_lossy(&bytes[..header_end])
        .lines()
        .next()?
        .to_string();
    let mut parts = request_line.split_whitespace();
    let headers = String::from_utf8_lossy(&bytes[..header_end])
        .lines()
        .skip(1)
        .filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            Some((name.trim().to_string(), value.trim().to_string()))
        })
        .collect::<Vec<_>>();
    Some(RecordedRequest {
        method: parts.next()?.to_string(),
        target: parts.next()?.to_string(),
        body: bytes[header_end + 4..request_end].to_vec(),
        headers,
    })
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}
