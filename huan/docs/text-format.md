# Session Text Format

Before writing the first line of source code, the design started as a database schema. LLM conversation history
normally contains many large text chunks: they can be stored in a json string field, but the serialized format
is hard to read; they can be stored in a database text column, but are hard to read in the grid view common in
sql/database connection GUI; they can be stored in sql or csv backup files, but are hard to inspect manually or
parse for non-trivial migration work. So a text format is designed for quick starting an ai agent cli, for easy
debugging and test data preparation, and potentially as a more reliable format for export and backup. Example:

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

In YAML, multi-line string literals need no escaping. This achieves readability and information density nearly
equal to a common GUI ai chat application, if you don't hesitate to read raw markdown text.

Using a single text file as both persistent storage and user interface brings the pros and cons you learned in
school when comparing databases with text data files, and GUI applications with CLI applications:

- zero database setup; fast full text reading; text processing utilities like file move and copy commands,
  grep search, or even a git-tracked audit log; no database client-side setup, records can be easily read and
  manipulated by other programs such as utility scripts
- no GUI or real-time interprocess communication to design and implement, if browser-server and client-server
  communication count as ipc; features like request config, message fork, tool call approval and interruption
  are built in with plain text editing
- on the other hand, no concurrency or transaction support for multiple processes, threads or tasks working on
  the same session, such as parallel tool execution and subagents
- additionally, no rich representation or interaction, such as markdown rendering, markdown formula/table/graph
  rendering, and hierarchical session management

Currently this program sticks to the single text file design, to see what can be done with this structure.

If you look into the history of this project, or into the original repository if the project has been moved to
a dedicated repository by the time of reading, you will find that the designing and developing this text format
takes many commits in the early development stage. That is not the full view: this project has a predecessor
with some investigation around March 2025. That is not the full view: there was more investigation not tracked
in git, which you may say is normal for investigation work, but it becomes very interesting to find some of the
data files are saved in vscode github copilot session storage during the development of the old project. These
files are seen at a later step in the process of migrating different data sources into this format, which exactly
answers a question from an early step, where some sessions from the old project describe themselves as migrated
from an even older format, and the files in github copilot sessions are one of the older formats.

## Reference

The session text file is an YAML document, it contains these top level keys,

- `name`: required, session name
- `workspace`: optional, default to session file's directory, can be absolute path, or relative path based on
  session file's directory
- `metadata`: arbitrary metadata, this program don't read this key
- messages, key format `ROLE ID ('>' PARENT-ID)?`, role can be system, user or assistant, id is positive number,
  assistant message must have a parent id to user message (respond to some user message), user message can have
  a parent id to assistant message, system message cannot have parent id or be other message's parent id, it is
  referenced by user message without using parent-id

If you are not familiar with llm conversation conventions, assistant message's parent need to be a user message,
user message's parent normally is assistant message if have value. The parent relationship forms a tree structure
between messages, or a forest because there may be multiple root messages in a session. A sequence of messages
descending from a root message to a specific message is called a thread in this program, or the actual messages
sequence sent to an llm api. A subsequence starting from a user message without tool-result block, ending with
an assistant message without tool-use block is called a turn in this program, if a subsequence does not ends with
such message, it is called incomplete. Additionally, the action to generate an assistant message from a thread or
generate a tool-result user message from a tool-use assistant message is called step, it is not strictly used in
this program and may refer to other meanings.

There may be system message before the first user message in a thread, some llm providers support intermediate
system message that can appear in the middle of a thread, to make things easy to understand, a message thread
only contains user and assistant messages, and system messages are referenced by user message.

A message object is a map with these keys,

- `content`: required, plain text or a sequence of content blocks, this program always generate content block
  sequences for new assistant message, but don't forbid you to fake an assistant message that uses plain text
  content, but why do you do that?
- `system`: optional related system message ids for user message, for most common scenario, add a `system: 1`
  key to first user message to have one system message in conversation. use `system: [1, 2, 3]` to reference
  multiple system messages, they normally render before the user message, but will render after if user message
  is tool-result message.
- `request`: optional request config object in user message, affects additional properties in request object
  sent to llm conversation api, keys include
  - `model`: model name, currently default to deepseek-flash
  - `thinking`: use true/false for thinking switch, and low/high/max for thinking effort, default to false, more
    effort terms may be supported in future
  - `tools`: a list of tool names, e.g. `tools: [read, write, shell]`
  - `lazy-tools`: a list of deferred loaded tool names, should not overlap with `tools`
  - `title-suggestion`: a minor deepseek api extension to suggest a title for current conversation
- `metadata`: arbitrary metadata, this program writes some response information to generated assistant message,
  like actually used model, create time, token usage and stop reason, while don't read the key for all existing
  messages

Content block type is determined by the `kind` key, include

- `text`: normal text for all kinds of roles of messages, this type of content block support these keys:
  - `value`: required, text value
  - `name`: an optional group name that will become a `<name>value</name>` block in rendered message
- `think`: assistant message reasoning content, keys:
  - `value`: required, reasoning content
  - `signature`: some llm providers require this property, not required by this program
- `image` or `document`: attach a file in user message, keys can be:
  - `id`: id from llm provider files api. To get one, upload the file with the builtin
    `deepseek-files-upload` tool (recorded as a tool-use and tool-result pair), then copy the returned id
    here, see `docs/files-api.md`
  - `url`: url to the file
  - `path`: file system path, can be absolute path or relative path based on workspace path,
    comparing to file system tools, this does not restrict access to outside of workspace, because this path
    is purely edited or provided by user
  - if id present, file is sent as file-id, and url and path are not used,
    else if url is present, file is sent as url, and path is not used,
    else path is required and file is read from file system path: an `image` is sent inline as base64,
    a `document` is sent inline as plain text
- `tool-use`: assistant message to use a tool
  - `id`: tool use id, generated assistant message will always have this key
  - `name`: tool name, generated assistant message will always have this key
  - `input`: always have, currently a json serialized json text for tool call parameters
- `tool-result`: tool result in a user message
  - `id`: tool use id that should appear in parent message's tool-use blocks
  - `content`: tool result content, can be plain text or a content block sequence, block type can be:
    - `text`: normal text
      - `value`: text content
    - `image`: image tool result, same structure as message content's image block
    - `tool-reference`: reference a tool in tool-search tool result
      - `name`: tool name
  - `value`: old field for existing data to hold tool result text content, use `content` instead
  - `metadata`: arbitrary tool execution meetadata, this program currently don't generate and read this key
- `tool-addition`: explicitly load deferred tools in system message,
  - `name`: revealed tool name

The actual request config is determined by the first message in a thread, if it does not have a request config
object or missing some properties, default values are selected, later messages can overwrite some default values,
this may be inconvenient to track request config value for specific user message while casually reading, but it's
better than requiring manually maintaining an explicit request config object for all user messages. currently,

- `model` can be overwritten
- not allow changing `thinking` switch in the middle of a turn (using thinking effort implies enable of thinking),
- not allow changing `tools` and `lazy-tools` in the middle of a thread
- `title-suggestion` is only applied if there is only user message or with 1 more system message in the thread
  and don't have tool calls (chitchat session)

The generated large chunks of text may be equiped with a `whitespace` field, the main point of this is preserving
cache of llm services which requires per byte exact match while fighting against libyaml's error on not rendering
content with trailing whitespaces literally which is very inconvenient when using the yaml file as ui, user input
content normally don't need this, you just remove trailing whitespaces if has error, see more at docs/whitespace.md,
fields with mechanism include:

- message content `text` block's `value`,
- message content `think` block's `value`,
- message content `tool-result` block's text `content`,
- message content `tool-result` block content `text` block's `value`.

The detailed keys, values and requirements are subject to change in this development stage of the program.
