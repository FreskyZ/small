use crate::session::tests::make;
use crate::session::{ToolResult, ToolUse};
use super::*;

#[test]
fn test_get_thread() {

    macro_rules! case {
        ([$($message:expr,)+] to be [$($id:literal),+]) => {{
            case!(@resolve [$($message,)+] None, None, to be [$($id),+]);
        }};
        ([$($message:expr,)+] message $indicate:literal to be [$($id:literal),+]) => {{
            case!(@resolve [$($message,)+] Some($indicate), None, to be [$($id),+]);
        }};
        ([$($message:expr,)+] fork $fork:literal to be [$($id:literal),+]) => {{
            case!(@resolve [$($message,)+] None, Some($fork), to be [$($id),+]);
        }};
        ([$($message:expr,)+] to error $error:literal) => {{
            case!(@reject [$($message,)+] None, None, to error $error);
        }};
        ([$($message:expr,)+] message $indicate:literal to error $error:literal) => {{
            case!(@reject [$($message,)+] Some($indicate), None, to error $error);
        }};
        ([$($message:expr,)+] fork $fork:literal to error $error:literal) => {{
            case!(@reject [$($message,)+] None, Some($fork), to error $error);
        }};
        (@resolve [$($message:expr,)+] $indicate:expr, $fork:expr, to be [$($id:literal),+]) => {{
            let session = make!(session "name": [$($message,)+]);
            let expect = get_thread(&session.messages, $indicate, $fork)
                .unwrap_or_else(|error| panic!("unexpected error: {:#}", error));
            let actual = vec![$(make!(id $id)),+];
            assert_eq!(expect, actual);
        }};
        (@reject [$($message:expr,)+] $indicate:expr, $fork:expr, to error $error:literal) => {{
            let session = make!(session "name": [$($message,)+]);
            let error = get_thread(&session.messages, $indicate, $fork)
                .expect_err("expected error").to_string();
            assert_eq!(error, $error);
        }};
    }

    // single incomplete user message
    case!([
        make!(message user 1, content: [make!(text "1")]),
    ] to be [1]);

    // user -> assistant complete thread, fork from user only selects path up to user
    case!([
        make!(message user 1, content: [make!(text "1")]),
        make!(message assistant 2>1, content: [make!(text "2")]),
    ] fork 1 to be [1]);

    // completed thread cannot be continued
    case!([
        make!(message user 1, content: [make!(text "1")]),
        make!(message assistant 2>1, content: [make!(text "2")]),
    ] to error "cannot determine which thread to run because all threads are completed");

    // completed thread cannot be selected by message id
    case!([
        make!(message user 1, content: [make!(text "1")]),
        make!(message assistant 2>1, content: [make!(text "2")]),
    ] message 1 to error "cannot determine which thread to run given thread indicator message id because all threads are completed");

    // completed assistant message cannot be forked
    case!([
        make!(message user 1, content: [make!(text "1")]),
        make!(message assistant 2>1, content: [make!(text "2")]),
    ] fork 2 to error "fork message must be user message or incomplete assistant message");

    // tool-use thread without tool result is incomplete
    case!([
        make!(message user 1, content: [make!(text "1")]),
        make!(message assistant 2>1, content: [make!(use "call-1": "read-file")]),
    ] to be [1, 2]);

    // incomplete assistant message can be forked with its ancestors
    case!([
        make!(message user 1, content: [make!(text "1")]),
        make!(message assistant 2>1, content: [make!(use "call-1": "read-file")]),
    ] fork 2 to be [1, 2]);

    // tool-result user message without following assistant is incomplete
    case!([
        make!(message user 1, content: [make!(text "1")]),
        make!(message assistant 2>1, content: [make!(use "call-1": "read-file")]),
        make!(message user 3>2, content: [make!(result "call-1": "ok")]),
    ] to be [1, 2, 3]);

    // fork tool-result user message ignores its children
    case!([
        make!(message user 1, content: [make!(text "1")]),
        make!(message assistant 2>1, content: [make!(use "call-1": "read-file")]),
        make!(message user 3>2, content: [make!(result "call-1": "ok")]),
        make!(message assistant 4>3, content: [make!(text "done")]),
    ] fork 3 to be [1, 2, 3]);

    // indicating message id walks down to its incomplete descendant
    case!([
        make!(message user 1, content: [make!(text "1")]),
        make!(message assistant 2>1, content: [make!(use "call-1": "read-file")]),
        make!(message user 3>2, content: [make!(result "call-1": "ok")]),
    ] message 2 to be [1, 2, 3]);

    // deep incomplete thread ending with tool-use assistant
    case!([
        make!(message user 1, content: [make!(text "1")]),
        make!(message assistant 2>1, content: [make!(use "call-1": "read-file")]),
        make!(message user 3>2, content: [make!(result "call-1": "ok")]),
        make!(message assistant 4>3, content: [make!(use "call-2": "write-file")]),
    ] to be [1, 2, 3, 4]);

    // fork nested incomplete assistant message
    case!([
        make!(message user 1, content: [make!(text "1")]),
        make!(message assistant 2>1, content: [make!(use "call-1": "read-file")]),
        make!(message user 3>2, content: [make!(result "call-1": "ok")]),
        make!(message assistant 4>3, content: [make!(use "call-2": "write-file")]),
    ] fork 4 to be [1, 2, 3, 4]);

    // multiple roots: complete branch is ignored
    case!([
        make!(message user 1, content: [make!(text "1")]),
        make!(message assistant 2>1, content: [make!(text "2")]),
        make!(message user 3, content: [make!(text "3")]),
    ] to be [3]);

    // multiple roots with multiple incomplete branches is ambiguous
    case!([
        make!(message user 1, content: [make!(text "1")]),
        make!(message user 3, content: [make!(text "3")]),
    ] to error "cannot determine which thread to run because multiple threads are incompleted");

    // indicating message id resolves root ambiguity
    case!([
        make!(message user 1, content: [make!(text "1")]),
        make!(message user 3, content: [make!(text "3")]),
    ] message 3 to be [3]);

    // multiple incomplete branches under indicated message is ambiguous
    case!([
        make!(message user 1, content: [make!(text "1")]),
        make!(message assistant 2>1, content: [make!(use "call-1": "read-file")]),
        make!(message user 3>2, content: [make!(result "call-1": "a")]),
        make!(message user 4>2, content: [make!(result "call-1": "b")]),
    ] message 1 to error "cannot determine which thread to run given thread indicator message id because multiple threads are incompleted");

    // branch with complete sibling is ignored when walking from a message
    case!([
        make!(message user 1, content: [make!(text "1")]),
        make!(message assistant 2>1, content: [make!(text "2")]),
        make!(message assistant 3>1, content: [make!(use "call-1": "read-file")]),
    ] message 1 to be [1, 3]);

    // complete sibling branch is ignored at root
    case!([
        make!(message user 1, content: [make!(text "1")]),
        make!(message assistant 2>1, content: [make!(text "2")]),
        make!(message assistant 3>1, content: [make!(use "call-1": "read-file")]),
        make!(message user 4>3, content: [make!(result "call-1": "ok")]),
    ] to be [1, 3, 4]);

    // system message is ignored as thread root
    case!([
        make!(message system 1, content: [make!(text "sys")]),
        make!(message user 2, content: [make!(text "2")], system: [1]),
    ] to be [2]);

    // system message cannot be selected or forked
    case!([
        make!(message system 1, content: [make!(text "sys")]),
        make!(message user 2, content: [make!(text "2")], system: [1]),
    ] message 1 to error "cannot select a system message");
    case!([
        make!(message system 1, content: [make!(text "sys")]),
        make!(message user 2, content: [make!(text "2")], system: [1]),
    ] fork 1 to error "fork message must be user message or incomplete assistant message");

    // invalid and missing message ids
    case!([
        make!(message user 1, content: [make!(text "1")]),
    ] message 0 to error "invalid message id 0");
    case!([
        make!(message user 1, content: [make!(text "1")]),
    ] message 9 to error "message id 9 not found");
    case!([
        make!(message user 1, content: [make!(text "1")]),
    ] fork 0 to error "invalid message id 0");
    case!([
        make!(message user 1, content: [make!(text "1")]),
    ] fork 9 to error "fork message id 9 not found");

    // stopped user leaf is excluded from thread resolving
    case!([
        make!(message user 1, content: [make!(text "1")], stop),
    ] to error "cannot determine which thread to run because all threads are completed");

    // stopped assistant leaf is excluded from thread resolving
    case!([
        make!(message user 1, content: [make!(text "1")]),
        make!(message assistant 2>1, content: [make!(text "2")], stop),
    ] to error "cannot determine which thread to run because all threads are completed");

    // stopped branch does not conflict with active branch
    case!([
        make!(message user 1, content: [make!(text "1")], stop),
        make!(message user 2, content: [make!(text "2")]),
    ] to be [2]);
    case!([
        make!(message user 1, content: [make!(text "1")]),
        make!(message assistant 2>1, content: [make!(use "call-1": "read-file")], stop),
        make!(message assistant 3>1, content: [make!(use "call-2": "read-file")]),
    ] to be [1, 3]);

    // thread indicator ignores stopped leaf branch
    case!([
        make!(message user 1, content: [make!(text "1")], stop),
    ] message 1 to error "cannot determine which thread to run given thread indicator message id because all threads are completed");

    // stopped message cannot be forked
    case!([
        make!(message user 1, content: [make!(text "1")], stop),
    ] fork 1 to error "fork message cannot have stop flag");
    case!([
        make!(message user 1, content: [make!(text "1")]),
        make!(message assistant 2>1, content: [make!(use "call-1": "read-file")], stop),
    ] fork 2 to error "fork message cannot have stop flag");

    // sparse message ids
    case!([
        make!(message user 3, content: [make!(text "3")]),
        make!(message assistant 4>3, content: [make!(use "call-1": "read-file")]),
    ] to be [3, 4]);
}

#[test]
fn test_get_request_config() {

    macro_rules! case {
        (@lazy not_lazy) => (ToolState::NotLazy);
        (@lazy lazy) => (ToolState::LazyNotLoaded);
        (@lazy lazy_loaded) => (ToolState::LazyLoaded);

        ([$($message:expr,)+] to be $model:literal $thinking:tt, title $title:literal and [$($tool:ident $lazy:tt),*]) => {{
            let session = make!(session "name": [$($message,)+]);
            let thread = get_thread(&session.messages, None, None)
                .unwrap_or_else(|error| panic!("unexpected error: {:#}", error));
            let expect = RequestConfig {
                model: $model.to_string(),
                thinking: make!(thinking_mode $thinking).expect("why do you write a none here?"),
                title_suggestion: $title,
                tools: vec![$(ToolAndState {
                    definition: crate::tools::ALL_DEFINITIONS.iter().copied().find(|d| d.name == stringify!($tool)).expect("expect tool name not found"),
                    state: case!(@lazy $lazy),
                }),*],
            };
            let actual = get_request_config(&session.messages, &thread)
                .unwrap_or_else(|error| panic!("unexpected error: {:#}", error));
            assert_eq!(actual, expect);
        }};
        ([$($message:expr,)+] to error $error:literal) => {{
            let session = make!(session "name": [$($message,)+]);
            let thread = get_thread(&session.messages, None, None)
                .unwrap_or_else(|error| panic!("unexpected error: {:#}", error));
            let error = get_request_config(&session.messages, &thread)
                .expect_err("expected error").to_string();
            assert_eq!(error, $error);
        }};
    }
    // TODO test tool state management

    // defaults when no request config is present
    case!([
        make!(message user 1, content: [make!(text "hi")]),
    ] to be "deepseek-flash" false, title false and []);

    // all fields on the first message are resolved to tool definitions
    case!([
        make!(message user 1, content: [make!(text "hi")], request: make!(request
            model: Some("deepseek-pro"),
            thinking: high,
            tools: Some(vec!["read", "bash"]),
            lazy-tools: Some(vec!["write", "edit"]),
            title-suggestion: true,
        )),
    ] to be "deepseek-pro" high, title false and [read not_lazy, bash not_lazy, write lazy, edit lazy]);

    // title suggestion is enabled only for single message threads without tools
    case!([
        make!(message user 1, content: [make!(text "hi")], request: make!(request
            model: None,
            thinking: none,
            tools: Some(vec![]),
            lazy-tools: None,
            title-suggestion: true,
        )),
    ] to be "deepseek-flash" false, title true and []);

    // title suggestion is disabled when thread has more than one message
    case!([
        make!(message user 1, content: [make!(text "hi")], request: make!(request
            model: None,
            thinking: none,
            tools: None,
            lazy-tools: None,
            title-suggestion: true,
        )),
        make!(message assistant 2>1, content: [make!(text "reply")]),
        make!(message user 3>2, content: [make!(text "again")]),
    ] to be "deepseek-flash" false, title false and []);

    // later messages override model and inherit unspecified fields
    case!([
        make!(message user 1, content: [make!(text "hi")], request: make!(request
            model: Some("model-a"),
            thinking: false,
            tools: Some(vec!["read", "bash"]),
            lazy-tools: None,
            title-suggestion: false,
        )),
        make!(message assistant 2>1, content: [make!(text "reply")]),
        make!(message user 3>2, content: [make!(text "again")], request: make!(request
            model: Some("model-b"),
            thinking: none,
            tools: None,
            lazy-tools: None,
            title-suggestion: false,
        )),
    ] to be "model-b" false, title false and [read not_lazy, bash not_lazy]);

    // later request config without model keeps previous model
    case!([
        make!(message user 1, content: [make!(text "hi")], request: make!(request
            model: Some("model-a"),
            thinking: none,
            tools: None,
            lazy-tools: None,
            title-suggestion: false,
        )),
        make!(message assistant 2>1, content: [make!(text "reply")]),
        make!(message user 3>2, content: [make!(text "again")], request: make!(request
            model: None,
            thinking: none,
            tools: None,
            lazy-tools: None,
            title-suggestion: false,
        )),
    ] to be "model-a" false, title false and []);

    // model can be set by a later message when the first has no request config
    case!([
        make!(message user 1, content: [make!(text "hi")]),
        make!(message assistant 2>1, content: [make!(text "reply")]),
        make!(message user 3>2, content: [make!(text "again")], request: make!(request
            model: Some("late-model"),
            thinking: none,
            tools: None,
            lazy-tools: None,
            title-suggestion: false,
        )),
    ] to be "late-model" false, title false and []);

    // thinking can change on a later message without tool results
    case!([
        make!(message user 1, content: [make!(text "hi")], request: make!(request
            model: None,
            thinking: false,
            tools: Some(vec!["read"]),
            lazy-tools: None,
            title-suggestion: false,
        )),
        make!(message assistant 2>1, content: [make!(text "reply")]),
        make!(message user 3>2, content: [make!(text "again")], request: make!(request
            model: None,
            thinking: true,
            tools: None,
            lazy-tools: None,
            title-suggestion: false,
        )),
    ] to be "deepseek-flash" true, title false and [read not_lazy]);

    // thinking effort can change on a tool result message while switch stays enabled
    case!([
        make!(message user 1, content: [make!(text "hi")], request: make!(request
            model: None,
            thinking: high,
            tools: Some(vec!["read"]),
            lazy-tools: None,
            title-suggestion: false,
        )),
        make!(message assistant 2>1, content: [make!(use "call-1": "read")]),
        make!(message user 3>2, content: [make!(result "call-1": "ok")], request: make!(request
            model: None,
            thinking: max,
            tools: None,
            lazy-tools: None,
            title-suggestion: false,
        )),
    ] to be "deepseek-flash" max, title false and [read not_lazy]);

    // same thinking switch on a tool result message is allowed
    // ?
    case!([
        make!(message user 1, content: [make!(text "hi")], request: make!(request
            model: None,
            thinking: false,
            tools: Some(vec!["read"]),
            lazy-tools: None,
            title-suggestion: false,
        )),
        make!(message assistant 2>1, content: [make!(use "call-1": "read")]),
        make!(message user 3>2, content: [make!(result "call-1": "ok")], request: make!(request
            model: None,
            thinking: false,
            tools: None,
            lazy-tools: None,
            title-suggestion: false,
        )),
    ] to be "deepseek-flash" false, title false and [read not_lazy]);

    // unknown tool names in the first message
    case!([
        make!(message user 1, content: [make!(text "hi")], request: make!(request
            model: None,
            thinking: none,
            tools: Some(vec!["read", "nope"]),
            lazy-tools: None,
            title-suggestion: false,
        )),
    ] to error "message[1]: unknown tool name nope");

    // unknown lazy tool names in the first message
    case!([
        make!(message user 1, content: [make!(text "hi")], request: make!(request
            model: None,
            thinking: none,
            tools: None,
            lazy-tools: Some(vec!["nope"]),
            title-suggestion: false,
        )),
    ] to error "message[1]: unknown tool name nope");

    // cannot set tool list in the middle of a thread
    case!([
        make!(message user 1, content: [make!(text "hi")], request: make!(request
            model: None,
            thinking: none,
            tools: Some(vec!["read"]),
            lazy-tools: None,
            title-suggestion: false,
        )),
        make!(message assistant 2>1, content: [make!(text "reply")]),
        make!(message user 3>2, content: [make!(text "again")], request: make!(request
            model: None,
            thinking: none,
            tools: Some(vec!["write"]),
            lazy-tools: None,
            title-suggestion: false,
        )),
    ] to error "message[3]: cannot set tool list in the middle of a thread");
    case!([
        make!(message user 1, content: [make!(text "hi")]),
        make!(message assistant 2>1, content: [make!(text "reply")]),
        make!(message user 3>2, content: [make!(text "again")], request: make!(request
            model: None,
            thinking: none,
            tools: Some(vec!["read"]),
            lazy-tools: None,
            title-suggestion: false,
        )),
    ] to error "message[3]: cannot set tool list in the middle of a thread");
    case!([
        make!(message user 1, content: [make!(text "hi")], request: make!(request
            model: None,
            thinking: none,
            tools: Some(vec!["read"]),
            lazy-tools: None,
            title-suggestion: false,
        )),
        make!(message assistant 2>1, content: [make!(text "reply")]),
        make!(message user 3>2, content: [make!(text "again")], request: make!(request
            model: None,
            thinking: none,
            tools: Some(vec!["read", "write"]),
            lazy-tools: None,
            title-suggestion: false,
        )),
    ] to error "message[3]: cannot set tool list in the middle of a thread");
    case!([
        make!(message user 1, content: [make!(text "hi")]),
        make!(message assistant 2>1, content: [make!(text "reply")]),
        make!(message user 3>2, content: [make!(text "again")], request: make!(request
            model: None,
            thinking: none,
            tools: Some(vec![]),
            lazy-tools: None,
            title-suggestion: false,
        )),
    ] to error "message[3]: cannot set tool list in the middle of a thread");

    // cannot enable thinking on a tool result message
    case!([
        make!(message user 1, content: [make!(text "hi")], request: make!(request
            model: None,
            thinking: false,
            tools: Some(vec!["read"]),
            lazy-tools: None,
            title-suggestion: false,
        )),
        make!(message assistant 2>1, content: [make!(use "call-1": "read")]),
        make!(message user 3>2, content: [make!(result "call-1": "ok")], request: make!(request
            model: None,
            thinking: true,
            tools: None,
            lazy-tools: None,
            title-suggestion: false,
        )),
    ] to error "message[3]: cannot change thinking switch in the middle of a turn");

    // cannot disable thinking on a tool result message
    case!([
        make!(message user 1, content: [make!(text "hi")], request: make!(request
            model: None,
            thinking: true,
            tools: Some(vec!["read"]),
            lazy-tools: None,
            title-suggestion: false,
        )),
        make!(message assistant 2>1, content: [make!(use "call-1": "read")]),
        make!(message user 3>2, content: [make!(result "call-1": "ok")], request: make!(request
            model: None,
            thinking: false,
            tools: None,
            lazy-tools: None,
            title-suggestion: false,
        )),
    ] to error "message[3]: cannot change thinking switch in the middle of a turn");
}
