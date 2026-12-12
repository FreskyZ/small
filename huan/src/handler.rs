use std::fmt::Write as _;
use std::fs;
use std::io::{BufReader, BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use anyhow::{bail, Result, Context as _};
use serde::{Deserialize, Serialize, Serializer};
use serde::ser::SerializeMap as _;
use crate::session::{ContentBlock, Message, RequestConfig, Role, Session};

// tool definitions and handlers

#[derive(Debug, Serialize)]
pub struct ToolDefinition {
    pub name: &'static str,
    // this is optional, but I guess you should not do that or else the model will imagine a description
    pub description: &'static str,
    // but for now this is plain json value
    input_schema: JsonSchema,
}

// json schema specification https://json-schema.org/specification
// specification repository https://github.com/json-schema-org/json-schema-spec
// is a draft at the time of writing, is unexpectedly not ietf rfc while latest draft came out at 2020
// a 800 star json schema library https://docs.rs/jsonschema include spec definition and validation, has its own derive macro
// a 1.4k star json schema library https://docs.rs/schemars can extract json schema from serde derive definitions

// I guess all strings here are static?
type Str = &'static str;

fn serialize_kv_slice_as_map<S>(value: &&'static [(Str, JsonSchema)], serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
    let mut map = serializer.serialize_map(Some(value.len()))?;
    for (key, value) in *value { map.serialize_entry(key, value)?; }
    map.end()
}

#[allow(dead_code)] // some variants not used
#[derive(Debug, Serialize)]
#[serde(untagged)] // anyof pattern don't use a type
enum JsonSchema {
    Base(JsonSchemaBase),
    AnyOf {
        #[serde(rename = "anyOf")]
        any_of: &'static [JsonSchema],
    },
}

#[allow(dead_code)] // many variants not used
#[derive(Debug, Serialize)]
#[serde(tag = "type")]
enum JsonSchemaBase {
    #[serde(rename = "object")]
    Object {
        #[serde(serialize_with = "serialize_kv_slice_as_map")]
        properties: &'static [(Str, JsonSchema)],
        required: &'static [Str],
        #[serde(rename = "additionalProperties")]
        additional_properties: bool,
    },
    #[serde(rename = "string")]
    String {
        #[serde(skip_serializing_if = "Option::is_none")]
        description: Option<Str>,
        // if you miss this skip, it will result in a "":null in result
        #[serde(skip_serializing_if = "Option::is_none")]
        pattern: Option<Str>,
        // currently support email, hostname, ipv4, ipv6, uuid
        #[serde(skip_serializing_if = "Option::is_none")]
        format: Option<Str>,
    },
    #[serde(rename = "enum")]
    StringLiteral {
        #[serde(skip_serializing_if = "Option::is_none")]
        description: Option<Str>,
        r#enum: &'static [Str],
    },
    #[serde(rename = "integer")]
    Number {
        description: Option<Str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        r#const: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        default: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        minimum: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        maximum: Option<i32>,
        #[serde(rename = "exclusiveMinimum", skip_serializing_if = "Option::is_none")]
        exclusive_minimum: Option<i32>,
        #[serde(rename = "exclusiveMaximum", skip_serializing_if = "Option::is_none")]
        exclusive_maximum: Option<i32>,
        #[serde(rename = "multipleOf", skip_serializing_if = "Option::is_none")]
        multiple_of: Option<i32>,
    },
    #[serde(rename = "boolean")]
    Bool {
        #[serde(skip_serializing_if = "Option::is_none")]
        description: Option<Str>,
    },
    #[serde(rename = "array")]
    Array {
        #[serde(skip_serializing_if = "Option::is_none")]
        description: Option<Str>,
        items: &'static JsonSchema,
    },
}

impl JsonSchema {
    const fn object(properties: &'static [(Str, JsonSchema)], required: &'static [Str]) -> Self {
        Self::Base(JsonSchemaBase::Object{ properties, required, additional_properties: false })
    }
    const fn string(desc: &'static str) -> Self {
        Self::Base(JsonSchemaBase::String { description: Some(desc), pattern: None, format: None })
    }
    // if need, the min and max values should be a Range parameter
    const fn number(desc: &'static str) -> Self {
        Self::Base(JsonSchemaBase::Number {
            description: Some(desc),
            r#const: None,
            default: None,
            minimum: None,
            maximum: None,
            exclusive_minimum: None,
            exclusive_maximum: None,
            multiple_of: None,
        })
    }
    #[allow(dead_code)] // not used currently
    const fn bool(desc: &'static str) -> Self {
        Self::Base(JsonSchemaBase::Bool { description: Some(desc) })
    }
    #[allow(dead_code)] // not used currently
    const fn array(desc: &'static str, item: &'static JsonSchema) -> Self {
        Self::Base(JsonSchemaBase::Array { description: Some(desc), items: item })
    }
}

// arbitrary 100k length limit to read, write and edit
const MAX_CONTENT_BYTES: usize = 100_000;

static DEF_READ_FILE: ToolDefinition = ToolDefinition {
    name: "read",
    description: "Read contents of a file. Use limit and offset to restrict read range, default to read beginning 1000 lines of content.",
    input_schema: JsonSchema::object(&[
        ("path", JsonSchema::string("The path of the file to read.")),
        ("limit", JsonSchema::number("Lines to read from the file.")),
        ("offset", JsonSchema::number("Beinning lines to skip.")),
    ], &["path"]),
};
#[derive(Deserialize)]
pub struct ReadFileInput {
    path: String,
    // deserialize will assign None for Option fields, the name "skip_serializing" already tells you it's serializing attribute
    limit: Option<usize>,
    offset: Option<usize>,
}
// currently all returned Err is expected error (like file not exist or value out of range), unexpected error goes to panic
pub fn handle_read_file(workspace: &Path, input: ReadFileInput) -> Result<String> {

    if input.path.is_empty() {
        bail!("path cannot be empty");
    }
    let file_path = workspace.join(input.path);

    // canonicalize ., .. and symlinks, checks file exist by the way
    let file_path = fs::canonicalize(&file_path)
        .with_context(|| format!("failed to resolve path {}", file_path.display()))?;
    if !file_path.starts_with(workspace) {
        bail!("cannot read file out of workspace");
    }
    let file_metadata = fs::metadata(&file_path)
        .with_context(|| format!("failed to stat file {}", file_path.display()))?;
    if !file_metadata.is_file() {
        bail!("{} is not a regular file", file_path.display())
    }

    let offset = input.offset.unwrap_or(0);
    let limit = input.limit.unwrap_or(1000);
    if limit == 0 {
        bail!("limit {} out of range", limit);
    }

    let file = fs::File::open(&file_path)
        .with_context(|| format!("failed to open file {}", file_path.display()))?;
    let mut reader = BufReader::new(file);

    let mut skipped_lines = 0;
    // use this capacity assume text files normally wrap before screen width
    let mut skipped_buffer = String::with_capacity(200);
    while skipped_lines < offset {
        skipped_buffer.clear();
        match reader.read_line(&mut skipped_buffer) {
            // unexpected early EOF
            Ok(0) => bail!("offset {} out of range", offset),
            Ok(_) => skipped_lines += 1,
            // this may happen when e.g. invalid utf8
            Err(e) => bail!("failed to read file {}: {}", file_path.display(), e),
        }
    }

    let mut read_lines = 0;
    let mut read_result = String::new();
    for _ in 0..limit {
        match reader.read_line(&mut read_result) {
            Err(e) => bail!("failed to read file {}: {}", file_path.display(), e),
            Ok(0) => break,
            Ok(_) => { read_lines += 1; if read_result.len() > MAX_CONTENT_BYTES { break; } },
        }
    }

    let mut front_matter = String::new();
    front_matter.push_str("---\n");
    writeln!(&mut front_matter, "Read {} lines {} to {}.", file_path.display(), skipped_lines + 1, skipped_lines + read_lines)?;
    if read_result.len() > MAX_CONTENT_BYTES {
        read_result.truncate(MAX_CONTENT_BYTES);
        front_matter.push_str("Truncate content at 100kb boundary.\n");
    }
    front_matter.push_str("---\n");

    Ok(format!("{}{}", front_matter, read_result))
}

// write file is create or overwrite
static DEF_WRITE_FILE: ToolDefinition = ToolDefinition {
    name: "write",
    description: "Write contents to a file. The file is created if not exist, truncated if already exist, parent directories are created if not exist.",
    input_schema: JsonSchema::object(&[
        ("path", JsonSchema::string("The path of the file to write.")),
        ("content", JsonSchema::string("The content to write.")),
    ], &["path", "content"]),
};
#[derive(Deserialize)]
pub struct WriteFileInput {
    path: String,
    content: String,
}
pub fn handle_write_file(workspace: &Path, input: WriteFileInput) -> Result<String> {

    if input.path.is_empty() {
        bail!("path cannot be empty");
    }
    let file_path = workspace.join(input.path);

    // std::fs::canonicalize do not work on file not exist
    // std::path::absolute do not work with .. in posix systems,
    // the correct answer is directly reject ..
    if file_path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        bail!("not allow parent path component '..' in provided path");
    } else if !file_path.starts_with(workspace) {
        bail!("cannot write file out of workspace");
    }
    if let Some(parent_path) = file_path.parent() {
        fs::create_dir_all(parent_path).with_context(||
            format!("failed to create parent directory {}", parent_path.display()))?;
    }

    if input.content.len() > MAX_CONTENT_BYTES {
        bail!("content size exceeds limit 100kb");
    }

    let mut file = fs::File::create(&file_path)?;
    file.write_all(input.content.as_bytes())
        .with_context(|| format!("failed to write file {}", file_path.display()))?;
    // canonicalize after write
    let result_file_path = fs::canonicalize(&file_path)
        .with_context(|| format!("failed to resolve path {} after write", file_path.display()))?;
    if !result_file_path.starts_with(workspace) {
        bail!("how do you achieve this?"); // by TOCTOU, create symlink after validation before write
    }

    Ok(format!("Write to {} with {} bytes of content.", result_file_path.display(), input.content.len()))
}

// edit file replace original content in an existing file
static DEF_EDIT_FILE: ToolDefinition = ToolDefinition {
    name: "edit",
    description: "Replace content in a file.",
    input_schema: JsonSchema::object(&[
        ("path", JsonSchema::string("The path of the file to edit.")),
        ("old-content", JsonSchema::number("The exact content to replace.")),
        ("new-content", JsonSchema::string("The content to write."))
    ], &["path", "oldContent", "newContent"]),
};
#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct EditFileInput {
    path: String,
    old_content: String,
    new_content: String,
}
pub fn handle_edit_file(workspace: &Path, input: EditFileInput) -> Result<String> {

    if input.path.is_empty() {
        bail!("path cannot be empty");
    }
    let file_path = workspace.join(input.path);

    // canonicalize ., .. and symlinks, checks file exist by the way
    let file_path = fs::canonicalize(&file_path)
        .with_context(|| format!("failed to resolve path {}", file_path.display()))?;
    if !file_path.starts_with(workspace) {
        bail!("cannot read file out of workspace");
    }
    let file_metadata = fs::metadata(&file_path)
        .with_context(|| format!("failed to stat file {}", file_path.display()))?;
    if !file_metadata.is_file() {
        bail!("{} is not a regular file", file_path.display())
    }

    if input.old_content.is_empty() {
        bail!("old-content cannot be empty");
    } else if input.old_content.len() > MAX_CONTENT_BYTES {
        bail!("old-content too long, how do you construct such length in a tool call?");
    } else if input.new_content.is_empty() {
        bail!("new-content cannot be empty");
    } else if input.new_content.len() > MAX_CONTENT_BYTES {
        bail!("new-content too long, how do you construct such length in a tool call?");
    }

    // you can in theory work with file object when old content and new content have same length
    // but that's too rare I guess, so normally you always need to read all
    let original_content = fs::read_to_string(&file_path)
        .with_context(|| format!("failed to read file {}", file_path.display()))?;
    let Some(first_position) = original_content.find(&input.old_content) else {
        bail!("provided old-content not found in current content of file {}", file_path.display());
    };
    // unwrap:
    // returned first_position is at code point boundary, and the following content
    // is exactly same as old-content, so add them still result in a code point boundary
    if original_content[first_position + input.old_content.len()..].find(&input.old_content).is_some() {
        bail!("provided old-content appear multiple times in current content of file {}", file_path.display());
    }

    let mut new_content = original_content[..first_position].to_string();
    new_content.push_str(&input.new_content);
    new_content.push_str(&original_content[first_position + input.old_content.len()..]);

    fs::write(&file_path, &new_content)
        .with_context(|| format!("failed to write file {}", file_path.display()))?;
    Ok(format!("Edit {} replace {} bytes of content with {} bytes of content.",
        file_path.display(), input.old_content.len(), input.new_content.len()))
}

static DEF_RUN_SHELL: ToolDefinition = ToolDefinition {
    name: "shell",
    description: "Run shell command synchronously.",
    input_schema: JsonSchema::object(&[
        ("command", JsonSchema::string("The command to run.")),
        ("description", JsonSchema::string("Provide a description to use when the agent prompt user for approval or later to diagnostic unexpected errors.")),
    ], &["command", "description"]),
};
#[derive(Deserialize)]
pub struct RunShellInput {
    command: String,
    #[allow(dead_code)] // this is already saved in assistant message, not real dead code
    description: String,
}
pub fn handle_run_command(workspace: &Path, input: RunShellInput) -> Result<String> {
    // agent shell can be as complex as 100 crates or 100 programs,
    // and is very different between linux and windows, but the simplest version is like this

    let mut command = std::process::Command::new("zsh");
    command.args(["-c", &input.command]);
    command.env_clear(); // is env clear ok for start a shell?
    command.current_dir(workspace);
    // no timeout, you need tokio::time to correctly timeout in async context
    let output = command.output().context("failed to run command")?;

    let mut result = String::new();
    result.push_str("---\n");
    write!(&mut result, "Run command completed with status {}", output.status)?;
    write!(&mut result, ", stdout {} bytes of content", output.stdout.len())?;
    if !output.stderr.is_empty() {
        write!(&mut result, ", stderr {} bytes of content", output.stderr.len())?;
    }
    result.push_str("\n---\n");
    result.push_str(&String::from_utf8_lossy_owned(output.stdout));
    if !output.stderr.is_empty() {
        result.push_str("------\nSTDERR\n------");
        result.push_str(&String::from_utf8_lossy_owned(output.stderr));
    }
    Ok(result)
}

// static DEF_WEB_SEARCH: ToolDefinition = ToolDefinition {
//     name: "web-search",
//     description: "Finds web pages for a query and returns summary of contents.",
//     input_schema: JsonSchema::object(&[
//         ("query", JsonSchema::string("The search query, support `site:`, negative word like `-advertisement` and exact word `\"exact phrase\"`")),
//     ], &["query"]),
// };
// #[derive(Deserialize)]
// pub struct WebSearchInput {
//     query: String,
// }
// pub fn handle_web_search(_input: WebSearchInput) {}

// static DEF_WEB_FETCH: ToolDefinition = ToolDefinition {
//     name: "web-fetch",
//     description: "Retrieves a single web page and returns its main content.",
//     input_schema: JsonSchema::object(&[
//         ("url", JsonSchema::string("The page URL to fetch, an HTTP or HTTPS URL with a host, and must not contain a username or password.")),
//     ], &["url"]),
// };
// #[derive(Deserialize)]
// pub struct WebFetchInput {
//     url: String,
// }
// pub fn handle_web_fetch(_input: WebFetchInput) {}

pub static ALL_TOOLS: &[&ToolDefinition] = &[
    &DEF_READ_FILE,
    &DEF_WRITE_FILE,
    &DEF_EDIT_FILE,
    &DEF_RUN_SHELL,
    // &DEF_WEB_SEARCH,
    // &DEF_WEB_FETCH,
];
pub fn run(workspace: Option<&str>, session: &Session, request_config: RequestConfig) -> Result<Message> {
    let workspace = workspace.unwrap_or(".");
    // unwrap: validated request config message id exist
    let message = session.messages.iter().find(|m| m.id == request_config.message_id).unwrap();

    let mut results = Vec::new();
    for block in &message.content {
        if let ContentBlock::ToolUse { id, name, input } = block {
            match name.as_str() {
                "read" => {
                    match serde_json::from_value::<ReadFileInput>(input.clone()) {
                        Ok(input) => match handle_read_file(&PathBuf::from(workspace), input) {
                            // normal result is here
                            Ok(output) => results.push((id, output)),
                            // let-else don't have e if you think that looks better
                            Err(e) => { results.push((id, format!("Error: {}", e))); continue; }
                        },
                        // let-else don't have e if you think that looks better
                        Err(e) => { results.push((id, format!("Error: failed to parse input: {}", e))); continue; }
                    };
                },
                "write" => {
                    match serde_json::from_value::<WriteFileInput>(input.clone()) {
                        Ok(input) => match handle_write_file(&PathBuf::from(workspace), input) {
                            // normal result is here
                            Ok(output) => results.push((id, output)),
                            // let-else don't have e if you think that looks better
                            Err(e) => { results.push((id, format!("Error: {}", e))); continue; }
                        },
                        // let-else don't have e if you think that looks better
                        Err(e) => { results.push((id, format!("Error: failed to parse input: {}", e))); continue; }
                    };
                },
                "edit" => {
                    match serde_json::from_value::<EditFileInput>(input.clone()) {
                        Ok(input) => match handle_edit_file(&PathBuf::from(workspace), input) {
                            // normal result is here
                            Ok(output) => results.push((id, output)),
                            // let-else don't have e if you think that looks better
                            Err(e) => { results.push((id, format!("Error: {}", e))); continue; }
                        },
                        // let-else don't have e if you think that looks better
                        Err(e) => { results.push((id, format!("Error: failed to parse input: {}", e))); continue; }
                    };
                },
                "shell" => {
                    match serde_json::from_value::<RunShellInput>(input.clone()) {
                        Ok(input) => match handle_run_command(&PathBuf::from(workspace), input) {
                            // normal result is here
                            Ok(output) => results.push((id, output)),
                            // let-else don't have e if you think that looks better
                            Err(e) => { results.push((id, format!("Error: {}", e))); continue; }
                        },
                        // let-else don't have e if you think that looks better
                        Err(e) => { results.push((id, format!("Error: failed to parse input: {}", e))); continue; }
                    };
                },
                // only a println or else completed read-file results cannot write to file
                other => println!("{}: not support automatically run yet", other),
            }
        }
    }

    // unwrap: session is not empty
    let result_message_id = session.messages.iter().map(|m| m.id).max().unwrap() + 1;
    Ok(Message {
        id: result_message_id,
        parent_id: Some(message.id),
        role: Role::User,
        content: results.into_iter().map(|(id, content)|
            ContentBlock::ToolResult{ id: id.to_string(), value: content, metadata: Vec::new() }).collect(),
        request_config: None,
        response_metadata: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_read_file() {
        fs::write("/tmp/huan-test/test.txt", "line 1\nline 2\nline 3\nline 4\nline 5\n").expect("failed to write test file");

        let result = handle_read_file(
            Path::new("/tmp/huan-test"),
            ReadFileInput { path: "test.txt".to_string(), limit: None, offset: None },
        ).expect("call failed");
        assert_eq!(result, "---\nRead /tmp/huan-test/test.txt lines 1 to 5.\n---\nline 1\nline 2\nline 3\nline 4\nline 5\n");

        let result = handle_read_file(
            Path::new("/tmp/huan-test"),
            ReadFileInput { path: "test.txt".to_string(), limit: Some(3), offset: None },
        ).expect("call failed");
        assert_eq!(result, "---\nRead /tmp/huan-test/test.txt lines 1 to 3.\n---\nline 1\nline 2\nline 3\n");

        let result = handle_read_file(
            Path::new("/tmp/huan-test"),
            ReadFileInput { path: "test.txt".to_string(), limit: Some(1), offset: Some(4) },
        ).expect("call failed");
        assert_eq!(result, "---\nRead /tmp/huan-test/test.txt lines 5 to 5.\n---\nline 5\n");
    }

    #[test]
    fn test_write_file() {
        let result = handle_write_file(
            Path::new("/tmp/huan-test"),
            WriteFileInput { path: "new.txt".to_string(), content: "hello\nworld\n".to_string() },
        ).expect("call failed");
        assert_eq!(result, "Write to /tmp/huan-test/new.txt with 12 bytes of content.");
        assert_eq!(fs::read_to_string("/tmp/huan-test/new.txt").expect("read failed"), "hello\nworld\n");

        let result = handle_write_file(
            Path::new("/tmp/huan-test"),
            WriteFileInput { path: "sub/other.txt".to_string(), content: "abc".to_string() },
        ).expect("call failed");
        assert_eq!(result, "Write to /tmp/huan-test/sub/other.txt with 3 bytes of content.");
        assert_eq!(fs::read_to_string("/tmp/huan-test/sub/other.txt").expect("read failed"), "abc");

        let err = handle_write_file(
            Path::new("/tmp/huan-test"),
            WriteFileInput { path: "".to_string(), content: "x".to_string() },
        ).unwrap_err();
        assert_eq!(err.to_string(), "path cannot be empty");

        let err = handle_write_file(
            Path::new("/tmp/huan-test"),
            WriteFileInput { path: "../escape.txt".to_string(), content: "x".to_string() },
        ).unwrap_err();
        assert!(err.to_string().contains("not allow parent path component '..'"));
    }

    // basic tests of edit tool is written by edit tool!
    #[test]
    fn test_edit_file() {
        fs::write("/tmp/huan-test/edit.txt", "apple\nbanana\ncherry\n").expect("failed to write test file");

        let result = handle_edit_file(
            Path::new("/tmp/huan-test"),
            EditFileInput { path: "edit.txt".to_string(), old_content: "banana".to_string(), new_content: "durian".to_string() },
        ).expect("call failed");
        assert!(result.contains("Edit /tmp/huan-test/edit.txt"));
        assert!(result.contains("6 bytes"));
        assert!(result.contains("6 bytes"));
        assert_eq!(fs::read_to_string("/tmp/huan-test/edit.txt").expect("read failed"), "apple\ndurian\ncherry\n");

        let err = handle_edit_file(
            Path::new("/tmp/huan-test"),
            EditFileInput { path: "edit.txt".to_string(), old_content: "missing".to_string(), new_content: "x".to_string() },
        ).unwrap_err();
        assert!(err.to_string().contains("old-content not found"));

        fs::write("/tmp/huan-test/dup.txt", "a\nb\na\n").expect("failed to write test file");
        let err = handle_edit_file(
            Path::new("/tmp/huan-test"),
            EditFileInput { path: "dup.txt".to_string(), old_content: "a".to_string(), new_content: "x".to_string() },
        ).unwrap_err();
        assert!(err.to_string().contains("appear multiple times"));

        let err = handle_edit_file(
            Path::new("/tmp/huan-test"),
            EditFileInput { path: "edit.txt".to_string(), old_content: "".to_string(), new_content: "x".to_string() },
        ).unwrap_err();
        assert_eq!(err.to_string(), "old-content cannot be empty");
    }

    #[test]
    fn test_run_command() {
        let result = handle_run_command(
            Path::new("/tmp/huan-test"),
            RunShellInput { command: "echo hello".to_string(), description: "test".to_string() },
        ).expect("call failed");
        assert!(result.contains("status exit status: 0"));
        assert!(result.contains("stdout"));
        assert!(result.contains("hello"));

        let result = handle_run_command(
            Path::new("/tmp/huan-test"),
            RunShellInput { command: "echo warn >&2".to_string(), description: "test".to_string() },
        ).expect("call failed");
        assert!(result.contains("STDERR"));
        assert!(result.contains("warn"));

        let err = handle_run_command(
            Path::new("/tmp/huan-test"),
            RunShellInput { command: "false".to_string(), description: "test".to_string() },
        ).expect("call failed");
        assert!(err.contains("status exit status: 1"));
    }
}
