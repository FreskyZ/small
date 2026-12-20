# Files API Tools

This program exposes the DeepSeek Files API as builtin tools, so uploading files does not need a special
command or automatic upload during request preparation. Uploading is an explicit tool call: the `tool-use`
and `tool-result` messages stay in the session file as a record of what was uploaded, and you copy the
returned file `id` into an `image` or `document` content block of a later user message.

This keeps the human-edited session text file as the only state: nothing writes a new file id back into an
existing message, and an upload only happens when the tool call is actually present in the thread.

The attachment content block format is documented in `docs/text-format.md`. The upstream API reference is at
<https://api-docs.deepseek.com/guides/files_api.md>, and the image and document usage guides are
<https://api-docs.deepseek.com/guides/vision.md> and <https://api-docs.deepseek.com/guides/document_parsing.md>.

## Tools

There are 4 tools for upload, list, info and delete actions:

- `deepseek-files-upload`: upload a file, returns the file object including `id`.
  - `path`: required, file system path, can be absolute or relative to the workspace
  - `purpose`: optional, one of `user_data`, `text_recognition`, `rich_layout_recognition`, defaults to
    `user_data` on the server side. Use `user_data` for images, plain text, spreadsheets and ebooks; use
    `text_recognition` or `rich_layout_recognition` for PDF, Word and PowerPoint documents
  - `max-age`: optional lifetime in seconds, between 3600 and 2592000 (1 hour to 30 days), omitted means
    the file is kept permanently
- `deepseek-files-list`: list uploaded files.
  - `after`: optional file id cursor
  - `limit`: optional 1 to 1000
  - `order`: optional `asc` or `desc`
  - `purpose`: optional purpose filter, same values as upload
- `deepseek-files-info`: retrieve info of one file.
  - `file-id`: required file id, e.g. `file-api-xxxxxxxxxxxxxxxx`
- `deepseek-files-delete`: delete one file.
  - `file-id`: required file id

Tool inputs are written as a JSON string in the `input` key of a `tool-use` content block, matching the
builtin tools in `src/tools/upload.rs`. The keys in the examples below use the kebab-case names advertised in the
tool schema.

## Upload a File

Create a session file with a hand-written user message and an assistant `tool-use` message, for example
`upload.yml`:

```yaml
name: upload example

user 1:
  content: upload the report document
  request:
    tools: [deepseek-files-upload]

assistant 2>1:
  content:
  - kind: tool-use
    id: upload-1
    name: deepseek-files-upload
    input: '{"path": "assets/report.pdf", "purpose": "text_recognition"}'
```

Run it with `--not-dry` (the default is a dry run, which prints what would be uploaded but does not call
the API):

```sh
huan run upload.yml --not-dry
```

The tool runs, its result is appended to the session file as a user `tool-result` message, and then the
program asks `Continue? `. Answer `n` (anything other than `y` cancels) because the upload is done and you
do not want to send the upload exchange to the model. The session file now contains:

```yaml
user 3>2:
  content:
  - kind: tool-result
    id: upload-1
    value: |-
      ---
      File uploaded
      ---
      id: file-api-xxxxxxxxxxxxxxxx
      filename: report.pdf
      bytes: 1048576
      created-at: 1762790000 (Some(2025-11-10T15:53:20Z))
      purpose: text_recognition
```

The upload exchange is the persistent record: the path, purpose and returned file id are all in the
session file. Copy the `id` into the user message where the model should use it.

The `tool-result` `id` must match the `tool-use` `id` in its parent assistant message, in this example
`upload-1`. The `tool-use` id can be any string you choose.

For an image, upload with `purpose: "user_data"` (or omit `purpose`), for example:

```yaml
assistant 2>1:
  content:
  - kind: tool-use
    id: upload-1
    name: deepseek-files-upload
    input: '{"path": "assets/screenshot.png"}'
```

To give the uploaded file a limited lifetime, pass `max-age` in seconds:

```yaml
    input: '{"path": "assets/temp.png", "max-age": 3600}'
```

If the API response does not match the expected file object shape, the tool returns the raw response body
in a `Deepseek Files API returned unexpected format.` block, which you can still read in the tool result.

## Reference an Uploaded File in a User Message

After copying the `id`, add or edit a user message with an `image` or `document` attachment block:

```yaml
name: summarize document with file id

user 1:
  content:
  - kind: document
    id: file-api-xxxxxxxxxxxxxxxx
  - kind: text
    value: Summarize the key points of this document.
```

```yaml
name: describe image with file id

user 1:
  content:
  - kind: image
    id: file-api-xxxxxxxxxxxxxxxx
  - kind: text
    value: What is in this image?
```

Notes:

- The kind must match how the file was uploaded: a document uploaded with `text_recognition` or
  `rich_layout_recognition` cannot be used in an `image` block, and an image uploaded with `user_data`
  should be used in an `image` block. Using the wrong kind fails on the API side.
- If the upload thread and the real conversation thread both end with incomplete user messages (for
  example, the upload tool-result message is a leaf), `huan run` needs `--message-id` to select the thread
  to continue: `cargo run -- run session.yml --message-id <user message id>`. Alternatively, put the upload
  record in its own session file, or remove the upload messages after copying the id.

An attachment block can also use `url` for a remote file, or `path` for a local file. `path` is read at
request time: an `image` is sent inline as base64, and a `document` is sent inline as plain text. A `path`
does not need the Files API, so small local files can be used without uploading.

## List, Info and Delete

These tools follow the same pattern: add a tool-use message, run with `--not-dry`, read the appended tool
result, then cancel at the `Continue? ` prompt.

```yaml
assistant 2>1:
  content:
  - kind: tool-use
    id: list-1
    name: deepseek-files-list
    input: '{"purpose": "text_recognition", "limit": 5, "order": "desc"}'
```

Example tool result:

```
---
Listed 1 files, has-more: false
first-id: file-api-xxxxxxxxxxxxxxxx
last-id: file-api-xxxxxxxxxxxxxxxx
---
id: file-api-xxxxxxxxxxxxxxxx
filename: report.pdf
bytes: 1048576
created-at: 1762790000 (Some(2025-11-10T15:53:20Z))
purpose: text_recognition
---
```

Retrieve info for a file:

```yaml
  - kind: tool-use
    id: info-1
    name: deepseek-files-info
    input: '{"file-id": "file-api-xxxxxxxxxxxxxxxx"}'
```

Delete a file:

```yaml
  - kind: tool-use
    id: delete-1
    name: deepseek-files-delete
    input: '{"file-id": "file-api-xxxxxxxxxxxxxxxx"}'
```

The delete tool result is `Deleted file file-api-xxxxxxxxxxxxxxxx.` on success.
