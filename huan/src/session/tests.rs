use std::fmt::Write as _;
use serde_json::json;

use super::*;

#[test]
fn test_persistent_whitespace() {

    macro_rules! case {
        (trim $input:literal to be $trimmed:literal and $sidemap:expr) => {{
            let input = $input;
            let (trimmed, sidemap) = super::parse::side_load_trailing_whitespaces(input);
            assert_eq!(trimmed, $trimmed);
            let expect_sidemap: &[(usize, &str)] = &$sidemap;
            assert_eq!(sidemap.len(), expect_sidemap.len());
            for (actual, expect) in sidemap.iter().zip(expect_sidemap.into_iter()) {
                assert_eq!(actual.0, expect.0);
                assert_eq!(actual.1, expect.1);
            }
            let restored = super::parse::merge_trailing_whitespace_records(&trimmed, sidemap).expect("unexpected error");
            assert_eq!(restored, input);
            // trimmed value is already stable: side loading again yields no records
            let (trimmed_again, records_again) = super::parse::side_load_trailing_whitespaces(&trimmed);
            assert_eq!(trimmed_again, $trimmed);
            assert!(records_again.is_empty(), "trimmed value still has trailing whitespace records: {:?}", records_again);
            // merging without records is identity on a trimmed value
            let merged_empty = super::parse::merge_trailing_whitespace_records(&trimmed, Vec::new()).expect("unexpected error");
            assert_eq!(merged_empty, $trimmed);
        }};
        // in case you edit whitespace map by accident or edit original content without editing whitespace map
        (merge $trimmed:literal and $sidemap:expr; to be $merged:literal) => {{
            let trimmed = $trimmed;
            let sidemap: &[(usize, &str)] = &$sidemap;
            let sidemap = sidemap.into_iter().map(|e| (e.0, e.1.to_string())).collect();
            let restored = super::parse::merge_trailing_whitespace_records(trimmed, sidemap).expect("unexpected error");
            assert_eq!(restored, $merged);
            // trimmed value is already stable: side loading again yields no records
            let (trimmed_again, records_again) = super::parse::side_load_trailing_whitespaces(trimmed);
            assert_eq!(trimmed_again, trimmed);
            assert!(records_again.is_empty(), "trimmed value still has trailing whitespace records: {:?}", records_again);
            // merging without records is identity on a trimmed value
            let merged_empty = super::parse::merge_trailing_whitespace_records(trimmed, Vec::new()).expect("unexpected error");
            assert_eq!(merged_empty, trimmed);
        }};
        (merge $trimmed:literal and $sidemap:expr; to error $error:expr) => {{
            let trimmed = $trimmed;
            let sidemap: &[(usize, &str)] = &$sidemap;
            let sidemap = sidemap.into_iter().map(|e| (e.0, e.1.to_string())).collect();
            let error = super::parse::merge_trailing_whitespace_records(trimmed, sidemap).expect_err("unexpected not error");
            assert_eq!(error, $error);
        }};
    }

    // normal
    case!(trim "hello  \nworld\t\nno_trailing" to be "hello\nworld\nno_trailing" and [(0, "  "), (1, "\t")]);
    // single line, no whitespace at all
    case!(trim "no_trailing" to be "no_trailing" and []);
    // single line with trailing spaces only
    case!(trim "hello   " to be "hello" and [(0, "   ")]);
    // single line with trailing tab
    case!(trim "hello\t" to be "hello" and [(0, "\t")]);
    // interior whitespace is preserved, only line end whitespace is side loaded
    case!(trim "let x = 1;   \nlet y = a  b;" to be "let x = 1;\nlet y = a  b;" and [(0, "   ")]);
    // trailing whitespace on last line without newline
    case!(trim "line1\nline2  \t" to be "line1\nline2" and [(1, "  \t")]);
    // trailing empty lines
    case!(trim "line1\n\n\n" to be "line1" and [(0, "\n\n\n")]);
    // trailing whitespace followed by trailing empty lines collapses into last line record
    case!(trim "line1  \n\n\n" to be "line1" and [(0, "  \n\n\n")]);
    // blank lines before content
    case!(trim "\nleading newline" to be "\nleading newline" and []);
    // whitespace only lines before content
    case!(trim "  \n\t\ncontent" to be "\n\ncontent" and [(0, "  "), (1, "\t")]);
    // interior empty lines are preserved as is
    case!(trim "a\n\n\nb" to be "a\n\n\nb" and []);
    // empty string
    case!(trim "" to be "" and []);
    // whitespace only values
    case!(trim "   " to be "" and [(0, "   ")]);
    case!(trim "\n" to be "" and [(0, "\n")]);
    case!(trim "\n\n" to be "" and [(0, "\n\n")]);
    case!(trim " \n\t\n" to be "" and [(0, " \n\t\n")]);
    // crlf line endings are kept in whitespace records instead of being normalized
    case!(trim "alpha\r\n\r\nbeta\r\n" to be "alpha\n\nbeta" and [(0, "\r"), (1, "\r"), (2, "\r\n")]);
    case!(trim "alpha\r\nbeta" to be "alpha\nbeta" and [(0, "\r")]);
    // lone carriage return at line end and inside line
    case!(trim "a\rb\r" to be "a\rb" and [(0, "\r")]);
    case!(trim "a\rb" to be "a\rb" and []);
    // only ascii whitespace is trimmed, unicode whitespace is content
    case!(trim "hello\u{00a0}" to be "hello\u{00a0}" and []);
    case!(trim "hello\u{3000}" to be "hello\u{3000}" and []);

    // empty string
    case!(merge "" and []; to be "");
    // not in order
    case!(merge "a\nb\nc" and [(2, "\t"), (0, "  ")]; to be "a  \nb\nc\t");
    // out of range
    case!(merge "line0\nline1" and [(2, "  ")]; to error "side map line numbers out of range: [2]");
    // empty string
    case!(merge "" and [(1, " ")]; to error "side map line numbers out of range: [1]");
    // duplicate records for same line
    case!(merge "line0\nline1" and [(0, "  "), (0, "  ")]; to error "duplicate line number, how do you make that?");
}

// convert plain sequence to sparse array
pub fn make_session(name: &str, workspace: Option<&str>, messages: Vec<Message>) -> Session {
    let size = messages.iter().map(|message| message.id.get()).max().map(|id| id + 1).unwrap_or(0);
    let mut sparse_messages = std::iter::repeat_with(|| None).take(size).collect::<Vec<_>>();
    for message in messages {
        let index = message.id.get();
        assert!(sparse_messages[index].is_none(), "duplicate message id in expected session: {}", index);
        sparse_messages[index] = Some(message);
    }
    Session{ name: name.to_string(), workspace: workspace.map(PathBuf::from), messages: Messages(sparse_messages) }
}

macro_rules! make {
    // messageid
    (id $value:expr) =>
        (crate::session::MessageId::new($value).expect("test message id must be positive"));
    // text block
    (text $text:literal) =>
        (crate::session::ContentBlock::Text{ name: None, value: $text.to_string() });
    (text $text:literal with name $name:literal) =>
        (crate::session::ContentBlock::Text{ name: Some($name.to_string()), value: $text.to_string() });
    // thinking block
    (thinking $thinking:literal) =>
        (crate::session::ContentBlock::Thinking{ value: $thinking.to_string(), signature: String::new() });
    (thinking $thinking:literal sig $sig:literal) =>
        (crate::session::ContentBlock::Thinking{ value: $thinking.to_string(), signature: $sig.to_string() });
    // attachment block
    (image id: $id:expr, url: $url:expr, path: $path:expr) =>
        (make!(@attachment crate::session::AttachmentKind::Image, $id, $url, $path));
    (document id: $id:expr, url: $url:expr, path: $path:expr) =>
        (make!(@attachment crate::session::AttachmentKind::Document, $id, $url, $path));
    (@attachment $kind:expr, $id:expr, $url:expr, $path:expr) => (crate::session::ContentBlock::Attachment(crate::session::Attachment{
        kind: $kind,
        file_id: $id.map(str::to_string),
        url: $url.map(str::to_string),
        file_path: $path.map(str::to_string),
    }));
    // tool use block
    (use $id:literal: $name:literal $input:expr) =>
        (crate::session::ContentBlock::ToolUse(ToolUse{ id: $id.to_string(), name: $name.to_string(), input: $input }));
    // when you don't care about input
    (use $id:literal: $name:literal) =>
        (crate::session::ContentBlock::ToolUse(ToolUse{ id: $id.to_string(), name: $name.to_string(), input: serde_json::json!({}) }));
    // tool result block
    (result $id:literal: $value:literal) =>
        (crate::session::ContentBlock::ToolResult(ToolResult{ id: $id.to_string(),
            content: vec![crate::session::ToolResultContentBlock::Text{ value: $value.to_string() }], metadata: Vec::new() }));
    (result $id:literal: [$($content:expr),+$(,)?]) =>
        (crate::session::ContentBlock::ToolResult(ToolResult{ id: $id.to_string(), content: vec![$($content),+], metadata: Vec::new() }));
    // tool result block content block
    (result_text $value:literal) =>
        (crate::session::ToolResultContentBlock::Text{ value: $value.to_string() });
    (result_image id: $id:expr, url: $url:expr, path: $path:expr) =>
        (crate::session::ToolResultContentBlock::Attachment(crate::session::Attachment{
            kind: crate::session::AttachmentKind::Image,
            file_id: $id.map(str::to_string),
            url: $url.map(str::to_string),
            file_path: $path.map(str::to_string),
        }));
    (tool-ref $name:literal) =>
        (crate::session::ToolResultContentBlock::ToolReference{ name: $name.to_string() });
    // tool addition block
    (tool-add $name:literal) =>
        (crate::session::ContentBlock::ToolAddition{ name: $name.to_string() });
    // thinking mode
    (thinking_mode none) => (None);
    (thinking_mode false) => (Some(Thinking::Switch(false)));
    (thinking_mode true) => (Some(Thinking::Switch(true)));
    (thinking_mode high) => (Some(Thinking::Effort("high")));
    (thinking_mode max) => (Some(Thinking::Effort("max")));
    // request config
    (request
        model: $model:expr,
        thinking: $thinking:ident,
        tools: $tools:expr,
        lazy-tools: $lazy_tools:expr,
        title-suggestion: $title_suggestion:expr $(,)?
    ) => (crate::session::RequestConfig {
        model: $model.map(str::to_string),
        thinking: make!(thinking_mode $thinking),
        tool_names: $tools.map(|names: Vec<&str>| names.iter().map(|name| name.to_string()).collect()),
        lazy_tool_names: $lazy_tools.map(|names: Vec<&str>| names.iter().map(|name| name.to_string()).collect()),
        title_suggestion: $title_suggestion,
    });
    // role
    (role user) => (crate::session::Role::User);
    (role system) => (crate::session::Role::System);
    (role assistant) => (crate::session::Role::Assistant);
    // message
    (message $role:ident $id:literal, content: [$($block:expr),+$(,)?]) =>
        (make!(@message $role, $id, None, [$($block),+], None, Vec::new(), false));
    (message $role:ident $id:literal>$pid:literal, content: [$($block:expr),+$(,)?]) =>
        (make!(@message $role, $id, Some(make!(id $pid)), [$($block),+], None, Vec::new(), false));
    (message $role:ident $id:literal, content: [$($block:expr),+$(,)?], request: $request:expr) =>
        (make!(@message $role, $id, None, [$($block),+], Some($request), Vec::new(), false));
    (message $role:ident $id:literal>$pid:literal, content: [$($block:expr),+$(,)?], request: $request:expr) =>
        (make!(@message $role, $id, Some(make!(id $pid)), [$($block),+], Some($request), Vec::new(), false));
    (message $role:ident $id:literal, content: [$($block:expr),+$(,)?], system: [$($sid:literal),*$(,)?]) =>
        (make!(@message $role, $id, None, [$($block),+], None, vec![$(make!(id $sid)),*], false));
    (message $role:ident $id:literal>$pid:literal, content: [$($block:expr),+$(,)?], system: [$($sid:literal),*$(,)?]) =>
        (make!(@message $role, $id, Some(make!(id $pid)), [$($block),+], None, vec![$(make!(id $sid)),*], false));
    (message $role:ident $id:literal, content: [$($block:expr),+$(,)?], stop) =>
        (make!(@message $role, $id, None, [$($block),+], None, Vec::new(), true));
    (message $role:ident $id:literal>$pid:literal, content: [$($block:expr),+$(,)?], stop) =>
        (make!(@message $role, $id, Some(make!(id $pid)), [$($block),+], None, Vec::new(), true));
    (@message $role:ident, $id:literal, $pid:expr, [$($block:expr),+$(,)?], $request:expr, $system:expr, $stop:expr) => (crate::session::Message {
        id: make!(id $id),
        parent_id: $pid,
        system_message_ids: $system,
        role: make!(role $role),
        content: vec![$($block),+],
        request_config: $request,
        response_metadata: None,
        stop: $stop,
    });
    (session $name:literal: [$($message:expr,)+]) => (crate::session::tests::make_session($name, None, vec![$($message,)+]));
}
pub(crate) use make;

static RE_SOURCE_LOCATION: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"at line \d+ column \d+$").unwrap());

macro_rules! read_case {
    ([$($input:literal,)+] to be $expect:expr) => {{
        let input = [$($input,)+].join("\n");
        let actual: Session = input.parse()
            .unwrap_or_else(|error| panic!("failed to parse session:\ninput:\n{}\nerror: {:#}", input, error));
        let expect = $expect;
        if actual != expect {
            panic!("parsed session mismatch\ninput:\n{}\nactual:\n{:#?}\nexpected:\n{:#?}", input, actual, expect);
        }
    }};
    ([$($input:literal,)+] to error $error:expr) => {{
        let input = [$($input,)+].join("\n");
        let error = input.parse::<Session>().expect_err("expected parse to fail").to_string();
        assert_eq!(RE_SOURCE_LOCATION.replace(&error, "at ..."), $error, "input:\n{}", input);
    }};
}

#[test]
fn test_read_basic() {

    // basic
    read_case!([
        "name: relative workspace",
        "workspace: sessions/data",
        "user 1:",
        "  content: hello",
    ] to be make_session("relative workspace", Some("sessions/data"), vec![
        make!(message user 1, content: [make!(text "hello")]),
    ]));

    // basic multiple messages and complex content
    read_case!([
        "name: session name",
        "system 1:",
        "  content: You are a coding agent",
        "user 2:",
        "  content: hello",
        "assistant 3>2:",
        "  content:",
        "  - kind: think",
        "    value: reasoning content",
        "    signature: sig-1",
        "  - kind: text",
        "    value: answer content",
        "  - kind: tool-use",
        "    id: tool-call-id-1",
        "    name: read-file",
        "    input: '{\"path\":\"src/main.rs\"}'",
        "user 4>3:",
        "  content:",
        "  - kind: tool-result",
        "    id: tool-call-id-1",
        "    value: file content",
    ] to be make!(session "session name": [
        make!(message system 1, content: [make!(text "You are a coding agent")]),
        make!(message user 2, content: [make!(text "hello")]),
        make!(message assistant 3>2, content: [
            make!(thinking "reasoning content" sig "sig-1"),
            make!(text "answer content"),
            make!(use "tool-call-id-1": "read-file"(json!({ "path": "src/main.rs" }))),
        ]),
        make!(message user 4>3, content: [make!(result "tool-call-id-1": "file content")]),
    ]));

    // accept number as content
    read_case!([
        "name: numeric content",
        "user 1:",
        "  content: 123",
    ] to be make!(session "numeric content": [
        make!(message user 1, content: [make!(text "123")]),
    ]));

    // ignore metadata
    read_case!([
        "name: content forms",
        "system 1:",
        "  metadata:",
        "    ignored: true",
        "  content: |-",
        "    system line 1",
        "    system line 2",
        "user 2:",
        "  content: streamed text",
        "  metadata: ignored metadata",
        "assistant 3>2:",
        "  content:",
        "  - kind: text",
        "    value: answer",
        "  metadata:",
        "    status-code: 200",
    ] to be make!(session "content forms": [
        make!(message system 1, content: [make!(text "system line 1\nsystem line 2")]),
        make!(message user 2, content: [make!(text "streamed text")]),
        make!(message assistant 3>2, content: [make!(text "answer")]),
    ]));

    // stop flag is parsed and defaults to false
    read_case!([
        "name: stop flag",
        "user 1:",
        "  content: stopped",
        "  stop: true",
    ] to be make!(session "stop flag": [
        make!(message user 1, content: [make!(text "stopped")], stop),
    ]));
    read_case!([
        "name: explicit false stop flag",
        "user 1:",
        "  content: question",
        "assistant 2>1:",
        "  content: answer",
        "  stop: false",
    ] to be make!(session "explicit false stop flag": [
        make!(message user 1, content: [make!(text "question")]),
        make!(message assistant 2>1, content: [make!(text "answer")]),
    ]));
    read_case!([
        "name: stopped assistant",
        "user 1:",
        "  content: question",
        "assistant 2>1:",
        "  content: partial",
        "  stop: true",
    ] to be make!(session "stopped assistant": [
        make!(message user 1, content: [make!(text "question")]),
        make!(message assistant 2>1, content: [make!(text "partial")], stop),
    ]));

    // messages don't need to be in order
    read_case!([
        "name: sparse session",
        "workspace: /tmp/some-workspace",
        "metadata:",
        "  create-time: 2026-01-01",
        "  tags: [a, b]",
        "assistant 4>3:",
        "  content: answer",
        "user 3:",
        "  content: question",
    ] to be make_session("sparse session", Some("/tmp/some-workspace"), vec![
        make!(message user 3, content: [make!(text "question")]),
        make!(message assistant 4>3, content: [make!(text "answer")]),
    ]));
}

#[test]
fn test_read_advanced() {

    // thinking
    read_case!([
        "name: thinking",
        "user 1:",
        "  content: think",
        "assistant 2>1:",
        "  content:",
        "  - kind: think",
        "    value: reasoning without signature",
        "  - kind: think",
        "    value: |-",
        "      line 1",
        "      line 2",
        "    signature: sig-2",
        "  - kind: text",
        "    name: answer",
        "    value: final",
    ] to be make!(session "thinking": [
        make!(message user 1, content: [make!(text "think")]),
        make!(message assistant 2>1, content: [
            make!(thinking "reasoning without signature"),
            make!(thinking "line 1\nline 2" sig "sig-2"),
            make!(text "final" with name "answer"),
        ]),
    ]));

    // attachment
    read_case!([
        "name: attachments",
        "user 1:",
        "  content:",
        "  - kind: image",
        "    path: test.jpg",
        "  - kind: document",
        "    url: https://example.com/doc.pdf",
        "  - kind: image",
        "    id: file-id-1",
        "    url: https://example.com/image.png",
        "    path: fallback.png",
        "  - kind: document",
        "    id: file-id-2",
    ] to be make!(session "attachments": [
        make!(message user 1, content: [
            make!(image id: None, url: None, path: Some("test.jpg")),
            make!(document id: None, url: Some("https://example.com/doc.pdf"), path: None),
            make!(image id: Some("file-id-1"), url: Some("https://example.com/image.png"), path: Some("fallback.png")),
            make!(document id: Some("file-id-2"), url: None, path: None),
        ]),
    ]));

    // tool use and result
    read_case!([
        "name: tools",
        "user 1:",
        "  content: inspect",
        "assistant 2>1:",
        "  content:",
        "  - kind: tool-use",
        "    id: call-1",
        "    name: read-file",
        "    input: '{\"path\":\"src/main.rs\",\"limit\":10,\"nested\":{\"ok\":true}}'",
        "  - kind: tool-use",
        "    id: call-2",
        "    name: write-file",
        "    input: '{}'",
        "user 3>2:",
        "  content:",
        "  - kind: tool-result",
        "    id: call-1",
        "    value: file content",
        "    metadata:",
        "      create-time: 1",
        "      anything: [1, 2]",
        "  - kind: tool-result",
        "    id: call-2",
        "    value: |-",
        "      written",
        "      successfully",
    ] to be make!(session "tools": [
        make!(message user 1, content: [make!(text "inspect")]),
        make!(message assistant 2>1, content: [
            make!(use "call-1": "read-file"(json!({ "path": "src/main.rs", "limit": 10, "nested": { "ok": true } }))),
            make!(use "call-2": "write-file"(json!({}))),
        ]),
        make!(message user 3>2, content: [
            make!(result "call-1": "file content"),
            make!(result "call-2": "written\nsuccessfully"),
        ]),
    ]));

    // tool use input with yaml syntax
    read_case!([
        "name: tools",
        "user 1:",
        "  content: inspect",
        "assistant 2>1:",
        "  content:",
        "  - kind: tool-use",
        "    id: call-1",
        "    name: read-file",
        "    input: {path: src/main.rs, limit: 10, nested: {ok: true}}",
        "  - kind: tool-use",
        "    id: call-2",
        "    name: write-file",
        "    input: {}",
    ] to be make!(session "tools": [
        make!(message user 1, content: [make!(text "inspect")]),
        make!(message assistant 2>1, content: [
            make!(use "call-1": "read-file"(json!({ "path": "src/main.rs", "limit": 10, "nested": { "ok": true } }))),
            make!(use "call-2": "write-file"(json!({}))),
        ]),
    ]));

    // system message ids
    read_case!([
        "name: system ids",
        "system 1:",
        "  content: sys 1",
        "system 2:",
        "  content: sys 2",
        "user 3:",
        "  system: 1",
        "  content: hello",
        "user 4:",
        "  system: [1, 2]",
        "  content: hello",
    ] to be make!(session "system ids": [
        make!(message system 1, content: [make!(text "sys 1")]),
        make!(message system 2, content: [make!(text "sys 2")]),
        make!(message user 3, content: [make!(text "hello")], system: [1]),
        make!(message user 4, content: [make!(text "hello")], system: [1, 2]),
    ]));

    // tool-result content
    // oh you need very long tool-use setup to test tool-result parse result
    read_case!([
        "name: tool result content",
        "user 1:",
        "  content: start",
        "assistant 2>1:",
        "  content:",
        "  - kind: tool-use",
        "    id: call-1",
        "    name: read-file",
        "    input: '{}'",
        "  - kind: tool-use",
        "    id: call-2",
        "    name: view-image",
        "    input: '{}'",
        "  - kind: tool-use",
        "    id: call-3",
        "    name: search-tools",
        "    input: '{}'",
        "  - kind: tool-use",
        "    id: call-4",
        "    name: plain-tool",
        "    input: '{}'",
        "user 3>2:",
        "  content:",
        "  - kind: tool-result",
        "    id: call-1",
        "    content: plain text result",
        "  - kind: tool-result",
        "    id: call-2",
        "    content:",
        "    - kind: text",
        "      value: image description",
        "    - kind: image",
        "      id: file-id-1",
        "      url: https://example.com/image.png",
        "      path: fallback.png",
        "  - kind: tool-result",
        "    id: call-3",
        "    content:",
        "    - kind: tool-ref",
        "      name: read-file",
        "    - kind: tool-ref",
        "      name: write-file",
        "  - kind: tool-result",
        "    id: call-4",
        "    content:",
        "    - kind: text",
        "      value: text block result",
    ] to be make!(session "tool result content": [
        make!(message user 1, content: [make!(text "start")]),
        make!(message assistant 2>1, content: [
            make!(use "call-1": "read-file"),
            make!(use "call-2": "view-image"),
            make!(use "call-3": "search-tools"),
            make!(use "call-4": "plain-tool"),
        ]),
        make!(message user 3>2, content: [
            make!(result "call-1": [make!(result_text "plain text result")]),
            make!(result "call-2": [
                make!(result_text "image description"),
                make!(result_image
                    id: Some("file-id-1"),
                    url: Some("https://example.com/image.png"),
                    path: Some("fallback.png")
                ),
            ]),
            make!(result "call-3": [
                make!(tool-ref "read-file"),
                make!(tool-ref "write-file"),
            ]),
            make!(result "call-4": [make!(result_text "text block result")]),
        ]),
    ]));

    // tool-add
    read_case!([
        "name: tool addition",
        "system 1:",
        "  content:",
        "  - kind: text",
        "    value: system prompt",
        "  - kind: tool-add",
        "    name: read-file",
        "user 2:",
        "  content: start",
        "assistant 3>2:",
        "  content: answer",
        "user 4>3:",
        "  system: 1",
        "  content: hello",
    ] to be make!(session "tool addition": [
        make!(message system 1, content: [
            make!(text "system prompt"),
            make!(tool-add "read-file"),
        ]),
        make!(message user 2, content: [make!(text "start")]),
        make!(message assistant 3>2, content: [make!(text "answer")]),
        make!(message user 4>3, content: [make!(text "hello")], system: [1]),
    ]));
}

#[test]
fn test_read_request_config() {

    // basic all value provided
    read_case!([
        "name: request config",
        "user 1:",
        "  content:",
        "  - kind: text",
        "    name: note",
        "    value: hello",
        "  - kind: image",
        "    path: test.jpg",
        "  request:",
        "    model: deepseek-flash",
        "    thinking: high",
        "    tools: [read, write]",
        "    title-suggestion: true",
    ] to be make!(session "request config": [
        make!(message user 1, content: [
            make!(text "hello" with name "note"),
            make!(image id: None, url: None, path: Some("test.jpg")),
        ], request: make!(request
            model: Some("deepseek-flash"),
            thinking: high,
            tools: Some(vec!["read", "write"]),
            lazy-tools: None,
            title-suggestion: true,
        )),
    ]));

    // some values omitted
    read_case!([
        "name: request model",
        "user 1:",
        "  content: hi",
        "  request:",
        "    model: deepseek-flash",
    ] to be make!(session "request model": [
        make!(message user 1, content: [
            make!(text "hi"),
        ], request: make!(request
            model: Some("deepseek-flash"),
            thinking: none,
            tools: None,
            lazy-tools: None,
            title-suggestion: false,
        )),
    ]));

    // thinking switches
    read_case!([
        "name: request thinking off",
        "user 1:",
        "  content: hi",
        "  request:",
        "    thinking: false",
        "    title-suggestion: false",
    ] to be make!(session "request thinking off": [
        make!(message user 1, content: [
            make!(text "hi"),
        ], request: make!(request
            model: None,
            thinking: false,
            tools: None,
            lazy-tools: None,
            title-suggestion: false,
        )),
    ]));
    read_case!([
        "name: request thinking on",
        "user 1:",
        "  content: hi",
        "  request:",
        "    thinking: true",
        "    title-suggestion: true",
    ] to be make!(session "request thinking on": [
        make!(message user 1, content: [
            make!(text "hi"),
        ], request: make!(request
            model: None,
            thinking: true,
            tools: None,
            lazy-tools: None,
            title-suggestion: true,
        )),
    ]));
    read_case!([
        "name: request thinking max",
        "user 1:",
        "  content: hi",
        "  request:",
        "    thinking: max",
        "    tools: []",
    ] to be make!(session "request thinking max": [
        make!(message user 1, content: [
            make!(text "hi"),
        ], request: make!(request
            model: None,
            thinking: max,
            tools: Some(vec![]),
            lazy-tools: None,
            title-suggestion: false,
        )),
    ]));

    // lazy
    read_case!([
        "name: request thinking max",
        "user 1:",
        "  content: hi",
        "  request:",
        "    thinking: max",
        "    tools: [read, shell]",
        "    lazy-tools: [write, edit]",
    ] to be make!(session "request thinking max": [
        make!(message user 1, content: [
            make!(text "hi"),
        ], request: make!(request
            model: None,
            thinking: max,
            tools: Some(vec!["read", "shell"]),
            lazy-tools: Some(vec!["write", "edit"]),
            title-suggestion: false,
        )),
    ]));

    // empty request config object
    read_case!([
        "name: request empty",
        "user 1:",
        "  content: hi",
        "  request: {}",
    ] to be make!(session "request empty": [
        make!(message user 1, content: [
            make!(text "hi"),
        ], request: make!(request
            model: None,
            thinking: none,
            tools: None,
            lazy-tools: None,
            title-suggestion: false,
        )),
    ]));
}

#[test]
fn test_read_whitespace_side_load() {
    read_case!([
        "name: whitespace text",
        "user 1:",
        "  content:",
        "  - kind: text",
        "    value: |-",
        "      hello",
        "      world",
        "    whitespace: '[[0,\"  \"],[1,\"\\t\"]]'",
    ] to be make!(session "whitespace text": [
        make!(message user 1, content: [make!(text "hello  \nworld\t")]),
    ]));

    read_case!([
        "name: whitespace think",
        "user 1:",
        "  content: hi",
        "assistant 2>1:",
        "  content:",
        "  - kind: think",
        "    value: reasoning",
        "    whitespace: '[[0,\"\\n\\n\"]]'",
    ] to be make!(session "whitespace think": [
        make!(message user 1, content: [make!(text "hi")]),
        make!(message assistant 2>1, content: [make!(thinking "reasoning\n\n")]),
    ]));

    read_case!([
        "name: whitespace crlf",
        "user 1:",
        "  content:",
        "  - kind: text",
        "    value: |-",
        "      alpha",
        "      beta",
        "    whitespace: '[[0,\"\\r\"],[1,\"\\r\\n\"]]'",
    ] to be make!(session "whitespace crlf": [
        make!(message user 1, content: [make!(text "alpha\r\nbeta\r\n")]),
    ]));

    read_case!([
        "name: whitespace tool result content",
        "user 1:",
        "  content: start",
        "assistant 2>1:",
        "  content:",
        "  - kind: tool-use",
        "    id: call-1",
        "    name: read-file",
        "    input: '{}'",
        "user 3>2:",
        "  content:",
        "  - kind: tool-result",
        "    id: call-1",
        "    content: hello",
        "    whitespace: '[[0,\"  \"]]'",
    ] to be make!(session "whitespace tool result content": [
        make!(message user 1, content: [make!(text "start")]),
        make!(message assistant 2>1, content: [make!(use "call-1": "read-file")]),
        make!(message user 3>2, content: [
            make!(result "call-1": [make!(result_text "hello  ")]),
        ]),
    ]));
    read_case!([
        "name: whitespace tool result content",
        "user 1:",
        "  content: start",
        "assistant 2>1:",
        "  content:",
        "  - kind: tool-use",
        "    id: call-1",
        "    name: read-file",
        "    input: '{}'",
        "user 3>2:",
        "  content:",
        "  - kind: tool-result",
        "    id: call-1",
        "    content:",
        "    - kind: text",
        "      value: |-",
        "        hello",
        "      whitespace: '[[0,\"  \"]]'",
    ] to be make!(session "whitespace tool result content": [
        make!(message user 1, content: [make!(text "start")]),
        make!(message assistant 2>1, content: [make!(use "call-1": "read-file")]),
        make!(message user 3>2, content: [
            make!(result "call-1": [make!(result_text "hello  ")]),
        ]),
    ]));

    // compatible
    read_case!([
        "name: whitespace tool result content",
        "user 1:",
        "  content: start",
        "assistant 2>1:",
        "  content:",
        "  - kind: tool-use",
        "    id: call-1",
        "    name: read-file",
        "    input: '{}'",
        "user 3>2:",
        "  content:",
        "  - kind: tool-result",
        "    id: call-1",
        "    value: hello",
        "    whitespace: '[[0,\"  \"]]'",
    ] to be make!(session "whitespace tool result content": [
        make!(message user 1, content: [make!(text "start")]),
        make!(message assistant 2>1, content: [make!(use "call-1": "read-file")]),
        make!(message user 3>2, content: [
            make!(result "call-1": [make!(result_text "hello  ")]),
        ]),
    ]));
}

#[test]
fn test_read_error_session_level() {

    read_case!([
        "user 1:",
        "  content: hello",
    ] to error "missing field `name`");

    read_case!([
        "name: [not a string]",
        "user 1:",
        "  content: hi",
    ] to error "name: invalid type: sequence, expected a string at ...");

    read_case!([
        "name: bad workspace",
        "workspace: [not, a, string]",
        "user 1:",
        "  content: hi",
    ] to error "workspace: invalid type: sequence, expected path string at ...");

    read_case!([
        "name: no messages",
    ] to error "missing system, user or assistant message");

    read_case!([
        "name: unknown field",
        "unknown: value",
        "user 1:",
        "  content: hi",
    ] to error "unknown field `unknown`, expected one of `name`, `workspace`, `metadata`, `system`, `user`, `assistant`");

    read_case!([
        "name: unknown field",
        "unknown 1:",
        "  content: hi",
    ] to error "unknown field `unknown 1`, expected one of `name`, `workspace`, `metadata`, `system`, `user`, `assistant`");
}

#[test]
fn test_read_error_message_key() {

    read_case!([
        "name: invalid message id",
        "user abc:",
        "  content: hi",
    ] to error "invalid message id, expected positive integer");
    read_case!([
        "name: invalid message id",
        "user 0:",
        "  content: hi",
    ] to error "invalid message id 0, expected positive value");
    read_case!([
        "name: invalid message id",
        "user -1:",
        "  content: hi",
    ] to error "invalid message id, expected positive integer");

    read_case!([
        "name: invalid parent message id",
        "assistant 2>abc:",
        "  content: hi",
    ] to error "invalid parent message id, expected positive integer");
    read_case!([
        "name: invalid parent message id",
        "user 1>0:",
        "  content: hi",
    ] to error "invalid parent message id 0, expected positive value");
    read_case!([
        "name: invalid parent message id",
        "assistant 1>2>3:",
        "  content: hi",
    ] to error "invalid parent message id, expected positive integer");
    read_case!([
        "name: invalid parent message id",
        "user 1>-1:",
        "  content: hi",
    ] to error "invalid parent message id, expected positive integer");
    read_case!([
        "name: invalid parent message id",
        "user 1>:",
        "  content: hi",
    ] to error "invalid parent message id, expected positive integer");

    read_case!([
        "name: system message parent id",
        "system 1>2:",
        "  content: hi",
    ] to error "system message can not have parent id");
    read_case!([
        "name: assistant message parent id",
        "assistant 1:",
        "  content: hi",
    ] to error "assistant message must have parent id");

    read_case!([
        "name: parent id same as itself",
        "user 1>1:",
        "  content: hi",
    ] to error "invalid value: string \"user 1>1\", expected parent id not same as message id");
}

#[test]
fn test_read_error_message_level() {

    read_case!([
        "name: missing content",
        "user 1:",
    ] to error "user 1: missing field `content` at ...");

    read_case!([
        "name: unknown field",
        "user 1:",
        "  foo: bar",
        "  content: hi",
    ] to error "user 1: unknown field `foo`, expected one of `content`, `system`, `request`, `metadata`, `stop` at ...");

    read_case!([
        "name: invalid system message id",
        "user 1:",
        "  content: hi",
        "  system: [1, 0]",
    ] to error "user 1: contains invalid system id at ...");
    read_case!([
        "name: invalid system message id",
        "user 1:",
        "  content: hi",
        "  system: not-a-list",
    ] to error "user 1.system: invalid type: string \"not-a-list\", expected system message ids at ...");

    read_case!([
        "name: message properties based on role",
        "system 1:",
        "  content: hi",
        "  request: {}",
    ] to error "system 1: unknown field `request`, expected `content` or `metadata` at ...");
    read_case!([
        "name: message properties based on role",
        "system 1:",
        "  content: hi",
        "  stop: true",
    ] to error "system 1: unknown field `stop`, expected `content` or `metadata` at ...");
    read_case!([
        "name: invalid stop flag type",
        "user 1:",
        "  content: hi",
        "  stop: not-a-bool",
    ] to error "user 1.stop: invalid type: string \"not-a-bool\", expected a boolean at ...");
    read_case!([
        "name: message properties based on role",
        "user 1:",
        "  content: hi",
        "assistant 2>1:",
        "  content: hi",
        "  request: {}",
    ] to error "assistant 2>1: unknown field `request`, expected one of `content`, `metadata`, `stop` at ...");
    read_case!([
        "name: message properties based on role",
        "user 1:",
        "  content: hi",
        "assistant 2>1:",
        "  content: hi",
        "  system: [1]",
    ] to error "assistant 2>1: unknown field `system`, expected one of `content`, `metadata`, `stop` at ...");
}

#[test]
fn test_read_error_content_level() {

    read_case!([
        "name: content block kind",
        "user 1:",
        "  content:",
        "  - value: hi",
    ] to error "user 1.content[0]: unknown field `value`, expected `kind before other fields` at ...");
    read_case!([
        "name: content block kind",
        "user 1:",
        "  content:",
        "  - {}",
    ] to error "user 1.content[0]: missing field `kind` at ...");
    read_case!([
        "name: content block kind",
        "user 1:",
        "  content:",
        "  - kind: unknown",
    ] to error "user 1.content[0]: unknown variant `unknown`, expected one of `text`, `image`, `document`, `tool-result` at ...");

    read_case!([
        "name: content block kind based on role",
        "system 1:",
        "  content:",
        "  - kind: image",
        "    path: test.jpg",
    ] to error "system 1.content[0]: unknown variant `image`, expected `text` or `tool-add` at ...");
    read_case!([
        "name: content block kind based on role",
        "user 1:",
        "  content:",
        "  - kind: think",
        "    value: reasoning",
    ] to error "user 1.content[0]: unknown variant `think`, expected one of `text`, `image`, `document`, `tool-result` at ...");
    read_case!([
        "name: content block kind based on role",
        "user 1:",
        "  content:",
        "  - kind: tool-use",
        "    id: call-1",
        "    name: read-file",
        "    input: '{}'",
    ] to error "user 1.content[0]: unknown variant `tool-use`, expected one of `text`, `image`, `document`, `tool-result` at ...");
    read_case!([
        "name: content block kind based on role",
        "user 1:",
        "  content: hi",
        "assistant 2>1:",
        "  content:",
        "  - kind: image",
        "    path: test.jpg",
    ] to error "assistant 2>1.content[0]: unknown variant `image`, expected one of `text`, `think`, `tool-use` at ...");
    read_case!([
        "name: content block kind based on role",
        "user 1:",
        "  content: hi",
        "assistant 2>1:",
        "  content:",
        "  - kind: tool-result",
        "    id: call-1",
        "    value: result",
    ] to error "assistant 2>1.content[0]: unknown variant `tool-result`, expected one of `text`, `think`, `tool-use` at ...");

    read_case!([
        "name: content properties",
        "user 1:",
        "  content:",
        "  - kind: text",
        "    name: note",
    ] to error "user 1.content[0]: missing field `value` at ...");
    read_case!([
        "name: content properties",
        "user 1:",
        "  content:",
        "  - kind: text",
        "    value: hi",
        "    signature: x",
    ] to error "user 1.content[0]: unknown field `signature`, expected one of `name`, `value`, `whitespace` at ...");
    read_case!([
        "name: content properties",
        "user 1:",
        "  content: hi",
        "assistant 2>1:",
        "  content:",
        "  - kind: think",
        "    name: note",
        "    value: reasoning",
    ] to error "assistant 2>1.content[0]: unknown field `name`, expected one of `value`, `signature`, `whitespace` at ...");

    read_case!([
        "name: attachment content properties",
        "user 1:",
        "  content:",
        "  - kind: image",
        "    path: test.jpg",
        "    name: nope",
    ] to error "user 1.content[0]: unknown field `name`, expected one of `id`, `url`, `path` at ...");
    read_case!([
        "name: attachment content properties",
        "user 1:",
        "  content:",
        "  - kind: image",
        "    id: [not, a, string]",
    ] to error "user 1.content[0].id: invalid type: sequence, expected a string at ...");
    read_case!([
        "name: attachment content require at least one of",
        "user 1:",
        "  content:",
        "  - kind: image",
    ] to error "user 1.content[0]: image content require at least one of id, url or path at ...");
    read_case!([
        "name: attachment content require at least one of",
        "user 1:",
        "  content:",
        "  - kind: document",
    ] to error "user 1.content[0]: document content require at least one of id, url or path at ...");

    read_case!([
        "name: tool use content properties",
        "user 1:",
        "  content: hi",
        "assistant 2>1:",
        "  content:",
        "  - kind: tool-use",
        "    name: read-file",
        "    input: '{}'",
    ] to error "assistant 2>1.content[0]: missing field `id` at ...");
    read_case!([
        "name: tool use content properties",
        "user 1:",
        "  content: hi",
        "assistant 2>1:",
        "  content:",
        "  - kind: tool-use",
        "    id: call-1",
        "    input: '{}'",
    ] to error "assistant 2>1.content[0]: missing field `name` at ...");
    read_case!([
        "name: tool use content properties",
        "user 1:",
        "  content: hi",
        "assistant 2>1:",
        "  content:",
        "  - kind: tool-use",
        "    id: call-1",
        "    name: read-file",
    ] to error "assistant 2>1.content[0]: missing field `input` at ...");
    read_case!([
        "name: tool use content properties",
        "user 1:",
        "  content: hi",
        "assistant 2>1:",
        "  content:",
        "  - kind: tool-use",
        "    id: call-1",
        "    name: read-file",
        "    input: '{}'",
        "    value: extra",
    ] to error "assistant 2>1.content[0]: unknown field `value`, expected one of `id`, `name`, `input` at ...");
    read_case!([
        "name: duplicate tool use ids",
        "user 1:",
        "  content: hi",
        "assistant 2>1:",
        "  content:",
        "  - kind: tool-use",
        "    id: call-1",
        "    name: read-file",
        "    input: '{}'",
        "  - kind: tool-use",
        "    id: call-1",
        "    name: read-file",
        "    input: '{}'",
    ] to error "assistant 2>1: duplicate tool ids in single message at ...");

    read_case!([
        "name: tool use invalid json",
        "user 1:",
        "  content: hi",
        "assistant 2>1:",
        "  content:",
        "  - kind: tool-use",
        "    id: call-1",
        "    name: read-file",
        "    input: 'not json'",
    ] to error "assistant 2>1.content[0].input: invalid json value \"not json\", error: expected ident at line 1 column 2 at ...");

    read_case!([
        "name: tool addition properties",
        "system 1:",
        "  content:",
        "  - kind: tool-add",
    ] to error "system 1.content[0]: missing field `name` at ...");
    read_case!([
        "name: tool addition properties",
        "system 1:",
        "  content:",
        "  - kind: tool-add",
        "    name: read-file",
        "    value: extra",
    ] to error "system 1.content[0]: unknown field `value`, expected `name` at ...");

    // tool-add is only allowed in system message and requires name
    read_case!([
        "name: tool addition role",
        "user 1:",
        "  content:",
        "  - kind: tool-add",
        "    name: read-file",
    ] to error "user 1.content[0]: unknown variant `tool-add`, expected one of `text`, `image`, `document`, `tool-result` at ...");

    read_case!([
        "name: tool addition role",
        "user 1:",
        "  content: hi",
        "assistant 2>1:",
        "  content:",
        "  - kind: tool-add",
        "    name: read-file",
    ] to error "assistant 2>1.content[0]: unknown variant `tool-add`, expected one of `text`, `think`, `tool-use` at ...");
}

#[test]
fn test_read_error_tool_result() {

    read_case!([
        "name: tool result content properties",
        "user 1:",
        "  content:",
        "  - kind: tool-result",
        "    content: result",
    ] to error "user 1.content[0]: missing field `id` at ...");
    read_case!([
        "name: tool result content properties",
        "user 1:",
        "  content:",
        "  - kind: tool-result",
        "    id: call-1",
    ] to error "user 1.content[0]: missing field `content` at ...");

    read_case!([
        "name: tool result content properties",
        "user 1:",
        "  content:",
        "  - kind: tool-result",
        "    id: call-1",
        "    content: result",
        "    name: nope",
    ] to error "user 1.content[0]: unknown field `name`, expected one of `id`, `content`, `whitespace`, `metadata` at ...");

    read_case!([
        "name: duplicate tool result ids",
        "user 1:",
        "  content:",
        "  - kind: tool-result",
        "    id: call-1",
        "    content: result",
        "  - kind: tool-result",
        "    id: call-1",
        "    content: result",
    ] to error "user 1: duplicate tool ids in single message at ...");

    // tool-result content block
    read_case!([
        "name: tool result content properties",
        "user 1:",
        "  content:",
        "  - kind: tool-result",
        "    id: call-1",
        "    value: result",
        "    content: result",
    ] to error "user 1.content[0]: tool-result cannot have both value and content at ...");
    read_case!([
        "name: tool result content properties",
        "user 1:",
        "  content:",
        "  - kind: tool-result",
        "    id: call-1",
        "    content: []",
    ] to error "user 1.content[0].content: tool result content sequence cannot be empty at ...");
    read_case!([
        "name: tool result content properties",
        "user 1:",
        "  content:",
        "  - kind: tool-result",
        "    id: call-1",
        "    content:",
        "    - kind: unknown",
    ] to error "user 1.content[0].content[0]: unknown variant `unknown`, expected one of `text`, `image`, `tool-ref` at ...");
    read_case!([
        "name: tool result content properties",
        "user 1:",
        "  content:",
        "  - kind: tool-result",
        "    id: call-1",
        "    content:",
        "    - kind: text",
    ] to error "user 1.content[0].content[0]: missing field `value` at ...");
    read_case!([
        "name: tool result content properties",
        "user 1:",
        "  content:",
        "  - kind: tool-result",
        "    id: call-1",
        "    content:",
        "    - kind: text",
        "      value: hi",
        "      name: nope",
    ] to error "user 1.content[0].content[0]: unknown field `name`, expected `value` or `whitespace` at ...");
    read_case!([
        "name: tool result content properties",
        "user 1:",
        "  content:",
        "  - kind: tool-result",
        "    id: call-1",
        "    content:",
        "    - kind: image",
    ] to error "user 1.content[0].content[0]: image content require at least one of id, url or path at ...");
    read_case!([
        "name: tool result content properties",
        "user 1:",
        "  content:",
        "  - kind: tool-result",
        "    id: call-1",
        "    content:",
        "    - kind: tool-ref",
    ] to error "user 1.content[0].content[0]: missing field `name` at ...");
    read_case!([
        "name: tool result content properties",
        "user 1:",
        "  content:",
        "  - kind: tool-result",
        "    id: call-1",
        "    content:",
        "    - kind: text",
        "      value: result",
        "    whitespace: '[[0,\" \"]]'",
    ] to error "user 1.content[0]: tool-result whitespace cannot be used with content blocks at ...");
}

#[test]
fn test_read_error_whitespace() {

    read_case!([
        "name: whitespace errors",
        "user 1:",
        "  content:",
        "  - kind: text",
        "    value: \"hello  \"",
    ] to error "user 1.content[0]: unexpected trailing whitespace in text content at ...");

    read_case!([
        "name: whitespace errors",
        "user 1:",
        "  content:",
        "  - kind: text",
        "    value: \"a \\nb\"",
    ] to error "user 1.content[0]: unexpected intermediate trailing whitespace at byte position 1 at ...");

    read_case!([
        "name: whitespace errors",
        "user 1:",
        "  content:",
        "  - kind: text",
        "    value: hi",
        "    whitespace: 'not-json'",
    ] to error "user 1.content[0]: invalid json value \"not-json\", error: expected ident at line 1 column 2 at ...");

    read_case!([
        "name: whitespace errors",
        "user 1:",
        "  content:",
        "  - kind: text",
        "    value: hi",
        "    whitespace: '[[2,\"x\"]]'",
    ] to error "user 1.content[0]: failed to side unload: side map line numbers out of range: [2] at ...");

    read_case!([
        "name: whitespace errors",
        "user 1:",
        "  content:",
        "  - kind: text",
        "    value: hi",
        "    whitespace: '[[0,\" \"],[0,\"\\t\"]]'",
    ] to error "user 1.content[0]: failed to side unload: duplicate line number, how do you make that? at ...");
}

#[test]
fn test_read_error_request_config() {

    read_case!([
        "name: request config",
        "user 1:",
        "  content: hi",
        "  request: read",
    ] to error "user 1.request: invalid type: string \"read\", expected request config at ...");
    read_case!([
        "name: request config",
        "user 1:",
        "  content: hi",
        "  request:",
        "    unknown: true",
    ] to error "user 1.request: unknown field `unknown`, expected one of `model`, `thinking`, `tools`, `lazy-tools`, `title-suggestion` at ...");

    read_case!([
        "name: request config",
        "user 1:",
        "  content: hi",
        "  request:",
        "    thinking: medium",
    ] to error "user 1.request.thinking: invalid value: string \"medium\", expected true, false, low, high, max at ...");
    read_case!([
        "name: request config",
        "user 1:",
        "  content: hi",
        "  request:",
        "    thinking: 1",
    ] to error "user 1.request.thinking: invalid type: integer `1`, expected thinking mode at ...");
    read_case!([
        "name: request config",
        "user 1:",
        "  content: hi",
        "  request:",
        "    tools: read",
    ] to error "user 1.request.tools: invalid type: string \"read\", expected a sequence at ...");

    read_case!([
        "name: request config",
        "user 1:",
        "  content: hi",
        "  request:",
        "    tools: [read, shell]",
        "    lazy-tools: [read, again]",
    ] to error "user 1.request: tools and lazy-tools cannot have intersection: read at ...");
}

fn run_validation_case(messages: Vec<Message>, expect_sparse_message_ids: Vec<usize>, expect_errors: Vec<&str>) {
    let (actual_session, actual_errors) = super::parse::validate("original_value",
        super::parse::SessionDeserializeResult { name: String::new(), workspace: None, messages });
    assert_eq!(actual_session.messages.sparse_length(), expect_sparse_message_ids.len(),
        "sparse message length not same, {:?}", actual_session.messages);
    for (actual_message, expect_message_id) in actual_session.messages.0.iter().zip(expect_sparse_message_ids) {
        let actual_message_id = actual_message.as_ref().map(|m| m.id.get()).unwrap_or(0);
        assert_eq!(actual_message_id, expect_message_id);
    }
    assert_eq!(actual_errors.len(), expect_errors.len(), "errors length not same, {:?}", actual_errors);
    for (actual_error, expect_error) in actual_errors.iter().zip(expect_errors) {
        assert_eq!(actual_error, expect_error, "{:?}", actual_errors);
    }
}
macro_rules! validation_case {
    // use 0 to fill gaps in expected sparse message id list
    ([$($message:expr,)+] to be [$($id:literal),+] and ok) =>
        (run_validation_case(vec![$($message,)+], vec![$($id),+], Vec::new()));
    ([$($message:expr,)+] to be [$($id:literal),+] and [$($error:expr),+$(,)?]) =>
        (run_validation_case(vec![$($message,)+], vec![$($id),+], vec![$($error,)+]));
}

#[test]
fn test_validation_basic() {

    // convert messages to sparse error
    validation_case!([
        make!(message user 3, content: [make!(text "hello")]),
    ] to be [0, 0, 0, 3] and ok);

    // duplicate id
    validation_case!([
        make!(message user 1, content: [make!(text "first")]),
        make!(message user 1, content: [make!(text "second")]),
    ] to be [0, 1] and [
        "message[1]: duplicate message id",
    ]);

    // different role use same id space
    validation_case!([
        make!(message user 1, content: [make!(text "first")]),
        make!(message assistant 1>1, content: [make!(text "second")]),
    ] to be [0, 1] and [
        "message[1]: duplicate message id",
    ]);
    validation_case!([
        make!(message system 1, content: [make!(text "first")]),
        make!(message user 1, content: [make!(text "second")]),
    ] to be [0, 1] and [
        "message[1]: duplicate message id",
    ]);
    validation_case!([
        make!(message system 1, content: [make!(text "first")]),
        make!(message assistant 1>1, content: [make!(text "second")]),
    ] to be [0, 1] and [
        "message[1]: duplicate message id",
    ]);
}

#[test]
fn test_validation_parent_relationship() {

    // missing parent within sparse array
    validation_case!([
        make!(message user 2>1, content: [make!(text "hello")]),
    ] to be [0, 0, 2] and ["message[2]: parent-id 1 not found"]);
    // parent id outside sparse array
    validation_case!([
        make!(message user 1>5, content: [make!(text "hello")]),
    ] to be [0, 1] and ["message[1]: parent-id 5 not found"]);
    // traversing through an existing parent whose parent is outside sparse array
    validation_case!([
        make!(message user 1>2, content: [make!(text "hello")]),
        make!(message assistant 2>5, content: [make!(text "answer")]),
    ] to be [0, 1, 2] and ["message[2]: parent-id 5 not found"]);
    // parent cannot be system message
    validation_case!([
        make!(message system 1, content: [make!(text "system")]),
        make!(message user 2>1, content: [make!(text "hello")]),
    ] to be [0, 1, 2] and ["message[2]: parent message cannot be system message"]);
    // user parent user
    validation_case!([
        make!(message user 1, content: [make!(text "hello")]),
        make!(message user 2>1, content: [make!(text "hello again")]),
    ] to be [0, 1, 2] and ["message[2]: unexpected parent message role relationship, user>user"]);
    // assistant parent assistant
    validation_case!([
        make!(message user 1, content: [make!(text "hello")]),
        make!(message assistant 2>1, content: [make!(text "answer")]),
        make!(message assistant 3>2, content: [make!(text "answer again")]),
    ] to be [0, 1, 2, 3] and ["message[3]: unexpected parent message role relationship, assistant>assistant"]);

    // missing system message id
    validation_case!([
        make!(message user 1, content: [make!(text "x")], system: [2]),
    ] to be [0, 1] and ["message[1]: system message id 2 not found"]);
    validation_case!([
        make!(message user 2, content: [make!(text "x")], system: [1]),
    ] to be [0, 0, 2] and ["message[2]: system message id 1 not found"]);
    // invalid system message id
    validation_case!([
        make!(message user 1, content: [make!(text "x")], system: [1]),
    ] to be [0, 1] and ["message[1]: system message id 1 is not system message"]);
    validation_case!([
        make!(message user 1, content: [make!(text "x")], system: [2]),
        make!(message assistant 2>1, content: [make!(text "x")]),
    ] to be [0, 1, 2] and ["message[1]: system message id 2 is not system message"]);

    // root user message's system message cannot have tool-add
    validation_case!([
        make!(message system 1, content: [make!(text "any")]),
        make!(message system 2, content: [make!(tool-add "any")]),
        make!(message user 3, content: [make!(text "any")], system: [1, 2]),
    ] to be [0, 1, 2, 3] and ["message[3]: root user message's system message cannot have tool-add"]);

    // self loop, this have a deserialize error, so not care redundent validation error
    validation_case!([
        make!(message user 1>1, content: [make!(text "question")]),
    ] to be [0, 1] and [
        "message[1]: unexpected parent message role relationship, user>user",
        "message parent-id loop: 1>1",
    ]);

    // simple two message loop
    validation_case!([
        make!(message user 1>2, content: [make!(text "question")]),
        make!(message assistant 2>1, content: [make!(text "answer")]),
    ] to be [0, 1, 2] and [
        "message parent-id loop: 1>2>1",
    ]);

    // longer loop, reported once with the order encountered from the first id
    validation_case!([
        make!(message user 1>4, content: [make!(text "question")]),
        make!(message assistant 2>1, content: [make!(text "answer")]),
        make!(message user 3>2, content: [make!(text "question")]),
        make!(message assistant 4>3, content: [make!(text "answer")]),
    ] to be [0, 1, 2, 3, 4] and [
        "message parent-id loop: 1>4>3>2>1",
    ]);
    // loop with a tail entering it, still only reported once
    validation_case!([
        make!(message user 1>3, content: [make!(text "tail")]),
        make!(message user 2>3, content: [make!(text "question")]),
        make!(message assistant 3>2, content: [make!(text "answer")]),
    ] to be [0, 1, 2, 3] and [
        "message parent-id loop: 3>2>3",
    ]);

    // multiple loops
    validation_case!([
        make!(message user 1>2, content: [make!(text "question")]),
        make!(message assistant 2>1, content: [make!(text "answer")]),
        make!(message user 3>4, content: [make!(text "question")]),
        make!(message assistant 4>3, content: [make!(text "answer")]),
    ] to be [0, 1, 2, 3, 4] and [
        "message parent-id loop: 1>2>1",
        "message parent-id loop: 3>4>3",
    ]);
}

#[test]
fn test_validation_stop_flag() {

    // leaf messages can be stopped
    validation_case!([
        make!(message user 1, content: [make!(text "hello")], stop),
    ] to be [0, 1] and ok);
    validation_case!([
        make!(message user 1, content: [make!(text "hello")]),
        make!(message assistant 2>1, content: [make!(text "answer")], stop),
    ] to be [0, 1, 2] and ok);

    // root non-leaf user message cannot be stopped
    validation_case!([
        make!(message user 1, content: [make!(text "hello")], stop),
        make!(message assistant 2>1, content: [make!(text "answer")]),
    ] to be [0, 1, 2] and [
        "message[1]: cannot set stop flag to non leaf message",
    ]);

    // non-leaf assistant message cannot be stopped
    validation_case!([
        make!(message user 1, content: [make!(text "hello")]),
        make!(message assistant 2>1, content: [make!(use "call-1": "read-file")], stop),
        make!(message user 3>2, content: [make!(result "call-1": "ok")]),
    ] to be [0, 1, 2, 3] and [
        "message[2]: cannot set stop flag to non leaf message",
    ]);
}

#[test]
fn test_validation_tool_use() {

    // tool result id not found when parent has no tool use
    validation_case!([
        make!(message user 1, content: [make!(text "start")]),
        make!(message assistant 2>1, content: [make!(text "plain answer")]),
        make!(message user 3>2, content: [
            make!(text "prefix"),
            make!(result "call-1": "result"),
        ]),
    ] to be [0, 1, 2, 3] and [
        "message[3].content[1]: tool result id call-1 not found in parent message tool use blocks",
    ]);

    // root user message with tool result has no parent tool use ids
    validation_case!([
        make!(message user 1, content: [make!(result "call-1": "result")]),
    ] to be [0, 1] and [
        "message[1].content[0]: tool result id call-1 not found in parent message tool use blocks",
    ]);

    // missing parent id outside sparse array is ignored for tool use lookup
    validation_case!([
        make!(message user 1>5, content: [make!(result "call-1": "result")]),
    ] to be [0, 1] and [
        "message[1]: parent-id 5 not found",
        "message[1].content[0]: tool result id call-1 not found in parent message tool use blocks",
    ]);

    // wrong tool result id leaves parent tool use id in remaining set
    validation_case!([
        make!(message user 1, content: [make!(text "start")]),
        make!(message assistant 2>1, content: [
            make!(use "call-1": "read-file"),
        ]),
        make!(message user 3>2, content: [make!(result "call-2": "result")]),
    ] to be [0, 1, 2, 3] and [
        "message[3].content[0]: tool result id call-2 not found in parent message tool use blocks",
    ]);

    // duplicate tool result id: first removes it, second is not found
    validation_case!([
        make!(message user 1, content: [make!(text "start")]),
        make!(message assistant 2>1, content: [
            make!(use "call-1": "read-file"),
        ]),
        make!(message user 3>2, content: [
            make!(result "call-1": "result"),
            make!(result "call-1": "result again"),
        ]),
    ] to be [0, 1, 2, 3] and [
        "message[3].content[1]: duplicate tool result id call-1",
        "message[3].content[1]: tool result id call-1 not found in parent message tool use blocks",
    ]);

    // leaf user message can have incomplete tool results
    validation_case!([
        make!(message user 1, content: [make!(text "start")]),
        make!(message assistant 2>1, content: [
            make!(use "call-1": "read-file"),
            make!(use "call-2": "write-file"),
        ]),
        make!(message user 3>2, content: [make!(result "call-1": "result")]),
    ] to be [0, 1, 2, 3] and ok);

    // non leaf user message must respond to all parent tool use ids
    validation_case!([
        make!(message user 1, content: [make!(text "start")]),
        make!(message assistant 2>1, content: [
            make!(use "call-1": "read-file"),
            make!(use "call-2": "write-file"),
        ]),
        make!(message user 3>2, content: [make!(result "call-1": "result")]),
        make!(message assistant 4>3, content: [make!(text "continue")]),
    ] to be [0, 1, 2, 3, 4] and [
        "message[3]: parent message tool use blocks not fully responded, remaining: call-2",
    ]);

    // non leaf user message with all tool results responded is valid
    validation_case!([
        make!(message user 1, content: [make!(text "start")]),
        make!(message assistant 2>1, content: [
            make!(use "call-1": "read-file"),
            make!(use "call-2": "write-file"),
        ]),
        make!(message user 3>2, content: [
            make!(result "call-2": "result"),
            make!(result "call-1": "result"),
        ]),
        make!(message assistant 4>3, content: [make!(text "done")]),
    ] to be [0, 1, 2, 3, 4] and ok);
}

#[track_caller]
fn assert_text_eq(actual: &str, expect_lines: &[&str]) {
    let expect = expect_lines.join("\n");
    if actual == expect { return; }
    // split instead of lines so trailing newline is visible as a trailing empty line
    let actual_lines = actual.split('\n').collect::<Vec<_>>();
    let expect_lines = expect.split('\n').collect::<Vec<_>>();
    let mut report = String::new();
    for index in 0..actual_lines.len().max(expect_lines.len()) {
        let actual_line = actual_lines.get(index).copied();
        let expect_line = expect_lines.get(index).copied();
        if actual_line != expect_line {
            writeln!(report, "line {}: actual {:?}, expect {:?}", index + 1, actual_line, expect_line).unwrap();
        }
    }
    panic!("text mismatch\nexpected:\n{}\n\n{}", expect, report);
}

macro_rules! write_case {
    ($message:expr, [$($expect:literal,)+]$(,)?) => {{
        let actual = $message.to_string().expect("failed to serialize message");
        assert_text_eq(&actual, &[$($expect,)+]);
    }};
}

#[test]
fn test_write() {

    write_case!(
        make!(message user 3>2, content: [
            make!(result "id-1": "result-1"),
            make!(result "id-2": "result-2"),
            make!(text "by the way..."),
        ]), [
            "user 3>2:",
            "  content:",
            "  - kind: tool-result",
            "    id: id-1",
            "    content: result-1",
            "  - kind: tool-result",
            "    id: id-2",
            "    content: result-2",
            "  - kind: text",
            "    value: by the way...",
            "",
        ],
    );

    let mut assistant_message = make!(message assistant 5>42, content: [
        make!(thinking "We need..." sig "signature"),
        make!(text "I've..."),
        make!(use "id-1": "tool-name"(json!({ "path": "file-name" }))),
        make!(use "id-2": "tool-name"(json!({ "path": "another-file-name" }))),
    ]);
    assistant_message.response_metadata = Some(ResponseMetadata {
        start_time: jiff::Timestamp::new(1798542447, 0).unwrap(),
        header_time: jiff::Timestamp::new(1798542448, 0).unwrap(),
        complete_time: jiff::Timestamp::new(1798542475, 0).unwrap(),
        status_code: 200,
        model: "deepseek-v4.1-pro".to_string(),
        stop_reason: "end_turn".to_string(),
        usage: "{\"tokens\":1000000000}".to_string(),
        additional: Vec::new(),
    });

    write_case!(
        assistant_message, [
            "assistant 5>42:",
            "  content:",
            "  - kind: think",
            "    value: We need...",
            "    signature: signature",
            "  - kind: text",
            "    value: I've...",
            "  - kind: tool-use",
            "    id: id-1",
            "    name: tool-name",
            "    input: '{\"path\":\"file-name\"}'",
            "  - kind: tool-use",
            "    id: id-2",
            "    name: tool-name",
            "    input: '{\"path\":\"another-file-name\"}'",
            "  metadata:",
            "    times: 2026-12-29T11:07:27Z, 1s, 27s",
            "    status-code: 200",
            "    model: deepseek-v4.1-pro",
            "    stop-reason: end_turn",
            "    usage: '{\"tokens\":1000000000}'",
            "",
        ],
    );

    let mut stopped_message = make!(message user 3>2, content: [make!(text "stopped")]);
    stopped_message.stop = true;
    write_case!(
        stopped_message, [
            "user 3>2:",
            "  content:",
            "  - kind: text",
            "    value: stopped",
            "  stop: true",
            "",
        ],
    );

    write_case!(
        make!(message system 1, content: [
            make!(text "system prompt"),
            make!(tool-add "read-file"),
        ]), [
            "system 1:",
            "  content:",
            "  - kind: text",
            "    value: system prompt",
            "  - kind: tool-add",
            "    name: read-file",
            "",
        ],
    );

    write_case!(
        make!(message user 4>3, content: [
            make!(result "call-1": [
                make!(result_text "image description"),
                make!(result_image id: Some("file-id-1"), url: None, path: Some("test.jpg")),
            ]),
            make!(result "call-2": [make!(tool-ref "read-file"), make!(tool-ref "write-file")]),
            make!(result "call-3": "plain"),
        ]), [
            "user 4>3:",
            "  content:",
            "  - kind: tool-result",
            "    id: call-1",
            "    content:",
            "    - kind: text",
            "      value: image description",
            "    - kind: image",
            "      id: file-id-1",
            "      path: test.jpg",
            "  - kind: tool-result",
            "    id: call-2",
            "    content:",
            "    - kind: tool-ref",
            "      name: read-file",
            "    - kind: tool-ref",
            "      name: write-file",
            "  - kind: tool-result",
            "    id: call-3",
            "    content: plain",
            "",
        ],
    );
}
