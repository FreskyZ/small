use super::*;
use crate::text_repr::{from_str, side_load_trailing_whitespaces, merge_trailing_whitespace_records};

#[test]
fn test_read() {
    use std::assert_matches;

    let session = from_str(&vec![
        "name: session name",
        "metadata: 2026-10-22T07:59:01Z",
        "",
        "system 1:",
        "  content: You are a coding agent",
        "  request:",
        "    tools: [read, write]",
        "",
        "user 2>1:",
        "  content:",
        "    summary source code file src/main.rs",
        "  request:",
        "    thinking: high",
        "",
        "assistant 3>2:",
        "  content:",
        "  - kind: think",
        "    value: reasoning content",
        "    signature: signature content",
        "  - kind: text",
        "    value: normal content",
        "  - kind: tool-use",
        "    id: tool-call-id-1",
        "    name: read-file",
        "    # although you can inline json inside yaml line, there is no need to do that",
        "    input: '{ \"pathname\": \"src/main.rs\" }'",
        "  - kind: tool-use",
        "    # even chat completion api support parallel tool calls if you didn't notice",
        "    id: tool-call-id-2",
        "    name: read-file",
        "    input: '{ \"pathname\": \"src/session.rs\" }'",
        "  # store some of the response information in case they are useful",
        "  metadata:",
        "    create-time: 1",
        "    status-code: 200",
        "    header-x-ds-trace-id: x-ds-trace-id1",
        "    header-date: Sun, 25 Oct 2026 08:47:50 GMT",
        "    header-eo-log-uuid: eo-log-uuid1",
        "    model: deepseek-flasher",
        "    complete-time: 2026-10-23T06:29:10Z",
        "    token-usage: 42/325/799",
        "",
        "user 4>3:",
        "  content:",
        "  - kind: text",
        "    name: additional-manual-description",
        "    value: additional manual description",
        "  - kind: tool-result",
        "    id: tool-call-id-1",
        "    value: |-",
        "      use std::fs...",
        "      ...",
        "      struct Message...",
        "",
        "      fn read_session...",
        "      fn test_read...",
        "    metadata:",
        "      create-time: 2",
        "      complete-time: etc.1",
        "      file-size: etc.2",
        "      return-size: etc.3",
        "      git-version: etc.4",
        "  - kind: tool-result",
        "    id: tool-call-id-2",
        "    value: |-",
        "      use std::collections::{HashMap, BinaryHeap};...",
        "      ...",
    ].join("\n")).expect("deserialization failed");

    assert_eq!(session.name, "session name");
    assert_eq!(session.messages.len(), 4);
    assert_eq!(session.messages[0].id, 1);
    assert_eq!(session.messages[0].parent_id, None);
    assert_matches!(session.messages[0].role, Role::System);
    // TODO
    // assert!(session.messages[0].request_config.is_none());
    assert!(session.messages[0].response_metadata.is_none());
    assert_eq!(session.messages[0].content.len(), 1);
    let ContentBlock::Text{ name, value } = &session.messages[0].content[0] else {
        panic!("session.message[0].content[0] is not text");
    };
    assert!(name.is_none());
    assert_eq!(value, "You are a coding agent");
    assert_eq!(session.messages[1].id, 2);
    assert_eq!(session.messages[1].parent_id, Some(1));
    assert_matches!(session.messages[1].role, Role::User);
    // TODO
    // assert!(session.messages[1].request_config.is_none());
    assert!(session.messages[1].response_metadata.is_none());
    assert_eq!(session.messages[1].content.len(), 1);
    let ContentBlock::Text{ name, value } = &session.messages[1].content[0] else {
        panic!("session.messages[1].content is not plain text");
    };
    assert!(name.is_none());
    assert_eq!(value, "summary source code file src/main.rs");
    assert_eq!(session.messages[2].id, 3);
    assert_eq!(session.messages[2].parent_id, Some(2));
    assert_matches!(session.messages[2].role, Role::Assistant);
    assert_eq!(session.messages[2].content.len(), 4);
    assert_matches!(&session.messages[2].content[0], ContentBlock::Thinking{ value, .. } if value == "reasoning content");
    assert_matches!(&session.messages[2].content[1], ContentBlock::Text{ value, .. } if value == "normal content");
    let ContentBlock::ToolUse(ToolUseContentBlock{ id, name, input }) = &session.messages[2].content[2] else {
        panic!("session.messages[2].content[2] not toolcall");
    };
    assert_eq!(id, "tool-call-id-1");
    assert_eq!(name, "read-file");
    assert_eq!(input, &serde_json::json!({ "pathname": "src/main.rs" }));
    let ContentBlock::ToolUse(ToolUseContentBlock{ id, name, input }) = &session.messages[2].content[3] else {
        panic!("session.messages[2].content[3] not toolcall");
    };
    assert_eq!(id, "tool-call-id-2");
    assert_eq!(name, "read-file");
    assert_eq!(input, &serde_json::json!({ "pathname": "src/session.rs" }));
    // TODO
    // assert!(session.messages[2].request_config.is_none());
    assert!(session.messages[2].response_metadata.is_none());

    assert_eq!(session.messages[3].id, 4);
    assert_eq!(session.messages[3].parent_id, Some(3));
    assert_matches!(session.messages[3].role, Role::User);
    assert_eq!(session.messages[3].content.len(), 3);
    assert_matches!(&session.messages[3].content[0], ContentBlock::Text{ value, name }
        if name.as_deref() == Some("additional-manual-description") && value == "additional manual description");
    let ContentBlock::ToolResult(ToolResultContentBlock{ id, value, metadata }) = &session.messages[3].content[1] else {
        panic!("session.messages[3].content[1] not toolcall");
    };
    assert_eq!(id, "tool-call-id-1");
    assert_eq!(value, "use std::fs...\n...\nstruct Message...\n\nfn read_session...\nfn test_read...");
    assert_eq!(metadata.len(), 0);
    let ContentBlock::ToolResult(ToolResultContentBlock{ id, value, metadata }) = &session.messages[3].content[2] else {
        panic!("session.messages[3].content[2] not toolcall");
    };
    assert_eq!(id, "tool-call-id-2");
    assert_eq!(value, "use std::collections::{HashMap, BinaryHeap};...\n...");
    assert_eq!(metadata.len(), 0);

    let session = from_str(&vec![
        "name: session name",
        "user 1:",
        "  content:",
        "  - kind: text",
        "    name: additional-manual-description",
        "    value: additional manual description",
        "  - kind: image",
        "    path: test.jpg",
    ].join("\n")).expect("deserialization failed");

    assert_eq!(session.name, "session name");
    assert_eq!(session.messages.len(), 1);
    assert!(session.messages[0].role.is_user());
    assert_eq!(session.messages[0].id, 1);
    assert!(session.messages[0].parent_id.is_none());
    assert_eq!(session.messages[0].content.len(), 2);
    assert_matches!(&session.messages[0].content[0], ContentBlock::Text{ value, name }
        if name.as_deref() == Some("additional-manual-description") && value == "additional manual description");
    let ContentBlock::Attachment(AttachmentContentBlock{ kind, file_id, url, file_path }) = &session.messages[0].content[1] else {
        panic!("messages[0].content[1] is not attachment");
    };
    assert!(kind.is_image());
    assert!(file_id.is_none());
    assert!(url.is_none());
    assert_eq!(file_path.as_deref(), Some("test.jpg"));
}

#[test]
fn test_read_errors() {

    let Err(error) = from_str("name: name\nuser 1>2:\n  content:\n    something1\nassistant 2>1:\n  content:\n    something2") else { panic!("unexpectedly pass") };
    assert!(error.to_string().contains("loop in parent relationship"), "{}", error);

    // let Err(error) = from_str("name: name\nuser 1>2:\n  content:\n  - kind: image\n    path: not-exist.jpg") else { panic!("unexpectedly pass") };
    // assert!(error.to_string().contains("file name not-exist.jpg not found"), "{}", error);
}

#[test]
fn test_write() {
    use chrono::Utc;
    use chrono::TimeZone;

    assert_eq!(serde_yaml_ng::to_string(&Message {
        id: 3,
        parent_id: Some(2),
        role: Role::Assistant,
        content: vec![
            ContentBlock::Thinking{
                value: "why do you enable reasoning for this simple work?".to_string(),
                signature: "12345678-1234-1234-123456".to_string(),
            },
            ContentBlock::Text{
                value: "let me read the files...".to_string(),
                name: None,
            },
            ContentBlock::ToolUse(ToolUseContentBlock{
                id: "id1".to_string(),
                name: "read-file".to_string(),
                input: serde_json::json!({ "pathname": "src/main.rs" }),
            }),
            ContentBlock::ToolUse(ToolUseContentBlock{
                id: "id2".to_string(),
                name: "read-file".to_string(),
                input: serde_json::json!({ "pathname": "src/session.rs" }),
            }),
        ],
        request_config: None,
        response_metadata: Some(ResponseMetadata{
            start_time: Utc.with_ymd_and_hms(2026, 10, 31, 12, 33, 0).unwrap(),
            complete_time: Utc.with_ymd_and_hms(2026, 10, 31, 12, 35, 0).unwrap(),
            status_code: 200,
            headers: vec![("x-ds-trace-id".to_string(), "x-ds-trace-id-1".to_string())],
            model: "deepseek-flasher".to_string(),
            provider_message_id: "their-message-id".to_string(),
            stop_reason: "tool_use".to_string(),
            usage: r#"{"input_tokens":400,"cache_read_input_tokens":0,"output_tokens":40}"#.to_string(),
            additional: Vec::new(),
        }),
    }).expect("failed to serialize"), vec![
        "assistant 3>2:",
        // by the way, if you forgget the untagged, it will be content: !Blocks
        "  content:",
        "  - kind: think",
        "    value: why do you enable reasoning for this simple work?",
        "    signature: 12345678-1234-1234-123456",
        "  - kind: text",
        "    value: let me read the files...",
        "  - kind: tool-use",
        "    id: id1",
        "    name: read-file",
        "    input: '{\"pathname\":\"src/main.rs\"}'",
        "  - kind: tool-use",
        "    id: id2",
        "    name: read-file",
        "    input: '{\"pathname\":\"src/session.rs\"}'",
        "  metadata:",
        "    start-time: 2026-10-31T12:33:00Z",
        "    status-code: 200",
        "    header-x-ds-trace-id: x-ds-trace-id-1",
        "    complete-time: 2026-10-31T12:35:00Z",
        "    model: deepseek-flasher",
        "    provider-message-id: their-message-id",
        "    stop-reason: tool_use",
        r#"    usage: '{"input_tokens":400,"cache_read_input_tokens":0,"output_tokens":40}'"#, "",
    ].join("\n"));

    assert_eq!(serde_yaml_ng::to_string(&Message {
        id: 5,
        parent_id: Some(42),
        role: Role::Assistant,
        content: vec![ContentBlock::Text{ name: None, value: "this file contains...\nand this file...".to_string() }],
        request_config: None,
        response_metadata: None,
    }).expect("failed to serialize"), vec![
        "assistant 5>42:",
        // what's this |-
        // compare to |, |- means remove trailing new line
        "  content:",
        "  - kind: text",
        "    value: |-",
        "      this file contains...",
        "      and this file...", "",
    ].join("\n"));

    assert_eq!(serde_yaml_ng::to_string(&Message {
        id: 5,
        parent_id: Some(42),
        role: Role::Assistant,
        content: vec![
            ContentBlock::Thinking{ value: "this file contains...\nand this file...\n".to_string(), signature: "signature value".to_string() }
        ],
        request_config: None,
        response_metadata: None,
    }).expect("failed to serialize"), vec![
        "assistant 5>42:",
        "  content:",
        "  - kind: think",
        "    value: |-",
        "      this file contains...",
        "      and this file...",
        "    whitespace: '[[1,\"\\n\"]]'",
        "    signature: signature value", "",
    ].join("\n"));
}

#[test]
fn test_basic_compression() {
    let input = "hello  \nworld\t\nno_trailing";
    let (compressed, map) = side_load_trailing_whitespaces(input);

    assert_eq!(compressed, "hello\nworld\nno_trailing");
    assert_eq!(map.len(), 2);
    assert_eq!(map[0], (0, "  ".to_string()));
    assert_eq!(map[1], (1, "\t".to_string()));

    let restored = merge_trailing_whitespace_records(&compressed, map).unwrap();
    assert_eq!(restored, input);
}

#[test]
fn test_trailing_newlines() {
    let input = "line1\n\n\n";
    let (compressed, map) = side_load_trailing_whitespaces(input);

    println!("compressed: {:?}", compressed);
    println!("map: {:?}", map);

    let restored = merge_trailing_whitespace_records(&compressed, map).unwrap();
    assert_eq!(restored, input);
}

#[test]
fn test_empty_string() {
    let input = "";
    let (compressed, map) = side_load_trailing_whitespaces(input);
    let restored = merge_trailing_whitespace_records(&compressed, map).unwrap();
    assert_eq!(restored, input);
}
