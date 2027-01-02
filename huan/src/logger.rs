use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use bytes::Bytes;
use serde::Serialize;
use serde::ser::SerializeMap;
use crate::agent::{RequestConfig, ToolAndState, ToolState};
use crate::session::{MessageId, ToolResult, ToolUse};

// Append-only JSONL logger for a single `huan run` invocation.
//
// Every record is one JSON object followed by a newline. The record contains:
// - `seq`: monotonic sequence assigned while holding the logger lock
// - `ts`: RFC3339 timestamp from jiff
// - `kind`: event kind
// - event-specific fields

// a closed event kind is currently enough for this program
#[derive(Debug, Clone)]
pub enum LogEvent<'a> {
    // you need this rename all to rename fields in variant?
    RunStart {
        session_file_path: &'a Path,
        command: &'a super::RunCommand,
    },
    SessionLoaded {
        name: &'a str,
        workspace: Option<&'a Path>,
        message_count: usize,
    },
    WorkspaceResolved(&'a Path),
    ThreadResolved(&'a [MessageId]),
    RequestConfigResolved(&'a RequestConfig),
    LlmRequest {
        url: &'a str,
        // currently this only use static str
        headers: &'a [(&'static str, &'static str)],
        request_body: &'a serde_json::Value,
    },
    LlmResponseHeader {
        status: u16,
        headers: Vec<(&'a str, &'a str)>,
    },
    // throttled response chunks
    LlmResponseChunk(&'a [Bytes]),
    // response message integration error, ignore and continue
    IntegrationError(String),
    // response metadata mostly come from response header, so no information here
    LlmResponseEnd,
    ToolRunStart(&'a ToolUse),
    ToolRunEnd(&'a ToolResult),
    ToolHttpRequest {
        tool_use_id: &'a str,
        name: &'static str,
        url: &'a str,
        // currently this seems enough?
        headers: &'a [(&'static str, &'static str)],
        request_body: &'a serde_json::Value,
    },
    ToolHttpResponse {
        tool_use_id: &'a str,
        name: &'static str,
        status: u16,
        headers: &'a [(String, String)],
        response_body: &'a str,
    },
    ToolStateUpdated(&'a [ToolAndState]),
    // Same YAML text form that is appended to the session file.
    NewMessage(&'a str),
    SessionCommitted {
        session_file_path: &'a Path,
        message_id: MessageId,
    },
    // currently may be end-turn, canceled, incomplete-tool-result-completion, error?
    RunEnd { kind: String },
    // there will always be some time you need this
    Other(String),
    // citical error that ends the program
    CriticalError(String),
}

struct Record<'a> {
    seq: u64,
    ts: jiff::Timestamp,
    event: LogEvent<'a>,
}

// considering session text repr and llm api use long custom impl to avoid detail conflict,
// should not append a derive(serialize) for logger which is not as important as text repr and api,
// this also makes the already very long type definition simpler

struct ToolAndStateSerializeHelper<'a>(&'a ToolAndState);
// no need for description and input schema in this serialization
impl<'a> serde::Serialize for ToolAndStateSerializeHelper<'a> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: serde::Serializer {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("name", self.0.definition.name)?;
        map.serialize_entry("state", match self.0.state {
            ToolState::NotLazy => "not-lazy",
            ToolState::LazyLoaded => "lazy-loaded",
            ToolState::LazyNotLoaded => "lazy-not-loaded",
        })?;
        map.end()
    }
}
impl<'a> Serialize for Record<'a> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: serde::Serializer {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("seq", &self.seq)?;
        map.serialize_entry("ts", &self.ts)?;
        match &self.event {
            LogEvent::RunStart { session_file_path, command } => {
                map.serialize_entry("kind", "run-start")?;
                map.serialize_entry("session-file-path", session_file_path)?;
                // this will become json null if you directly serialize Option here,
                // which may be better because log reader may assume field missing but not empty
                map.serialize_entry("message-id", &command.message_id)?;
                map.serialize_entry("fork-message-id", &command.fork_message_id)?;
                map.serialize_entry("dry", &!command.not_dry)?;
                if let Some(base_url) = &command.base_url {
                    map.serialize_entry("base-url", base_url)?;
                }
            },
            LogEvent::SessionLoaded { name, workspace, message_count } => {
                map.serialize_entry("kind", "session-load")?;
                map.serialize_entry("session-name", name)?;
                if let Some(workspace) = workspace {
                    map.serialize_entry("workspace", workspace)?;
                }
                map.serialize_entry("message-count", message_count)?;
            },
            LogEvent::WorkspaceResolved(path) => {
                map.serialize_entry("kind", "workspace-resolve")?;
                map.serialize_entry("workspace", path)?;
            },
            LogEvent::ThreadResolved(thread) => {
                map.serialize_entry("kind", "thread-resolve")?;
                map.serialize_entry("thread", &thread.iter().map(|v| v.get()).collect::<Vec<_>>())?;
            },
            LogEvent::RequestConfigResolved(request_config) => {
                map.serialize_entry("kind", "request-config-resolve")?;
                map.serialize_entry("model", &request_config.model)?;
                map.serialize_entry("thinking", &request_config.thinking)?;
                map.serialize_entry("title-suggestion", &request_config.title_suggestion)?;
                map.serialize_entry("tool-state", &request_config.tools
                    .iter().map(ToolAndStateSerializeHelper).collect::<Vec<_>>())?;
            },
            LogEvent::LlmRequest { url, headers, request_body } => {
                map.serialize_entry("kind", "llm-request")?;
                map.serialize_entry("url", url)?;
                map.serialize_entry("headers", headers)?;
                map.serialize_entry("request-body", request_body)?;
            },
            LogEvent::LlmResponseHeader { status, headers } => {
                map.serialize_entry("kind", "llm-response-header")?;
                map.serialize_entry("status", status)?;
                map.serialize_entry("headers", headers)?;
            },
            LogEvent::LlmResponseChunk(chunks) => {
                map.serialize_entry("kind", "llm-response-chunk")?;
                // bytes bytes serialize into u8 array, slice of bytes bytes serialize into u8 array array,
                // to make things more expected, serde_yaml_ng don't support bytes bytes with serde feature
                map.serialize_entry("chunks", chunks)?;
            },
            LogEvent::IntegrationError(error) => {
                map.serialize_entry("kind", "llm-response-integration-error")?;
                map.serialize_entry("error", error)?;
            },
            LogEvent::LlmResponseEnd => {
                map.serialize_entry("kind", "llm-response-end")?;
            },
            // this is same as session text file
            LogEvent::ToolRunStart(tool_use) => {
                map.serialize_entry("kind", "tool-use")?;
                map.serialize_entry("id", &tool_use.id)?;
                map.serialize_entry("name", &tool_use.name)?;
                map.serialize_entry("input", &tool_use.input)?;
            },
            // this is a lot simpler than session text file
            LogEvent::ToolRunEnd(tool_result) => {
                map.serialize_entry("kind", "tool-result")?;
                map.serialize_entry("id", &tool_result.id)?;
                map.serialize_entry("content",
                    &crate::session::parse::ToolResultContentSerializeHelper(&tool_result.content))?;
                if !tool_result.metadata.is_empty() {
                    map.serialize_entry("metadata", &tool_result.metadata)?;
                }
            },
            LogEvent::ToolHttpRequest { tool_use_id, name, url, headers, request_body } => {
                map.serialize_entry("kind", "tool-http-request")?;
                map.serialize_entry("id", tool_use_id)?;
                map.serialize_entry("name", name)?;
                map.serialize_entry("url", url)?;
                map.serialize_entry("headers", headers)?;
                map.serialize_entry("body", request_body)?;
            },
            LogEvent::ToolHttpResponse { tool_use_id, name, status, headers, response_body }=> {
                map.serialize_entry("kind", "tool-http-response")?;
                map.serialize_entry("id", tool_use_id)?;
                map.serialize_entry("name", name)?;
                map.serialize_entry("status", status)?;
                map.serialize_entry("headers", headers)?;
                map.serialize_entry("body", response_body)?;
            },
            LogEvent::ToolStateUpdated(tools) => {
                map.serialize_entry("kind", "tool-state-update")?;
                map.serialize_entry("tool-state", &tools
                    .iter().map(ToolAndStateSerializeHelper).collect::<Vec<_>>())?;
            },
            LogEvent::NewMessage(message) => {
                map.serialize_entry("kind", "new-message")?;
                map.serialize_entry("message", message)?;
            },
            LogEvent::SessionCommitted { session_file_path, message_id } => {
                map.serialize_entry("kind", "session-commit")?;
                map.serialize_entry("session-file-path", session_file_path)?;
                map.serialize_entry("message-id", &message_id.get())?;
            },
            LogEvent::RunEnd{ kind } => {
                map.serialize_entry("kind", "run-end")?;
                map.serialize_entry("run-end-kind", kind)?;
            },
            LogEvent::Other(message) => {
                map.serialize_entry("kind", "other")?;
                map.serialize_entry("message", message)?;
            },
            LogEvent::CriticalError(error) => {
                map.serialize_entry("kind", "critical-error")?;
                map.serialize_entry("message", error)?;
            },
        }
        map.end()
    }
}

struct State {
    next_seq: u64,
    // make this another Option to abort writing when write error happens
    writer: Option<Box<dyn Write + Send>>,
    // output destination display name
    destination: String,
}
#[derive(Clone)]
pub struct Logger {
    state: Option<Arc<Mutex<State>>>,
}

impl Logger {

    pub fn new(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() && !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
        let file = fs::OpenOptions::new().create_new(true).append(true).open(path)?;
        Ok(Self {
            state: Some(Arc::new(Mutex::new(State {
                next_seq: 0,
                writer: Some(Box::new(file)),
                destination: path.display().to_string(),
            }))),
        })
    }

    #[allow(dead_code)] // currently not used outside test
    pub fn empty() -> Self {
        Self { state: None }
    }
    #[allow(dead_code)] // currently not used outside test
    pub fn is_enabled(&self) -> bool {
        let Some(state) = &self.state else { return false };
        let guard = match state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.writer.is_some()
    }

    pub fn log(&self, event: LogEvent) {

        let Some(state) = &self.state else { return };
        let mut guard = match state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if guard.writer.is_none() { return }

        let record = Record { seq: guard.next_seq, ts: jiff::Timestamp::now(), event };
        let mut line = match serde_json::to_vec(&record) {
            Ok(line) => line,
            Err(error) => {
                eprintln!("failed to serialize data, how do you achieve that? {}, {:?}", error, record.event);
                return;
            },
        };
        line.push(b'\n');

        let write_result = {
            // unwrap: writer was checked above
            let writer = guard.writer.as_mut().unwrap();
            writer.write_all(&line).and_then(|_| writer.flush())
        };
        match write_result {
            Ok(_) => {
                guard.next_seq += 1;
            },
            Err(error) => {
                guard.writer = None;
                let destination = guard.destination.clone();
                drop(guard);
                eprintln!("warning: failed to write log file {}, disabling logging: {}", destination, error);
            },
        }
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(name: &str) -> Self {
            static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "huan-logger-test-{}-{}-{}",
                std::process::id(),
                id,
                name,
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("failed to create test directory");
            Self { path }
        }
    }
    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn parse_lines(text: &str) -> Vec<serde_json::Value> {
        assert!(text.ends_with('\n'), "log file must end with newline");
        text[..text.len() - 1]
            .split('\n')
            .map(|line| serde_json::from_str(line).expect("log line must be valid json"))
            .collect()
    }

    #[test]
    fn basic_write() {

        let temp = TestDir::new("envelope");
        let path = temp.path.join("nested").join("run.jsonl");
        let logger = Logger::new(&path).expect("unexpected create error");
        assert!(logger.is_enabled());

        logger.log(LogEvent::RunStart {
            session_file_path: Path::new("/tmp/session.yml"),
            command: &crate::RunCommand {
                message_id: Some(2),
                fork_message_id: None,
                not_dry: false,
                base_url: None,
            },
        });
        logger.log(LogEvent::LlmResponseChunk(
            &["data: {\"type\":\"ping\"}\n\ndata: line1\ndata: line2\n\n".into()],
        ));
        logger.log(LogEvent::ToolHttpResponse {
            tool_use_id: "toolu_1",
            name: "web-fetch",
            status: 200,
            headers: &[],
            response_body: "{\"title\":\"page\",\"content\":\"hello\"}",
        });

        let text = fs::read_to_string(&path).expect("failed to read log file");
        let lines = parse_lines(&text);
        assert_eq!(lines.len(), 3);

        for (index, line) in lines.iter().enumerate() {
            assert_eq!(line["seq"], index as u64);
            let ts = line["ts"].as_str().expect("ts must be a string");
            ts.parse::<jiff::Timestamp>().expect("ts must be valid date time");
        }

        assert_eq!(lines[0]["kind"], "run-start");
        assert_eq!(lines[0]["session-file-path"], "/tmp/session.yml");
        assert_eq!(lines[0]["message-id"], 2);
        assert_eq!(lines[0]["dry"], true);

        assert_eq!(lines[1]["kind"], "llm-response-chunk");
        for (byte_index, &byte) in b"data: {\"type\":\"ping\"}\n\ndata: line1\ndata: line2\n\n".iter().enumerate() {
            assert_eq!(lines[1]["chunks"][0][byte_index], byte);
        }

        assert_eq!(lines[2]["kind"], "tool-http-response");
        assert_eq!(lines[2]["id"], "toolu_1");
        assert_eq!(lines[2]["name"], "web-fetch");
        assert_eq!(lines[2]["status"], 200);
        // assert_eq!(lines[2]["headers"], "{\"title\":\"page\",\"content\":\"hello\"}");
        assert_eq!(lines[2]["body"], "{\"title\":\"page\",\"content\":\"hello\"}");
    }

    #[test]
    fn existing_path() {
        let temp = TestDir::new("existing-path");
        let path = temp.path.join("existing.jsonl");
        fs::write(&path, "existing-content").expect("failed to write test file");
        let Err(error) = Logger::new(&path) else { panic!("unexpected not error"); };
        // TODO this is not my error message
        assert!(error.to_string().contains("File exists"));
    }

    #[test]
    fn empty_logger() {
        let logger = Logger::empty();
        assert!(!logger.is_enabled());
        logger.log(LogEvent::WorkspaceResolved(Path::new("")));
        assert!(!logger.is_enabled());
    }

    struct FailingWriter {
        writes: Arc<AtomicUsize>,
    }
    impl Write for FailingWriter {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            self.writes.fetch_add(1, Ordering::SeqCst);
            Err(io::Error::other("simulated failure"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn write_failure_disables_logger() {
        let writes = Arc::new(AtomicUsize::new(0));
        let logger = Logger {
            state: Some(Arc::new(Mutex::new(State {
                next_seq: 0,
                writer: Some(Box::new(FailingWriter { writes: writes.clone() })),
                destination: "test-writer".into(),
            }))),
        };
        assert!(logger.is_enabled());
        logger.log(LogEvent::Other(String::new()));
        assert!(!logger.is_enabled());
        logger.log(LogEvent::Other(String::new()));
        logger.log(LogEvent::IntegrationError(String::new()));
        assert_eq!(writes.load(Ordering::SeqCst), 1);
        assert!(!logger.is_enabled());
    }

    #[test]
    fn parallel_logs() {
        let temp = TestDir::new("parallel");
        let path = temp.path.join("run.jsonl");
        let logger = Logger::new(&path).unwrap();
        let mut handles = Vec::new();
        for worker in 0..4 {
            let logger = logger.clone();
            handles.push(std::thread::spawn(move || {
                for index in 0..25 {
                    logger.log(LogEvent::ToolRunStart(&ToolUse {
                        id: format!("tool-{}-{}", worker, index),
                        name: "bash".to_string(),
                        input: serde_json::json!(null),
                    }));
                }
            }));
        }
        for handle in handles {
            handle.join().expect("logger thread panicked");
        }
        let lines = parse_lines(&fs::read_to_string(&path).expect("failed to read log file"));
        assert_eq!(lines.len(), 100);
        let seqs = lines.iter().map(|line| line["seq"].as_u64().unwrap()).collect::<Vec<_>>();
        assert_eq!(seqs, (0..100).collect::<Vec<_>>());
    }
}
