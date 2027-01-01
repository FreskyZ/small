use std::fmt::Write as _;
use std::fs;
use std::time::Duration;
use anyhow::{bail, Result, Context as _};
use serde::{Deserialize, Serializer};
use serde::ser::SerializeMap as _;
use crate::logger::LogEvent;

use super::MAX_CONTENT_BYTES;
use super::schema::{ToolDefinition, JsonSchema, JsonSchemaBase};
use super::schema::{ToolRunContext, ToolResult, Tool};

// access web by search and fetch, and access deepseek files web api

// there are some similar operations after request send, collect them together,
// there are many different operations before request send, and request builder and
// form builder don't support inspection, so every tool need to build and log on their own
async fn send_request(
    ctx: &ToolRunContext<'_>,
    tool_name: &'static str,
    request: reqwest::RequestBuilder,
) -> Result<String>{
    let response = request.send().await.context("network error")?;
    let mut headers = Vec::new();
    for (name, value) in response.headers() {
        let name = name.as_str();
        match value.to_str() {
            Ok(value) => headers.push((name.to_string(), value.to_string())),
            Err(_) => ctx.logger.log(LogEvent::Other(
                format!("how do you make a header value tostrerror? {:?}", value.as_bytes())
            )),
        }
    }
    let status = response.status();
    let response_body = response.text().await
        .with_context(|| format!("failed to read response body with status {}?", status))?;
    if !status.is_success() {
        bail!("response not success: {}: {}", status, response_body);
    } else if response_body.is_empty() {
        bail!("response is empty?");
    }
    ctx.logger.log(LogEvent::ToolHttpResponse {
        tool_use_id: ctx.tool_use_id,
        name: tool_name,
        status: status.as_u16(),
        headers: &headers,
        response_body: &response_body,
    });
    Ok(response_body)
}

#[derive(Deserialize, Clone)]
pub struct WebSearchInput {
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

pub struct WebSearchTool;
impl Tool for WebSearchTool {

    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: "web-search",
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
        readonly: true,
    };
    type Input = WebSearchInput;
    async fn run(ctx: ToolRunContext<'_>, input: WebSearchInput) -> Result<ToolResult> {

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
            bail!("missing api key for web search service");
        };

        let url = reqwest::Url::parse("https://api.deepseek.com/v1/tools/search")?;
        let request_body = serde_json::to_value(input.clone())?;

        ctx.logger.log(LogEvent::ToolHttpRequest {
            tool_use_id: ctx.tool_use_id,
            name: Self::DEFINITION.name,
            url: url.as_str(),
            headers: &[("content-type", "application/json")],
            request_body: &request_body,
        });

        // already recorded tool use and request body, just return empty for dry run
        if ctx.dry { return Ok(ctx.make_empty_result()) }

        let client = reqwest::Client::new();
        let response = send_request(&ctx, Self::DEFINITION.name, client
            .post(url)
            .header("content-type", "application/json")
            .bearer_auth(api_key)
            .json(&request_body),
        ).await?;

        // no need to be strict on result shape, return raw text if failed to parse
        let Ok(search_results) = serde_json::from_str::<WebSearchResults>(&response) else {
            return Ok(ctx.make_text_result(format!(
                "---\nWeb search returned results with unexpected format.\n---\n{}", response.trim())));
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
        Ok(ctx.make_text_result(text_result))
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
pub struct WebFetchTool;
impl Tool for WebFetchTool {

    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: "web-fetch",
        description: "Retrieves a single web page and returns its main content.",
        input_schema: JsonSchema::object(&[
            ("url", JsonSchema::string("The page URL to fetch.")),
        ], &["url"]),
        readonly: true,
    };
    type Input = WebFetchInput;
    async fn run(ctx: ToolRunContext<'_>, input: WebFetchInput) -> Result<ToolResult> {

        if input.url.is_empty() {
            bail!("url cannot be empty");
        // encoded url should be ascii so can check byte length
        } else if input.url.len() > 8192 {
            bail!("url length exceeds length limit 8192 bytes");
        }
        let Some(api_key) = ctx.api_key.as_ref() else {
            bail!("missing api key for web fetch service");
        };

        let url = reqwest::Url::parse("https://api.deepseek.com/v1/tools/fetch")?;
        let request_body = serde_json::json!({ "url": input.url });

        ctx.logger.log(LogEvent::ToolHttpRequest {
            tool_use_id: ctx.tool_use_id,
            name: Self::DEFINITION.name,
            url: url.as_str(),
            headers: &[("content-type", "application/json")],
            request_body: &request_body,
        });
        if ctx.dry { return Ok(ctx.make_empty_result()) }

        let client = reqwest::Client::new();
        let response = send_request(&ctx, Self::DEFINITION.name, client
            .post(url)
            .header("content-type", "application/json")
            .bearer_auth(api_key)
            .json(&request_body),
        ).await?;

        // no need to be strict on result shape, return raw text if failed to parse
        let Ok(fetch_result) = serde_json::from_str::<WebFetchResult>(&response) else {
            return Ok(ctx.make_text_result(format!(
                "---\nWeb fetch returned results with unexpected format.\n---\n{}", response.trim())));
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
        Ok(ctx.make_text_result(text_result))
    }
}

// DeepSeek Files API tools, upload, list, retrieve info and delete files.
// These use the OpenAI-compatible endpoints at https://api.deepseek.com/files.
// implementing these as tools and invoke with dummy tool-use message is simpler than
// dedicated commands and even automatically saves in persistant storage

// purpose values used in many validations
const DEEPSEEK_FILES_PURPOSES: &[&str] = &["user_data", "text_recognition", "rich_layout_recognition"];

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
    writeln!(builder, "created-at: {} ({})", entry.created_at,
        jiff::Timestamp::from_second(i64::try_from(entry.created_at).unwrap_or(0)).unwrap_or_default())?;
    writeln!(builder, "purpose: {}", entry.purpose)?;
    if let Some(expires_at) = entry.expires_at {
        writeln!(builder, "expires-at: {} ({})", expires_at,
            jiff::Timestamp::from_second(i64::try_from(expires_at).unwrap_or(0)).unwrap_or_default())?;
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct DeepseekFileUploadInput {
    path: String,
    purpose: Option<String>,
    #[serde(alias = "max-age", alias = "maxAge")]
    max_age: Option<usize>,
}
pub struct DeepseekFileUploadTool;
impl Tool for DeepseekFileUploadTool {

    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: "deepseek-files-upload",
        description: concat!("Upload a file. Use user_data for images, plain text, spreadsheets and ebooks; ",
            "use text_recognition or rich_layout_recognition to parse documents such as PDF, Word and PowerPoint files."),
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
        readonly: false,
    };
    type Input = DeepseekFileUploadInput;
    async fn run(ctx: ToolRunContext<'_>, input: DeepseekFileUploadInput) -> Result<ToolResult> {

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
        let file_content = fs::read(&file_path).with_context(||
            format!("failed to read file {}", file_path.display())
        )?;

        let url = reqwest::Url::parse("https://api.deepseek.com/files")?;
        // cannot inspect into form builder, so you have to build one for log
        let log_request_body = serde_json::json!({
            "purpose": input.purpose.as_deref().unwrap_or("user_data"),
            "max-age": &input.max_age,
            "file": format!("(some {} bytes)", file_content.len()),
        });
        let mut form = reqwest::multipart::Form::new();
        // send purpose before file field as required by the documents purpose
        // this thing accepts both &str and String but actually the &str must be &'static str
        form = form.text("purpose", input.purpose.as_deref().unwrap_or("user_data").to_string());
        if let Some(seconds) = input.max_age {
            form = form.text("expires_after[anchor]", "created_at");
            form = form.text("expires_after[seconds]", seconds.to_string());
        }
        form = form.part("file", reqwest::multipart::Part::bytes(file_content).file_name(filename.to_string()));

        ctx.logger.log(LogEvent::ToolHttpRequest {
            tool_use_id: ctx.tool_use_id,
            name: Self::DEFINITION.name,
            url: url.as_str(),
            headers: &[],
            request_body: &log_request_body,
        });
        if ctx.dry { return Ok(ctx.make_empty_result()) }

        // upload can take up to 10 minutes, parsing documents up to 2 more minutes
        let client = reqwest::Client::builder().timeout(Duration::from_secs(720)).build()?;
        let response = send_request(
            &ctx,
            Self::DEFINITION.name,
            client.post(url).bearer_auth(api_key).multipart(form),
        ).await?;

        let Ok(file) = serde_json::from_str::<DeepseekFileEntry>(&response) else {
            return Ok(ctx.make_text_result(format!(
                "---\nDeepseek Files API returned unexpected format.\n---\n{}", response.trim(),
            )));
        };
        let mut text_result = String::new();
        text_result.push_str("---\nFile uploaded\n---\n");
        write_deepseek_files_entry(&mut text_result, &file)?;

        // trim end inplace
        text_result.truncate(text_result.trim_ascii_end().len());
        Ok(ctx.make_text_result(text_result))
    }
}

#[derive(Debug, Deserialize)]
pub struct DeepseekFilesListInput {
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
pub struct DeepseekFilesListTool;
impl Tool for DeepseekFilesListTool {

    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: "deepseek-files-list",
        description: "List files uploaded to the DeepSeek Files API, with optional paging, order and purpose filters.",
        input_schema: JsonSchema::object(&[
            ("after", JsonSchema::string("A file id cursor for pagination; returns files after this one.")),
            ("limit", JsonSchema::ranged_number(
                "The number of files to return, between 1 and 1000.",
                std::range::RangeInclusive{ start: 1, last: 1000 })),
            ("order", JsonSchema::Base(JsonSchemaBase::StringLiteral {
                description: Some("Sort order by creation time, asc or desc, default to asc."),
                r#enum: &["asc", "desc"],
            })),
            ("purpose", JsonSchema::Base(JsonSchemaBase::StringLiteral {
                description: Some("Filter by purpose."),
                r#enum: DEEPSEEK_FILES_PURPOSES,
            })),
        ], &[]),
        readonly: true,
    };
    type Input = DeepseekFilesListInput;
    async fn run(ctx: ToolRunContext<'_>, input: DeepseekFilesListInput) -> Result<ToolResult> {

        // clippy wants !(1..=1000).contains(&count)
        // the dots and parenthese is very annoying to read and write,
        // and the leading exclamation mark is direct evil to source code readers
        #[allow(clippy::manual_range_contains)]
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

        let url = reqwest::Url::parse("https://api.deepseek.com/files")?;
        let mut query = Vec::<(&str, String)>::new();
        if let Some(after) = &input.after { query.push(("after", after.clone())); }
        if let Some(limit) = input.limit { query.push(("limit", limit.to_string())); }
        if let Some(order) = &input.order { query.push(("order", order.clone())); }
        if let Some(purpose) = &input.purpose { query.push(("purpose", purpose.clone())); }

        let log_request_body = serde_json::to_value(&query)?;
        ctx.logger.log(LogEvent::ToolHttpRequest {
            tool_use_id: ctx.tool_use_id,
            name: Self::DEFINITION.name,
            url: url.as_str(),
            headers: &[("content-type", "application/json")],
            request_body: &log_request_body,
        });
        if ctx.dry { return Ok(ctx.make_empty_result()) }

        let client = reqwest::Client::new();
        let response = send_request(&ctx, Self::DEFINITION.name, client
            .get(url)
            .query(&query)
            .bearer_auth(api_key),
        ).await?;

        let Ok(file_list) = serde_json::from_str::<DeepseekFilesListResult>(&response) else {
            return Ok(ctx.make_text_result(
                format!("---\nDeepseek Files API returned unexpected format.\n---\n{}", response.trim())));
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
        Ok(ctx.make_text_result(text_result))
    }
}

#[derive(Deserialize)]
pub struct DeepseekFileIdInput {
    #[serde(alias = "file-id", alias = "fileId")]
    file_id: String,
}
pub struct DeepseekFileInfoTool;
impl Tool for DeepseekFileInfoTool {

    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: "deepseek-files-info",
        description: "Retrieve information about a file uploaded to the DeepSeek Files API.",
        input_schema: JsonSchema::object(&[
            ("file-id", JsonSchema::string("The id of the file, e.g. file-api-xxxxxxxxxxxxxxxx.")),
        ], &["file-id"]),
        readonly: true,
    };
    type Input = DeepseekFileIdInput;
    async fn run(ctx: ToolRunContext<'_>, input: DeepseekFileIdInput) -> Result<ToolResult> {

        if input.file_id.is_empty() {
            bail!("file-id cannot be empty");
        }
        let Some(api_key) = ctx.api_key.as_ref() else {
            bail!("missing api key for files api");
        };

        let mut url = reqwest::Url::parse("https://api.deepseek.com/files")?;
        url.path_segments_mut().map_err(|_| anyhow::anyhow!("invalid files api url"))?.push(&input.file_id);

        ctx.logger.log(LogEvent::ToolHttpRequest {
            tool_use_id: ctx.tool_use_id,
            name: Self::DEFINITION.name,
            url: url.as_str(),
            headers: &[],
            request_body: &serde_json::json!(null),
        });
        if ctx.dry { return Ok(ctx.make_empty_result()) }
        
        let client = reqwest::Client::new();
        let response = send_request(
            &ctx,
            Self::DEFINITION.name,
            client.get(url).bearer_auth(api_key),
        ).await?;

        let Ok(file) = serde_json::from_str::<DeepseekFileEntry>(&response) else {
            return Ok(ctx.make_text_result(format!(
                "---\nDeepseek Files API returned unexpected format.\n---\n{}", response.trim())));
        };
        let mut text_result = String::new();
        text_result.push_str("---\nFile info\n---\n");
        write_deepseek_files_entry(&mut text_result, &file)?;

        text_result.truncate(text_result.trim_ascii_end().len());
        Ok(ctx.make_text_result(text_result))
    }
}

#[derive(Deserialize)]
struct DeepseekFileDeleteResult {
    id: String,
    #[serde(default)]
    deleted: bool,
}
pub struct DeepseekFileDeleteTool;
impl Tool for DeepseekFileDeleteTool {

    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: "deepseek-files-delete",
        description: "Delete a file uploaded to the DeepSeek Files API.",
        input_schema: JsonSchema::object(&[
            ("file-id", JsonSchema::string("The id of the file to delete, e.g. file-api-xxxxxxxxxxxxxxxx.")),
        ], &["file-id"]),
        readonly: false,
    };
    type Input = DeepseekFileIdInput;
    async fn run(ctx: ToolRunContext<'_>, input: DeepseekFileIdInput) -> Result<ToolResult> {

        if input.file_id.is_empty() {
            bail!("file-id cannot be empty");
        }
        let Some(api_key) = ctx.api_key.as_ref() else {
            bail!("missing api key for files api");
        };

        let mut url = reqwest::Url::parse("https://api.deepseek.com/files")?;
        url.path_segments_mut().map_err(|_| anyhow::anyhow!("invalid files api url"))?.push(&input.file_id);

        ctx.logger.log(LogEvent::ToolHttpRequest {
            tool_use_id: ctx.tool_use_id,
            name: Self::DEFINITION.name,
            url: url.as_str(),
            headers: &[],
            request_body: &serde_json::json!(null),
        });
        if ctx.dry { return Ok(ctx.make_empty_result()) }
    
        let client = reqwest::Client::new();
        let response = send_request(
            &ctx, 
            Self::DEFINITION.name,
            client.delete(url).bearer_auth(api_key),
        ).await?;

        let Ok(result) = serde_json::from_str::<DeepseekFileDeleteResult>(&response) else {
            return Ok(ctx.make_text_result(
                format!("---\nDeepseek Files API returned unexpected format.\n---\n{}", response.trim())));
        };
        if result.deleted {
            Ok(ctx.make_text_result(format!("Deleted file {}.", result.id)))
        } else {
            Ok(ctx.make_text_result(format!("File {} was not deleted: {}", result.id, response.trim())))
        }
    }
}
