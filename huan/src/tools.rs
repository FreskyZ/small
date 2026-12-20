#![allow(dead_code)]
use std::fmt::Write as _;
use std::fs;
use std::io::{BufReader, BufRead as _, Write as _};
use std::path::Path;
use std::time::Duration;
use anyhow::{bail, Result, Context as _};
use chrono::DateTime;
use serde::{Deserialize, Serialize, Serializer};
use serde::ser::SerializeMap as _;

use crate::session::{ToolResultContentBlock, ToolUseContentBlock};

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
    const fn ranged_number(desc: &'static str, range: std::range::RangeInclusive<usize>) -> Self {
        Self::Base(JsonSchemaBase::Number {
            description: Some(desc),
            r#const: None,
            default: None,
            minimum: Some(range.start as _),
            maximum: Some(range.last as _),
            exclusive_minimum: None,
            exclusive_maximum: None,
            multiple_of: None,
        })
    }
    const fn bool(desc: &'static str) -> Self {
        Self::Base(JsonSchemaBase::Bool { description: Some(desc) })
    }
    #[allow(dead_code)] // not used currently
    const fn array(desc: &'static str, item: &'static JsonSchema) -> Self {
        Self::Base(JsonSchemaBase::Array { description: Some(desc), items: item })
    }
}

// oh, you can attach everything about a tool into a trait
trait Tool {
    const NAME: &str;
    const DEFINITION: &ToolDefinition;

    type Input;
    // return Ok(Some) for normal result, Ok(None) for dry, Err for expected error, panic for unexpected error
    async fn handle(ctx: &DispatchParameters<'_>, input: Self::Input) -> Result<Option<String>>;
}

// arbitrary 100k length limit to read, write and edit
const MAX_CONTENT_BYTES: usize = 100_000;

#[derive(Deserialize)]
struct ReadFileInput {
    path: String,
    // deserialize will assign None for Option fields, the name "skip_serializing" already tells you it's serializing attribute
    limit: Option<usize>,
    offset: Option<usize>,
}
struct ReadFileTool;
impl Tool for ReadFileTool {

    const NAME: &str = "read";
    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: Self::NAME,
        description: "Read contents of a file. Use limit and offset to restrict read range, default to read beginning 1000 lines of content.",
        input_schema: JsonSchema::object(&[
            ("path", JsonSchema::string("The path of the file to read.")),
            ("limit", JsonSchema::number("Lines to read from the file.")),
            ("offset", JsonSchema::number("Beinning lines to skip.")),
        ], &["path"]),
    };

    type Input = ReadFileInput;
    // TODO change fs operations to async
    async fn handle(ctx: &DispatchParameters<'_>, input: ReadFileInput) -> Result<Option<String>> {

        if input.path.is_empty() {
            bail!("path cannot be empty");
        }
        let file_path = ctx.workspace.join(input.path);

        // canonicalize ., .. and symlinks, checks file exist by the way
        let file_path = fs::canonicalize(&file_path)
            .with_context(|| format!("failed to resolve path {}", file_path.display()))?;
        if !file_path.starts_with(&ctx.workspace) {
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
        let mut read_to_end = false;
        for _ in 0..limit {
            match reader.read_line(&mut read_result) {
                Err(e) => bail!("failed to read file {}: {}", file_path.display(), e),
                Ok(0) => { read_to_end = true; break; },
                Ok(_) => { read_lines += 1; if read_result.len() > MAX_CONTENT_BYTES { break; } },
            }
        }

        let mut front_matter = String::new();
        front_matter.push_str("---\n");
        writeln!(&mut front_matter, "Read {} lines {} to {}{}.",
            file_path.display(), skipped_lines + 1, skipped_lines + read_lines,
            if read_to_end { ", end of file" } else { ", did not reach end of file" })?;
        // A, forget code point boundary
        if read_result.len() > MAX_CONTENT_BYTES {
            // don't forget code point boundary!
            read_result.truncate(read_result.floor_char_boundary(MAX_CONTENT_BYTES));
            front_matter.push_str("Truncate content at 100kb boundary.\n");
        }
        front_matter.push_str("---\n");

        Ok(Some(format!("{}{}", front_matter, read_result.trim_ascii())))
        // read file don't dry if you have searched for it until here
    }
}

// write file is create or overwrite
#[derive(Deserialize)]
struct WriteFileInput {
    path: String,
    content: String,
}
struct WriteFileTool;
impl Tool for WriteFileTool {

    const NAME: &str = "write";
    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: Self::NAME,
        description: "Write contents to a file. The file is created if not exist, truncated if already exist, parent directories are created if not exist.",
        input_schema: JsonSchema::object(&[
            ("path", JsonSchema::string("The path of the file to write.")),
            ("content", JsonSchema::string("The content to write.")),
        ], &["path", "content"]),
    };

    type Input = WriteFileInput;
    // TODO change fs operations to async
    async fn handle(ctx: &DispatchParameters<'_>, input: WriteFileInput) -> Result<Option<String>> {

        if input.path.is_empty() {
            bail!("path cannot be empty");
        }
        let file_path = ctx.workspace.join(input.path);

        // std::fs::canonicalize do not work on file not exist
        // std::path::absolute do not work with .. in posix systems,
        // the correct answer is directly reject ..
        if file_path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            bail!("not allow parent path component '..' in provided path");
        } else if !file_path.starts_with(&ctx.workspace) {
            bail!("cannot write file out of workspace");
        }
        if let Some(parent_path) = file_path.parent() {
            fs::create_dir_all(parent_path).with_context(||
                format!("failed to create parent directory {}", parent_path.display()))?;
        }

        if input.content.len() > MAX_CONTENT_BYTES {
            bail!("content size exceeds limit 100kb");
        }

        if ctx.dry {
            println!("will write file {}\n{}", file_path.display(), input.content);
            return Ok(None);
        }
        let mut file = fs::File::create(&file_path)?;
        file.write_all(input.content.as_bytes())
            .with_context(|| format!("failed to write file {}", file_path.display()))?;
        // canonicalize after write
        let result_file_path = fs::canonicalize(&file_path)
            .with_context(|| format!("failed to resolve path {} after write", file_path.display()))?;
        if !result_file_path.starts_with(&ctx.workspace) {
            bail!("how do you achieve this?"); // by TOCTOU, create symlink after validation before write
        }

        Ok(Some(format!("Write to {} with {} bytes of content.", result_file_path.display(), input.content.len())))
    }
}

// edit file replace content in an existing file
#[derive(Deserialize)]
struct EditFileInput {
    path: String,
    #[serde(alias = "old-content", alias = "oldContent")]
    old_content: String,
    #[serde(alias = "new-content", alias = "newContent")]
    new_content: String,
}
struct EditFileTool;
impl Tool for EditFileTool {

    const NAME: &str = "edit";
    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: Self::NAME,
        description: "Replace content in a file.",
        input_schema: JsonSchema::object(&[
            ("path", JsonSchema::string("The path of the file to edit.")),
            ("old-content", JsonSchema::string("The exact content to replace.")),
            ("new-content", JsonSchema::string("The content to write.")),
            // oh, forget to change this
        ], &["path", "old-content", "new-content"]),
    };

    type Input = EditFileInput;
    // TODO change to batch edits
    // TODO change fs operations to async
    // Ok(Some) for normal result, Ok(None) for dry, Err for expected error, panic for unexpected error
    async fn handle(ctx: &DispatchParameters<'_>, input: EditFileInput) -> Result<Option<String>> {

        if input.path.is_empty() {
            bail!("path cannot be empty");
        }
        let file_path = ctx.workspace.join(input.path);

        // canonicalize ., .. and symlinks, checks file exist by the way
        let file_path = fs::canonicalize(&file_path)
            .with_context(|| format!("failed to resolve path {}", file_path.display()))?;
        if !file_path.starts_with(&ctx.workspace) {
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

        if ctx.dry {
            println!("will edit file {path}\n{old}{sep}{new}",
                sep="---------------\nOLD ^^^ vvv NEW\n---------------\n",
                path=file_path.display(), old=input.old_content, new=input.new_content);
            return Ok(None)
        }
        fs::write(&file_path, &new_content)
            .with_context(|| format!("failed to write file {}", file_path.display()))?;
        Ok(Some(format!("Edit {} replace {} bytes of content with {} bytes of content.",
            file_path.display(), input.old_content.len(), input.new_content.len())))
    }
}

#[derive(Deserialize)]
struct RunShellInput {
    command: String,
    #[allow(dead_code)] // this is already saved in assistant message, not real dead code
    description: String,
}
struct RunShellTool;
impl Tool for RunShellTool {

    const NAME: &str = "shell";
    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: Self::NAME,
        description: "Run shell command synchronously.",
        input_schema: JsonSchema::object(&[
            ("command", JsonSchema::string("The command to run.")),
            ("description", JsonSchema::string("Provide a description to use when the agent prompt user for approval or later to diagnostic unexpected errors.")),
        ], &["command", "description"]),
    };

    type Input = RunShellInput;
    // TODO change process operations to async and add timeout
    async fn handle(ctx: &DispatchParameters<'_>, input: RunShellInput) -> Result<Option<String>> {
        // agent shell can be as complex as 100 crates or 100 programs,
        // and is very different between linux and windows, but the simplest version is like this

        if ctx.dry {
            println!("run command {} cwd {}", input.command, ctx.workspace.display());
            return Ok(None);
        }

        let mut command = std::process::Command::new("zsh");
        command.args(["-c", &input.command]);
        command.env_clear(); // is env clear ok for start a shell?
        command.current_dir(&ctx.workspace);
        let output = command.output()?;

        let mut result = String::new();
        result.push_str("---\n");
        write!(&mut result, "Run command completed with {}", output.status)?;
        write!(&mut result, ", stdout {} bytes of content", output.stdout.len())?;
        if !output.stderr.is_empty() {
            write!(&mut result, ", stderr {} bytes of content", output.stderr.len())?;
        }
        result.push_str("\n---\n");
        result.push_str(&String::from_utf8_lossy_owned(output.stdout));
        if !output.stderr.is_empty() {
            result.push_str("------\nSTDERR\n------\n");
            result.push_str(&String::from_utf8_lossy_owned(output.stderr));
        }
        // trim inplace
        result.truncate(result.trim_ascii_end().len());
        Ok(Some(result))
    }
}

#[derive(Deserialize)]
struct WebSearchInput {
    query: String,
    count: Option<usize>,
    #[serde(alias = "original-question", alias = "originalQuestion")]
    original_question: Option<String>,
    #[serde(alias = "need-content", alias = "needContent")]
    need_content: Option<bool>,
}
// serialize parameters into web search service input schema,
// serde_json::json! macro seems not automatically handling Option values
impl serde::Serialize for WebSearchInput {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("query", &self.query)?;
        if let Some(count) = self.count { map.serialize_entry("count", &count)?; }
        if let Some(original_question) = &self.original_question {
            map.serialize_entry("ori_question", original_question)?;
        }
        if let Some(true) = self.need_content { map.serialize_entry("need_content", &true)?; }
        map.end()
    }
}

#[derive(Deserialize)]
struct WebSearchResult {
    rerank_score: f64,
    title: String,
    url: String,
    snippet: String,
    summary: String,
    content: String,
    site_name: Option<String>,
    #[allow(dead_code)]
    // this may be useful for gui app but will not be used in tool-result or cli tool
    site_icon: Option<String>,
    date: Option<String>,
    authority: i32,
}
#[derive(Deserialize)]
struct WebSearchResults {
    results: Vec<WebSearchResult>,
}

// compare to assistant message's must be byte level same as original value, this can modify directly,
// include trim, trim inside lines and replace \t
macro_rules! normalize_text { ($value:expr) => {
    // str::replace always create new string, so should be after split.map.join instead of inside map
    $value.trim_ascii().lines().map(|v| v.trim_ascii_end()).collect::<Vec<_>>().join("\n").replace('\t', "  ")
} }

struct WebSearchTool;
impl Tool for WebSearchTool {

    const NAME: &str = "web-search";
    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: Self::NAME,
        description: concat!(
            "Finds web pages for a query and returns structured results. The `query` parameter support operators:\n",
            "`site:`: Restrict results to the given site, and to target multiple sites, separate the `site:` clauses with spaces and join them with `OR`.\n",
            "`-site`: Exclude the given site, and separate multiple sites with spaces.\n",
            "`\"...\"`: Match an exact phrase, which can contain spaces, e.g. \"exact phrase\".\n",
            "`-`: Exclude pages containing the term, e.g. `-advertisement`, and separate multiple terms with spaces.\n",
            "`-\"...\"`: Exclude pages containing the exact phrase, which can contain spaces.\n",
            "`lang:`: Restrict results to the give language codes, e.g. `lang:zh,en`.\n",
            "`after:` Restrict results to pages published after a data, e.g. `after:2025` or `after:2025-01-01`.\n",
            "`before:` Restrict results to pages published before a data, e.g. `before:2025` or `before:2025-01-01`.\n",
        ),
        input_schema: JsonSchema::object(&[
            ("query", JsonSchema::string("The search query, support `site:`, negative word like `-advertisement` and exact word `\"exact phrase\"`")),
            // oh, Into cannot const, so you need explicit construction of the std::range type
            ("count", JsonSchema::ranged_number("The number of results to return, between 1 and 50.", std::range::RangeInclusive{ start: 1, last: 50 })),
            ("original-question", JsonSchema::string("The user's original question that triggered the search, to improve query understanding.")),
            ("need-content", JsonSchema::bool("Whether to return page content in content.")),
        ], &["query"]),
    };

    type Input = WebSearchInput;
    async fn handle(ctx: &DispatchParameters<'_>, input: WebSearchInput) -> Result<Option<String>> {

        if input.query.trim().is_empty() {
            bail!("query cannot be empty");
        } else if input.query.chars().count() > 128 {
            bail!("query length exceeds length limit 128 characters");
        }
        // clippy wants !(1..=50).contains(&count) ??
        // the 3 points and parenthese is very annoying to read and write,
        // and the leading exclamation mark is direct evil to source code readers
        #[allow(clippy::manual_range_contains)]
        if let Some(count) = input.count && (count < 1 || count > 50) {
            bail!("count {} out of range, must be between 1 and 50", count);
        }
        if let Some(question) = &input.original_question {
            if question.trim().is_empty() {
                bail!("original-question cannot be empty");
            } else if question.chars().count() > 128 {
                bail!("original-question exceeds length limit 128 characters");
            }
        }
        let Some(api_key) = ctx.api_key.as_ref() else {
            println!("web search {}", input.query);
            bail!("missing api key for web search service");
        };
        if ctx.dry { return Ok(None); }

        let url = reqwest::Url::parse("https://api.deepseek.com/v1/tools/search")?;
        // unwrap: the new() include builder().build().unwrap()
        // but when will client build fail? seems related to tls and system configuration
        let client = reqwest::Client::new();
        let request = client
            .post(url)
            .header("content-type", "application/json")
            .bearer_auth(api_key)
            .json(&input).build()?;
        let response = client.execute(request).await.context("network error")?;

        let status = response.status();
        let response_body = response.text().await
            .with_context(|| format!("failed to read response body with status {}?", status))?;
        if let Err(e) = fs::write("web-search-response.json", &response_body) {
            println!("failed to write web-search-response.json: {}", e);
            println!("{}", response_body);
        }

        if !status.is_success() {
            bail!("response not success: {}: {}", status, response_body);
        }
        if response_body.is_empty() {
            bail!("response is empty?");
        }
        // no need to be strict on result shape, return raw text if failed to parse
        let Ok(search_results) = serde_json::from_str::<WebSearchResults>(&response_body) else {
            return Ok(Some(format!("---\nWeb search returned results with unexpected format.\n---\n{}", response_body.trim())));
        };

        let mut text_result = String::new();
        text_result.push_str("---\n");
        writeln!(&mut text_result, "Web search returned {} results for query {}.", search_results.results.len(), input.query)?;
        text_result.push_str("---\n");
        for item in search_results.results {
            // just format it to yaml
            writeln!(&mut text_result, "rerank-score: {}", item.rerank_score)?;
            writeln!(&mut text_result, "title: {}", normalize_text!(item.title))?;
            writeln!(&mut text_result, "url: {}", item.url)?;
            writeln!(&mut text_result, "snippet: {}", normalize_text!(item.snippet))?;
            writeln!(&mut text_result, "summary: {}", normalize_text!(item.summary))?;
            if input.need_content.unwrap_or(false) {
                let content = if item.content.len() > MAX_CONTENT_BYTES {
                    // don't forget char boundary! but when will this happen?
                    &item.content[..item.content.floor_char_boundary(MAX_CONTENT_BYTES)]
                } else {
                    &item.content[..]
                };
                writeln!(&mut text_result, "content: {}", normalize_text!(content))?;
            }
            text_result.push_str("info: {");
            if let Some(site_name) = item.site_name {
                write!(&mut text_result, " site-name: {},", site_name)?;
            }
            if let Some(date) = item.date {
                write!(&mut text_result, " date: {},", date)?;
            }
            writeln!(&mut text_result, " authority: {} }}", item.authority)?;
            text_result.push_str("---\n");
        }
        text_result.truncate(text_result.trim_ascii_end().len());
        Ok(Some(text_result))
    }
}

#[derive(Deserialize)]
pub struct WebFetchInput {
    url: String,
}
#[derive(Deserialize)]
struct WebFetchResult {
    title: String,
    content: String,
}
struct WebFetchTool;
impl Tool for WebFetchTool {

    const NAME: &str = "web-fetch";
    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: Self::NAME,
        description: "Retrieves a single web page and returns its main content.",
        input_schema: JsonSchema::object(&[
            ("url", JsonSchema::string("The page URL to fetch.")),
        ], &["url"]),
    };

    type Input = WebFetchInput;
    async fn handle(ctx: &DispatchParameters<'_>, input: WebFetchInput) -> Result<Option<String>> {

        if input.url.is_empty() {
            bail!("url cannot be empty");
        // encoded url should be ascii so can check byte length
        } else if input.url.len() > 8192 {
            bail!("url length exceeds length limit 8192 bytes");
        }

        let Some(api_key) = ctx.api_key.as_ref() else {
            bail!("missing api key for web fetch service");
        };
        if ctx.dry {
            println!("web fetch {}", input.url);
            return Ok(None);
        }

        let url = reqwest::Url::parse("https://api.deepseek.com/v1/tools/fetch")?;
        let client = reqwest::Client::new();
        let request = client
            .post(url)
            .header("content-type", "application/json")
            .bearer_auth(api_key)
            .json(&serde_json::json!({
                "url": input.url,
            }))
            .build()?;
        let response = client.execute(request).await.context("network error")?;

        let status = response.status();
        let response_body = response.text().await
            .with_context(|| format!("failed to read response body with status {}?", status))?;
        if let Err(e) = fs::write("/var/log/huan/web-fetch-response.json", &response_body) {
            println!("failed to write /var/log/huan/web-fetch-response.json: {}", e);
            println!("{}", response_body);
        }

        if !status.is_success() {
            bail!("response not success: {}: {}", status, response_body);
        }
        if response_body.is_empty() {
            bail!("response is empty?");
        }
        // no need to be strict on result shape, return raw text if failed to parse
        let Ok(fetch_result) = serde_json::from_str::<WebFetchResult>(&response_body) else {
            return Ok(Some(format!("---\nWeb fetch returned results with unexpected format.\n---\n{}", response_body.trim())));
        };
        let mut text_result = String::new();
        text_result.push_str("---\n");
        writeln!(&mut text_result, "Web fetch returned {} bytes of content", fetch_result.content.len())?;
        text_result.push_str("---\n");
        writeln!(&mut text_result, "title: {}\n", normalize_text!(fetch_result.title))?;
        let fetch_content = if fetch_result.content.len() > MAX_CONTENT_BYTES {
            // don't forget char boundary
            &fetch_result.content[..fetch_result.content.floor_char_boundary(MAX_CONTENT_BYTES)]
        } else {
            &fetch_result.content[..]
        };
        writeln!(&mut text_result, "content: {}", normalize_text!(fetch_content))?;

        text_result.truncate(text_result.trim_ascii_end().len());
        Ok(Some(text_result))
    }
}

// request.send -> response text boilerplates
async fn send_files_request(request: reqwest::RequestBuilder, action: &str) -> Result<String> {
    let response = request.send().await
        .with_context(|| format!("network error while trying to {}", action))?;
    let status = response.status();
    let response_body = response.text().await
        .with_context(|| format!("failed to read response body with status {}?", status))?;
    if !status.is_success() {
        bail!("response not success: {}: {}", status, response_body);
    } else if response_body.is_empty() {
        bail!("response is empty?");
    }
    Ok(response_body)
}

// DeepSeek Files API tools, upload, list, retrieve info and delete files.
// These use the OpenAI-compatible endpoints at https://api.deepseek.com/files.
// implementing these as tools and invoke with dummy tool-use message is simpler than
// dedicated commands and even automatically saves in persistant storage

// purpose values used in many validations
const DEEPSEEK_FILES_PURPOSES: &[Str] = &["user_data", "text_recognition", "rich_layout_recognition"];

// this is shared in upload and list command
#[derive(Deserialize)]
struct DeepseekFileEntry {
    id: String,
    bytes: u64,
    created_at: u64,
    filename: String,
    purpose: String,
    expires_at: Option<u64>,
}
fn write_deepseek_files_entry(builder: &mut String, entry: &DeepseekFileEntry) -> Result<()> {
    writeln!(builder, "id: {}", entry.id)?;
    writeln!(builder, "filename: {}", entry.filename)?;
    writeln!(builder, "bytes: {}", entry.bytes)?;
    writeln!(builder, "created-at: {} ({:?})", entry.created_at, DateTime::from_timestamp(entry.created_at as i64, 0))?;
    writeln!(builder, "purpose: {}", entry.purpose)?;
    if let Some(expires_at) = entry.expires_at {
        writeln!(builder, "expires-at: {} ({:?})", expires_at, DateTime::from_timestamp(expires_at as i64, 0))?;
    }
    Ok(())
}

#[derive(Deserialize)]
struct DeepseekFileUploadInput {
    path: String,
    purpose: Option<String>,
    #[serde(alias = "max-age", alias = "maxAge")]
    max_age: Option<usize>,
}
struct DeepseekFileUploadTool;
impl Tool for DeepseekFileUploadTool {

    const NAME: &str = "deepseek-files-upload";
    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: Self::NAME,
        description: "Upload a file. Use user_data for images, plain text, spreadsheets and ebooks; use text_recognition or rich_layout_recognition to parse documents such as PDF, Word and PowerPoint files.",
        input_schema: JsonSchema::object(&[
            ("path", JsonSchema::string("The path of the file to upload.")),
            ("purpose", JsonSchema::Base(JsonSchemaBase::StringLiteral {
                description: Some("What the file is for. No figures are given to the model with text_recognition, while rich_layout_recognition keeps text and figures together."),
                r#enum: DEEPSEEK_FILES_PURPOSES,
            })),
            ("max-age", JsonSchema::ranged_number(
                "Optional lifetime in seconds, between 3600 and 2592000 (1 hour to 30 days). Omit to keep the file permanently.",
                std::range::RangeInclusive{ start: 3600, last: 2_592_000 },
            )),
        ], &["path"]),
    };

    type Input = DeepseekFileUploadInput;
    async fn handle(ctx: &DispatchParameters<'_>, input: DeepseekFileUploadInput) -> Result<Option<String>> {

        if input.path.is_empty() {
            bail!("path cannot be empty");
        } else if let Some(purpose) = &input.purpose && !DEEPSEEK_FILES_PURPOSES.contains(&purpose.as_str()) {
            bail!("purpose {} not supported, must be one of {:?}", purpose, DEEPSEEK_FILES_PURPOSES);
        } else if let Some(max_age) = input.max_age && !(3600..=2_592_000).contains(&max_age) {
            bail!("max-age {} out of range, must be between 3600 and 2592000", max_age);
        }

        let file_path = ctx.workspace.join(&input.path);
        let file_path = fs::canonicalize(&file_path)
            .with_context(|| format!("failed to resolve path {}", file_path.display()))?;
        // allow out of workspace as this tool will be called by user made-up message not by external
        // if !file_path.starts_with(&ctx.workspace) { bail!("cannot upload file out of workspace"); }
        let file_metadata = fs::metadata(&file_path)
            .with_context(|| format!("failed to stat file {}", file_path.display()))?;
        if !file_metadata.is_file() {
            bail!("{} is not a regular file", file_path.display())
        }
        let filename = file_path.file_name().and_then(|name| name.to_str())
            .with_context(|| format!("invalid file name for {}", file_path.display()))?;
        if filename.len() > 512 {
            bail!("filename length exceeds limit 512 bytes");
        }

        let Some(api_key) = ctx.api_key.as_ref() else {
            bail!("missing api key for files api");
        };
        let content = fs::read(&file_path)
            .with_context(|| format!("failed to read file {}", file_path.display()))?;

        if ctx.dry {
            println!("will upload file {}, purpose {:?}, max-age {:?}", file_path.display(), input.purpose, input.max_age);
            return Ok(None);
        }

        let mut form = reqwest::multipart::Form::new();
        // send purpose before file field as required by the documents purpose
        // this thing accepts both &str and String but actually the &str must be &'static str
        form = form.text("purpose", input.purpose.as_deref().unwrap_or("user_data").to_string());
        if let Some(seconds) = input.max_age {
            form = form.text("expires_after[anchor]", "created_at");
            form = form.text("expires_after[seconds]", seconds.to_string());
        }
        form = form.part("file", reqwest::multipart::Part::bytes(content).file_name(filename.to_string()));

        // upload can take up to 10 minutes, parsing documents up to 2 more minutes
        let client = reqwest::Client::builder().timeout(Duration::from_secs(720)).build()?;
        let url = reqwest::Url::parse("https://api.deepseek.com/files")?;
        let request = client
            .post(url)
            .bearer_auth(api_key)
            .multipart(form);
        let response_body = send_files_request(request, "upload file").await?;

        let Ok(file) = serde_json::from_str::<DeepseekFileEntry>(&response_body) else {
            return Ok(Some(format!("---\nDeepseek Files API returned unexpected format.\n---\n{}", response_body.trim())));
        };
        let mut text_result = String::new();
        text_result.push_str("---\nFile uploaded\n---\n");
        write_deepseek_files_entry(&mut text_result, &file)?;

        // trim end inplace
        text_result.truncate(text_result.trim_ascii_end().len());
        Ok(Some(text_result))
    }
}

#[derive(Debug, Deserialize)]
struct DeepseekFilesListInput {
    after: Option<String>,
    limit: Option<usize>,
    order: Option<String>,
    purpose: Option<String>,
}
#[derive(Deserialize)]
struct DeepseekFilesListResult {
    data: Vec<DeepseekFileEntry>,
    first_id: Option<String>,
    last_id: Option<String>,
    has_more: bool,
}
struct DeepseekFilesListTool;
impl Tool for DeepseekFilesListTool {

    const NAME: &str = "deepseek-files-list";
    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: Self::NAME,
        description: "List files uploaded to the DeepSeek Files API, with optional paging, order and purpose filters.",
        input_schema: JsonSchema::object(&[
            ("after", JsonSchema::string("A file id cursor for pagination; returns files after this one.")),
            ("limit", JsonSchema::ranged_number("The number of files to return, between 1 and 1000.", std::range::RangeInclusive{ start: 1, last: 1000 })),
            ("order", JsonSchema::Base(JsonSchemaBase::StringLiteral {
                description: Some("Sort order by creation time, asc or desc, default to asc."),
                r#enum: &["asc", "desc"],
            })),
            ("purpose", JsonSchema::Base(JsonSchemaBase::StringLiteral {
                description: Some("Filter by purpose."),
                r#enum: DEEPSEEK_FILES_PURPOSES,
            })),
        ], &[]),
    };

    type Input = DeepseekFilesListInput;
    async fn handle(ctx: &DispatchParameters<'_>, input: DeepseekFilesListInput) -> Result<Option<String>> {

        if input.after.as_deref().is_some_and(|v| v.is_empty()) {
            bail!("after cannot be empty");
        } else if let Some(limit) = input.limit && (limit < 1 || limit > 1000) {
            bail!("limit {} out of range, must be between 1 and 1000", limit);
        } else if let Some(order) = input.order.as_deref() && !matches!(order, "asc" | "desc") {
            bail!("order {} not supported, must be asc or desc", order);
        } else if let Some(purpose) = input.purpose.as_deref() && !DEEPSEEK_FILES_PURPOSES.contains(&purpose) {
            bail!("purpose {} not supported, must be one of {:?}", purpose, DEEPSEEK_FILES_PURPOSES);
        }

        let Some(api_key) = ctx.api_key.as_ref() else {
            bail!("missing api key for files api");
        };
        if ctx.dry {
            println!("list files {:?}", input);
            return Ok(None);
        }

        let mut query = Vec::<(&str, String)>::new();
        if let Some(after) = &input.after { query.push(("after", after.clone())); }
        if let Some(limit) = input.limit { query.push(("limit", limit.to_string())); }
        if let Some(order) = &input.order { query.push(("order", order.clone())); }
        if let Some(purpose) = &input.purpose { query.push(("purpose", purpose.clone())); }

        let client = reqwest::Client::new();
        let url = reqwest::Url::parse("https://api.deepseek.com/files")?;
        let request = client
            .get(url)
            .query(&query)
            .bearer_auth(api_key);
        let response_body = send_files_request(request, "list files").await?;

        let Ok(file_list) = serde_json::from_str::<DeepseekFilesListResult>(&response_body) else {
            return Ok(Some(format!("---\nDeepseek Files API returned unexpected format.\n---\n{}", response_body.trim())));
        };
        let mut text_result = String::new();
        text_result.push_str("---\n");
        writeln!(&mut text_result, "Listed {} files, has-more: {}", file_list.data.len(), file_list.has_more)?;
        if let Some(first_id) = &file_list.first_id { writeln!(&mut text_result, "first-id: {}", first_id)?; }
        if let Some(last_id) = &file_list.last_id { writeln!(&mut text_result, "last-id: {}", last_id)?; }
        text_result.push_str("---\n");
        for file in &file_list.data {
            write_deepseek_files_entry(&mut text_result, file)?;
            text_result.push_str("---\n");
        }
        text_result.truncate(text_result.trim_ascii_end().len());
        Ok(Some(text_result))
    }
}

#[derive(Deserialize)]
struct DeepseekFileIdInput {
    #[serde(alias = "file-id", alias = "fileId")]
    file_id: String,
}
struct DeepseekFileInfoTool;
impl Tool for DeepseekFileInfoTool {

    const NAME: &str = "deepseek-files-info";
    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: Self::NAME,
        description: "Retrieve information about a file uploaded to the DeepSeek Files API.",
        input_schema: JsonSchema::object(&[
            ("file-id", JsonSchema::string("The id of the file, e.g. file-api-xxxxxxxxxxxxxxxx.")),
        ], &["file-id"]),
    };

    type Input = DeepseekFileIdInput;
    async fn handle(ctx: &DispatchParameters<'_>, input: DeepseekFileIdInput) -> Result<Option<String>> {

        if input.file_id.is_empty() {
            bail!("file-id cannot be empty");
        }
        let Some(api_key) = ctx.api_key.as_ref() else {
            bail!("missing api key for files api");
        };
        if ctx.dry {
            println!("retrieve file info {}", input.file_id);
            return Ok(None);
        }

        let client = reqwest::Client::new();
        let mut url = reqwest::Url::parse("https://api.deepseek.com/files")?;
        url.path_segments_mut().map_err(|_| anyhow::anyhow!("invalid files api url"))?.push(&input.file_id);
        let request = client
            .get(url)
            .bearer_auth(api_key);
        let response_body = send_files_request(request, "retrieve file info").await?;

        let Ok(file) = serde_json::from_str::<DeepseekFileEntry>(&response_body) else {
            return Ok(Some(format!("---\nDeepseek Files API returned unexpected format.\n---\n{}", response_body.trim())));
        };
        let mut text_result = String::new();
        text_result.push_str("---\nFile info\n---\n");
        write_deepseek_files_entry(&mut text_result, &file)?;

        text_result.truncate(text_result.trim_ascii_end().len());
        Ok(Some(text_result))
    }
}

#[derive(Deserialize)]
struct DeepseekFileDeleteResult {
    id: String,
    #[serde(default)]
    deleted: bool,
}
struct DeepseekFileDeleteTool;
impl Tool for DeepseekFileDeleteTool {

    const NAME: &str = "deepseek-files-delete";
    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: Self::NAME,
        description: "Delete a file uploaded to the DeepSeek Files API.",
        input_schema: JsonSchema::object(&[
            ("file-id", JsonSchema::string("The id of the file to delete, e.g. file-api-xxxxxxxxxxxxxxxx.")),
        ], &["file-id"]),
    };

    type Input = DeepseekFileIdInput;
    async fn handle(ctx: &DispatchParameters<'_>, input: DeepseekFileIdInput) -> Result<Option<String>> {

        if input.file_id.is_empty() {
            bail!("file-id cannot be empty");
        }
        let Some(api_key) = ctx.api_key.as_ref() else {
            bail!("missing api key for files api");
        };
        if ctx.dry {
            println!("delete file {}", input.file_id);
            return Ok(None);
        }

        let client = reqwest::Client::new();
        let mut url = reqwest::Url::parse("https://api.deepseek.com/files")?;
        url.path_segments_mut().map_err(|_| anyhow::anyhow!("invalid files api url"))?.push(&input.file_id);
        let request = client
            .delete(url)
            .bearer_auth(api_key);
        let response_body = send_files_request(request, "delete file").await?;

        let Ok(result) = serde_json::from_str::<DeepseekFileDeleteResult>(&response_body) else {
            return Ok(Some(format!("---\nDeepseek Files API returned unexpected format.\n---\n{}", response_body.trim())));
        };
        if result.deleted {
            Ok(Some(format!("Deleted file {}.", result.id)))
        } else {
            Ok(Some(format!("File {} was not deleted: {}", result.id, response_body.trim())))
        }
    }
}

pub struct DispatchParameters<'a> {
    pub workspace: &'a Path,
    // web search and fetch service api key
    pub api_key: Option<&'a str>,
    pub dry: bool,
    pub block: &'a ToolUseContentBlock,
}

// cannot dyn Tool without <Input=...>
// pub static ALL_TOOLS: &[&dyn Tool] = &[&ReadFileTool as &dyn Tool];
// pub static ALL_TOOLS: &[Box<dyn Tool>] = &[Box::new(ReadFileTool)];

// TODO retrieve execution metadata from concrete handle functions
macro_rules! declare_tools {
    ($($tool:ty,)+) => {
        pub static ALL_NAMES: &[&str] = &[
            $(
                <$tool>::NAME,
            )+
        ];
        pub static ALL_DEFINITIONS: &[&ToolDefinition] = &[
            $(
                <$tool>::DEFINITION,
            )+
        ];
        // errors returned as contentblock is going to return to model, errors returned in Err is unexpected error
        pub async fn dispatch(parameters: DispatchParameters<'_>) -> Result<Option<ToolResultContentBlock>> {
            let output = match parameters.block.name.as_str() {
                $(
                <$tool>::NAME => match serde_json::from_value(parameters.block.input.clone()) {
                    Ok(input) => match <$tool>::handle(&parameters, input).await {
                        // normal result is here
                        Ok(output) => output,
                        // let-else don't have e if you think that looks better
                        Err(e) => Some(format!("Error: {}", e)),
                    },
                    // let-else don't have e if you think that looks better
                    Err(e) => Some(format!("Error: failed to parse input: {}", e)),
                },
                )+
                other => bail!("you seems forget to add {} into dispatch function", other),
            };
            Ok(output.map(|value| ToolResultContentBlock{ id: parameters.block.id.clone(), value, metadata: Vec::new() }))
        }
    }
}
declare_tools!{
    ReadFileTool,
    WriteFileTool,
    EditFileTool,
    RunShellTool,
    WebSearchTool,
    WebFetchTool, 
    DeepseekFileUploadTool,
    DeepseekFilesListTool,
    DeepseekFileInfoTool,
    DeepseekFileDeleteTool,
}

#[cfg(test)]
mod tests {
    use super::*;

    static DUMMY_BLOCK: ToolUseContentBlock = ToolUseContentBlock{ id: String::new(), name: String::new(), input: serde_json::Value::Null };
    macro_rules! make_workspace_context { ($value:expr) => { DispatchParameters { workspace: Path::new($value), api_key: None, dry: false, block: &DUMMY_BLOCK } } }

    #[tokio::test]
    async fn test_read_file() {
        fs::write("/tmp/huan-test/test.txt", "line 1\nline 2\nline 3\nline 4\nline 5\n").expect("failed to write test file");

        let result = ReadFileTool::handle(
            &make_workspace_context!("/tmp/huan-test"),
            ReadFileInput { path: "test.txt".to_string(), limit: None, offset: None },
        ).await.expect("call failed").expect("call failed");
        assert_eq!(result, "---\nRead /tmp/huan-test/test.txt lines 1 to 5, end of file.\n---\nline 1\nline 2\nline 3\nline 4\nline 5");

        let result = ReadFileTool::handle(
            &make_workspace_context!("/tmp/huan-test"),
            ReadFileInput { path: "test.txt".to_string(), limit: Some(3), offset: None },
        ).await.expect("call failed").expect("call failed");
        assert_eq!(result, "---\nRead /tmp/huan-test/test.txt lines 1 to 3, did not reach end of file.\n---\nline 1\nline 2\nline 3");

        let result = ReadFileTool::handle(
            &make_workspace_context!("/tmp/huan-test"),
            ReadFileInput { path: "test.txt".to_string(), limit: Some(1), offset: Some(4) },
        ).await.expect("call failed").expect("call failed");
        // TODO this should reach
        assert_eq!(result, "---\nRead /tmp/huan-test/test.txt lines 5 to 5, did not reach end of file.\n---\nline 5");
    }

    #[tokio::test]
    async fn test_write_file() {
        let result = WriteFileTool::handle(
            &make_workspace_context!("/tmp/huan-test"),
            WriteFileInput { path: "new.txt".to_string(), content: "hello\nworld\n".to_string() },
        ).await.expect("call failed").expect("call failed");
        assert_eq!(result, "Write to /tmp/huan-test/new.txt with 12 bytes of content.");
        assert_eq!(fs::read_to_string("/tmp/huan-test/new.txt").expect("read failed"), "hello\nworld\n");

        let result = WriteFileTool::handle(
            &make_workspace_context!("/tmp/huan-test"),
            WriteFileInput { path: "sub/other.txt".to_string(), content: "abc".to_string() },
        ).await.expect("call failed").expect("call failed");
        assert_eq!(result, "Write to /tmp/huan-test/sub/other.txt with 3 bytes of content.");
        assert_eq!(fs::read_to_string("/tmp/huan-test/sub/other.txt").expect("read failed"), "abc");

        let err = WriteFileTool::handle(
            &make_workspace_context!("/tmp/huan-test"),
            WriteFileInput { path: "".to_string(), content: "x".to_string() },
        ).await.unwrap_err();
        assert_eq!(err.to_string(), "path cannot be empty");

        let err = WriteFileTool::handle(
            &make_workspace_context!("/tmp/huan-test"),
            WriteFileInput { path: "../escape.txt".to_string(), content: "x".to_string() },
        ).await.unwrap_err();
        assert!(err.to_string().contains("not allow parent path component '..'"));
    }

    // basic tests of edit tool is written by edit tool!
    #[tokio::test]
    async fn test_edit_file() {
        fs::write("/tmp/huan-test/edit.txt", "apple\nbanana\ncherry\n").expect("failed to write test file");

        let result = EditFileTool::handle(
            &make_workspace_context!("/tmp/huan-test"),
            EditFileInput { path: "edit.txt".to_string(), old_content: "banana".to_string(), new_content: "durian".to_string() },
        ).await.expect("call failed").expect("call failed");
        assert!(result.contains("Edit /tmp/huan-test/edit.txt"));
        assert!(result.contains("6 bytes"));
        assert!(result.contains("6 bytes"));
        assert_eq!(fs::read_to_string("/tmp/huan-test/edit.txt").expect("read failed"), "apple\ndurian\ncherry\n");

        let err = EditFileTool::handle(
            &make_workspace_context!("/tmp/huan-test"),
            EditFileInput { path: "edit.txt".to_string(), old_content: "missing".to_string(), new_content: "x".to_string() },
        ).await.unwrap_err();
        assert!(err.to_string().contains("old-content not found"));

        fs::write("/tmp/huan-test/dup.txt", "a\nb\na\n").expect("failed to write test file");
        let err = EditFileTool::handle(
            &make_workspace_context!("/tmp/huan-test"),
            EditFileInput { path: "dup.txt".to_string(), old_content: "a".to_string(), new_content: "x".to_string() },
        ).await.unwrap_err();
        assert!(err.to_string().contains("appear multiple times"));

        let err = EditFileTool::handle(
            &make_workspace_context!("/tmp/huan-test"),
            EditFileInput { path: "edit.txt".to_string(), old_content: "".to_string(), new_content: "x".to_string() },
        ).await.unwrap_err();
        assert_eq!(err.to_string(), "old-content cannot be empty");
    }

    #[tokio::test]
    async fn test_run_command() {
        let result = RunShellTool::handle(
            &make_workspace_context!("/tmp/huan-test"),
            RunShellInput { command: "echo hello".to_string(), description: "test".to_string() },
        ).await.expect("call failed").expect("call failed");
        assert!(result.contains("exit status: 0"));
        assert!(result.contains("stdout"));
        assert!(result.contains("hello"));

        let result = RunShellTool::handle(
            &make_workspace_context!("/tmp/huan-test"),
            RunShellInput { command: "echo warn >&2".to_string(), description: "test".to_string() },
        ).await.expect("call failed").expect("call failed");
        assert!(result.contains("STDERR"));
        assert!(result.contains("warn"));

        let err = RunShellTool::handle(
            &make_workspace_context!("/tmp/huan-test"),
            RunShellInput { command: "false".to_string(), description: "test".to_string() },
        ).await.expect("call failed").expect("call failed");
        assert!(err.contains("exit status: 1"));
    }
}
