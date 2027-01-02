# Session Text Format

LLM conversation history contains many large text chunks. JSON string fields serialize them in a form hard to
read; database text columns are hard to read in the grid views common in SQL/database GUIs; SQL or CSV backup
files are hard to inspect manually or parse for non-trivial migration work. This text format is designed for
quickly starting an AI agent CLI, easy debugging and test data preparation, and potentially a reliable format
for export and backup. Example:

```yaml
name: session name

user 1:
  content:
    summarize src/main.rs

assistant 2>1:
  content:
  - kind: think
    value: may be very long content
  - kind: text
    value: may be very long content

user 3>2:
  content: ...
```

In YAML, multi-line string literals need no escaping, achieving readability and information density nearly equal
to a common GUI AI chat application, if you don't hesitate to read raw markdown text.

Using a single text file as both persistent storage and user interface has the classic trade-offs of databases vs
text files, and GUI versus CLI applications:

Advantages:

- no database setup; fast full-text reading; text processing utilities like file move/copy commands and grep
  search, or a git-tracked audit log; records can be easily read and manipulated by other programs
- no GUI or real-time IPC to design and implement; features like request config, message fork, tool call approval
  and interruption are built in with plain text editing

Disadvantages:

- no concurrency or transaction support, one process per session file, and no protection from server failure
  (though no server is required)
- no rich representation or interaction, such as markdown rendering and formula/table/graph rendering, message
  branch visualization and hierarchical session management

The program currently sticks to the single text file design, to see what can be done with this structure.

## Reference

The session text file is a YAML document containing these top-level keys:

- `name`: required, session name
- `workspace`: optional, defaults to the session file's directory; may be absolute or relative to that directory
- `metadata`: arbitrary metadata, which this program does not read
- messages, key format `ROLE ID ('>' PARENT-ID)?`. Roles can be system, user or assistant; id is a positive int;
  parent-id is the id of another message.

If you are not familiar with common LLM conversation conventions, an assistant message's parent must be a user
message, and a user message's parent is normally an assistant message. The parent relationship forms a tree
between messages (or a forest, because there may be multiple root messages in a session file). A sequence from a
root message to a specific message is called a thread in this program, i.e. the sequence of messages sent to an
LLM API. A subsequence starting with a user message without a tool-result block and ending with an assistant
message without a tool-use block is called a complete turn; if the subsequence does not end with such a message,
it is called an incomplete turn. Generating an assistant message from a thread ending with a user message, or a
tool-result user message from a tool-use assistant message, is called a step, though this term is not strictly
used here.

There may be a system message before the first user message in a thread. Some LLM providers support intermediate
system messages appearing in the middle of a thread; to support this feature while keeping the structure simple,
a thread only contains user and assistant messages, system messages are referenced by user messages, and is not
allowed to have parent-id or become other message's parent message.

A message object is a map with these keys:

- `content`: required, plain text or a sequence of content blocks. The program always generates content block
  sequences for new assistant messages
- `system`: optional system message ids for a user message. For the common scenario, add `system: 1` to the
  first user message to have one system message; `system: [1, 2, 3]` references multiple system messages.
  They normally render before the user message, but render after if the user message is a tool-result message
- `request`: optional request config object in a user message, affecting properties of the request sent to the
  LLM API, including
  - `model`: model name, currently defaulting to `deepseek-flash`
  - `thinking`: `true/false` for the thinking switch and `low/high/max` for thinking effort, defaulting to
    `false`; more effort terms may be supported in future
  - `tools`: a list of tool names, e.g. `tools: [read, write, shell]`
  - `lazy-tools`: a list of deferred tool names, which should not overlap with `tools`
  - `title-suggestion`: a minor DeepSeek API extension to suggest a title for the current conversation
- `stop`: mark leaf message as stopped to exclude the message from thread resolving
- `metadata`: arbitrary metadata. The program writes response information to generated assistant messages
  (actual model used, creation time, token usage, stop reason), but does not read this key on existing messages

Content block type is determined by the `kind` key:

- `text`: plain text usable for all roles:
  - `value`: required, text value
  - `name`: an optional group name that will become a `<name>value</name>` block in rendered message
- `think`: assistant message reasoning content, keys:
  - `value`: required, reasoning content
  - `signature`: some llm providers require this property, not required by this program
- `image` or `document`: attach a file in a user message, keys:
  - `id`: id from llm provider files api. To get one, upload the file with the builtin
    `deepseek-files-upload` tool (recorded as a tool-use and tool-result pair), then copy the returned id
    here, see `docs/files-api.md`
  - `url`: url to the file
  - `path`: file system path, can be absolute path or relative path based on workspace path,
    comparing to file system tools, this does not restrict access to outside of workspace, because this path
    is purely edited or provided by user
  - if `id` is present, the file is sent as a file-id (`url`/`path` unused); if `url` is present, the file
    is sent as a URL (`path` unused); otherwise `path` is required and the file is read from the file
    system: an `image` is sent inline as base64, a `document` as plain text
- `tool-use`: assistant message using a tool
  - `id`: required, tool-use id; generated assistant messages always have this key
  - `name`: required, tool name; generated assistant messages always have this key
  - `input`: required, serialization JSON text of tool call parameters
- `tool-result`: tool result in a user message
  - `id`: required, tool result id that should appear in parent message's tool-use blocks
  - `content`: required, tool result content, can be plain text or a content block sequence, block type can be:
    - `text`: plain text
      - `value`: text content
    - `image`: image tool result, same structure as message content's image block
    - `tool-ref`: reference a tool in tool-search tool result
      - `name`: tool name
  - `value`: old field for existing data to hold tool result text content, use `content` instead
  - `metadata`: arbitrary tool execution metadata, which the program does not currently generate or read
- `tool-add`: explicitly load deferred tools in a system message
  - `name`: revealed tool name

All other keys result in error, this should avoid many kinds of typos by human editing.

The request config is determined by the first message in a thread; missing properties take default values.
Later messages may overwrite some defaults. Tracking config values per message while casually reading is
inconvenient, but better than maintaining an explicit config object for all user messages. Currently:

- `model` can be overwritten
- `thinking` cannot be changed in the middle of a turn (thinking effort implies thinking enabled)
- `tools` and `lazy-tools` cannot be changed in the middle of a thread
- `title-suggestion` is applied only if the thread has a single user message (plus optional system messages)
  and no tool calls (chitchat session)

Large generated text chunks may carry a `whitespace` field. It preserves the LLM service cache, which requires
exact byte-for-byte matches, while avoiding libYAML's failure to render trailing whitespace literally, which is
inconvenient when using the YAML file as a UI. User input content normally does not need this: simply remove
trailing whitespace when an error occurs. See docs/whitespace.md. Fields that use this mechanism:

- message content `text` block's `value`,
- message content `think` block's `value`,
- message content `tool-result` block's text `content`,
- message content `tool-result` block content `text` block's `value`.

The detailed keys, values and requirements are subject to change in this development stage of the program.
