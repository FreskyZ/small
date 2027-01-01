#![allow(dead_code)] // TODO remove
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use bytes::Bytes;
use serde::Serialize;
use serde::ser::SerializeMap;
use crate::agent::RequestConfig;
use crate::session::{MessageId, ToolResult, ToolUse};

// Append-only JSONL logger for a single `huan run` invocation.
//
// Every record is one JSON object followed by a newline. The record contains:
// - `seq`: monotonic sequence assigned while holding the logger lock
// - `ts`: RFC3339 timestamp from jiff
// - `event`: event name
// - event-specific fields

// a closed event kind is currently enough for this program
#[derive(Debug, Clone)]
pub enum Event<'a> {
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
        url: String,
        // currently this only use static str
        headers: &'a [(&'static str, &'static str)],
        request_body: &'a serde_json::Value,
    },
    LlmResponseHeader {
        status: u16,
        headers: Vec<(&'a str, &'a str)>,
    },
    // throttled response chunks
    // TODO how is this look like
    LlmResponseChunk(&'a [Bytes]),
    // response message integration error, ignore and continue
    IntegrationError(String),
    // response metadata mostly come from response header, so no information here
    LlmResponseEnd,
    ToolRunStart(&'a ToolUse),
    ToolRunEnd(&'a ToolResult),
    ToolHttpRequest {
        tool_use_id: String,
        name: String,
        url: String,
        headers: Vec<(String, String)>,
        body: serde_json::Value,
    },
    ToolHttpResponse {
        tool_use_id: String,
        name: String,
        status: u16,
        headers: Vec<(String, String)>,
        body: String,
    },
    // Same YAML text form that is appended to the session file.
    MessageProduced(&'a str),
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
    event: Event<'a>,
}

// considering session text repr and llm api use long custom impl to avoid detail conflict,
// should not append a derive(serialize) for logger which is not as important as text repr and api,
// this also makes the already very long type definition simpler

impl<'a> Serialize for Record<'a> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: serde::Serializer {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("seq", &self.seq)?;
        map.serialize_entry("ts", &self.ts)?;
        match self.event {
            Event::RunStart { session_file_path, command } => {
                map.serialize_entry("session-file-path", session_file_path)?;
                // TODO what's this look like without serde skip serializing if
                map.serialize_entry("message-id", &command.message_id)?;
                map.serialize_entry("fork-message-id", &command.fork_message_id)?;
                map.serialize_entry("dry", &!command.not_dry)?;
                if let Some(base_url) = &command.base_url {
                    map.serialize_entry("base-url", base_url)?;
                }
            },
            _ => todo!(),
        }
        map.end()
    }
}

// // this is not same as serialize into text repr, that serialize json
// // this is not same as serialize into conversation api, that have a type
// impl Serialize for ToolUse {
//     fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: serde::Serializer {
//         let mut map = serializer.serialize_map(Some(3))?;
//         map.serialize_entry("id", &self.id)?;
//         map.serialize_entry("name", &self.name)?;
//         map.serialize_entry("input", &self.input)?;
//         map.end()
//     }
// }

// // no need for description and input schema in this serialization
// impl serde::Serialize for ToolAndState {
//     fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: serde::Serializer {
//         let mut map = serializer.serialize_map(None)?;
//         map.serialize_entry("name", self.definition.name)?;
//         map.serialize_entry("state", match self.state {
//             ToolState::NotLazy => "not-lazy",
//             ToolState::LazyLoaded => "lazy-not-loaded",
//             ToolState::LazyNotLoaded => "lazy-loaded",
//         })?;
//         map.end()
//     }
// }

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
        let file = fs::OpenOptions::new().create(true).append(true).open(path)?;
        Ok(Self {
            state: Some(Arc::new(Mutex::new(State {
                next_seq: 0,
                writer: Some(Box::new(file)),
                destination: path.display().to_string(),
            }))),
        })
    }

    #[cfg(test)] // currently not used outside test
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

    pub fn log(&self, event: Event) {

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

    fn parse_lines(text: &str) -> Vec<Value> {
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

        logger.log(Event::RunStart {
            session_file_path: &Path::new("/tmp/session.yml"),
            command: &crate::RunCommand {
                message_id: Some(2),
                fork_message_id: None,
                not_dry: false,
                base_url: None,
            },
        });
        logger.log(Event::LlmResponseChunk {
            chunks: &["data: {\"type\":\"ping\"}\n\ndata: line1\ndata: line2\n\n".into()],
        });
        logger.log(Event::ToolHttpResponse {
            tool_use_id: "toolu_1".to_string(),
            name: "web-fetch".to_string(),
            status: 200,
            headers: Vec::new(),
            body: "{\"title\":\"page\",\"content\":\"hello\"}".to_string(),
        });

        let text = fs::read_to_string(&path).expect("failed to read log file");
        let lines = parse_lines(&text);
        assert_eq!(lines.len(), 3);

        for (index, line) in lines.iter().enumerate() {
            assert_eq!(line["seq"], index as u64);
            let ts = line["ts"].as_str().expect("ts must be a string");
            ts.parse::<jiff::Timestamp>().expect("ts must be valid date time");
        }

        assert_eq!(lines[0]["event"], "run-start");
        assert_eq!(lines[0]["session-file-path"], "/tmp/session.yml");
        assert_eq!(lines[0]["message-id"], 2);
        assert_eq!(lines[0]["dry"], false);

        assert_eq!(lines[1]["event"], "llm-response-chunk");
        assert_eq!(lines[1]["chunks"][0], "data: {\"type\":\"ping\"}\n\ndata: line1\ndata: line2\n\n");

        assert_eq!(lines[2]["event"], "tool-http-response");
        assert_eq!(lines[2]["tool-use-id"], "toolu_1");
        assert_eq!(lines[2]["name"], "web-fetch");
        assert_eq!(lines[2]["status"], 200);
        // assert_eq!(lines[2]["headers"], "{\"title\":\"page\",\"content\":\"hello\"}");
        assert_eq!(lines[2]["body"], "{\"title\":\"page\",\"content\":\"hello\"}");
    }

    #[test]
    fn event_names_are_stable() {
        // also serialize all events by the way
        // but don't really validate all fields, that's not meaningful
        let events = [
            Event::RunStart {
                session_file_path: &Path::new("/tmp/session.yml"),
                message_id: Some(2),
                fork_message_id: None,
                dry: false,
            },
            Event::SessionLoaded {
                name: "session name",
                workspace: &None,
                message_count: 2,
            },
            Event::WorkspaceResolved { path: &Path::new("/tmp/w") },
            Event::ThreadResolved {
                thread: &[MessageId::new(2).unwrap(), MessageId::new(3).unwrap()]
            },
            Event::RequestConfigResolved {
                value: &RequestConfig {
                    model: "deepseek-flash".to_string(),
                    thinking: crate::session::Thinking::Switch(true),
                    title_suggestion: false,
                    tools: vec![
                        crate::agent::ToolAndState {
                            definition: crate::tools::ALL_DEFINITIONS[0],
                            state: crate::agent::ToolState::NotLazy,
                        },
                    ],
                },
            },
            Event::LlmRequest {
                url: "https://example.test/v1/messages".to_string(),
                headers: &[("content-type", "application/json")],
                request_body: &serde_json::json!({"model": "deepseek-flash", "stream": true}),
            },
            Event::LlmResponseHeader {
                status: 200,
                headers: vec![("content-type", "text/event-stream")],
            },
            Event::LlmResponseChunk {
                chunks: &["data: {}\n\n".into()],
            },
            Event::IntegrationError { message: "multiple start event?".to_string() },
            Event::LlmResponseEnd,
            Event::ToolRunStart {
                tool_use_id: "toolu_1".to_string(),
                name: "read".to_string(),
                input: "{}".to_string(),
            },
            Event::ToolRunEnd {
                tool_use_id: "toolu_1".to_string(),
                name: "read".to_string(),
                content: "read result: ...".to_string(),
                metadata: vec![("key".to_string(), serde_json::json!(1))],
            },
            Event::ToolHttpRequest {
                tool_use_id: "toolu_2".to_string(),
                name: "web-fetch".to_string(),
                url: "https://api.deepseek.com/v1/tools/search".to_string(),
                headers: vec![("key".to_string(), "1".to_string())],
                body: serde_json::json!({ "file-name": "file-name.txt" }),
            },
            Event::ToolHttpResponse {
                tool_use_id: "toolu_2".to_string(),
                name: "web-fetch".to_string(),
                status: 200,
                headers: vec![("key".to_string(), "1".to_string())],
                body: "{}".to_string(),
            },
            Event::MessageProduced {
                message: "id: 3\nrole: assistant\n",
            },
            Event::SessionCommitted {
                session_file_path: &Path::new("/tmp/session.yml"),
                message_id: MessageId::new(3).unwrap(),
            },
            Event::RunEnd{ kind: "end-turn".to_string() },
        ];
        let expected = [
            "run-start",
            "session-loaded",
            "workspace-resolved",
            "thread-resolved",
            "request-config-resolved",
            "llm-request",
            "llm-response-header",
            "llm-response-chunk",
            "byte-stream-error",
            "event-stream-error",
            "integration-error",
            "llm-response-end",
            "tool-run-start",
            "tool-run-end",
            "tool-http-request",
            "tool-http-response",
            "message-produced",
            "session-committed",
            "run-end",
        ];
        let temp = TestDir::new("names");
        let path = temp.path.join("run.jsonl");
        let logger = Logger::new(&path).expect("failed to new");
        for event in events {
            logger.log(event);
        }
        let lines = parse_lines(&fs::read_to_string(&path).expect("failed to read log file"));
        assert_eq!(lines.len(), expected.len());
        for (line, expected_name) in lines.iter().zip(expected) {
            assert_eq!(line["event"], expected_name);
        }
    }

    #[test]
    fn empty_logger_do_nothing() {
        let logger = Logger::empty();
        assert!(!logger.is_enabled());
        logger.log(Event::WorkspaceResolved { path: &Path::new("") });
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
        logger.log(Event::Other(String::new()));
        assert!(!logger.is_enabled());
        logger.log(Event::Other(String::new()));
        logger.log(Event::IntegrationError { message: String::new() });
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
                    logger.log(Event::ToolRunStart {
                        tool_use_id: format!("tool-{}-{}", worker, index),
                        name: "bash".to_string(),
                        input: format!("{{\"command\": \"{}\" }}", "x".repeat(256)),
                    });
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
