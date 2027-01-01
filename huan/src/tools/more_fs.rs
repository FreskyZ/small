use std::fmt::Write as _;
use std::fs;
use std::time::Duration;
use anyhow::{bail, Result, Context as _};
use serde::Deserialize;

use super::schema::{ToolDefinition, JsonSchema, JsonSchemaBase};
use super::schema::{ToolRunContext, ToolResult, Tool};

// files-api is a confusing name, so to make it distinguishable with tools::fs, call this...
// ...more fs!
// see docs/files-api.md for usage of tools defined in this module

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
        let content = fs::read(&file_path)
            .with_context(|| format!("failed to read file {}", file_path.display()))?;

        if ctx.dry {
            return Ok(ctx.make_text_result(format!(
                "will upload file {}, purpose {:?}, max-age {:?}",
                file_path.display(), input.purpose, input.max_age,
            )));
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
            return Ok(ctx.make_text_result(format!(
                "---\nDeepseek Files API returned unexpected format.\n---\n{}", response_body.trim(),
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
        if ctx.dry {
            return Ok(ctx.make_text_result(format!("list files {:?}", input)));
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
            return Ok(ctx.make_text_result(
                format!("---\nDeepseek Files API returned unexpected format.\n---\n{}", response_body.trim())));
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
        if ctx.dry {
            return Ok(ctx.make_text_result(format!("retrieve file info {}", input.file_id)));
        }

        let client = reqwest::Client::new();
        let mut url = reqwest::Url::parse("https://api.deepseek.com/files")?;
        url.path_segments_mut().map_err(|_| anyhow::anyhow!("invalid files api url"))?.push(&input.file_id);
        let request = client
            .get(url)
            .bearer_auth(api_key);
        let response_body = send_files_request(request, "retrieve file info").await?;

        let Ok(file) = serde_json::from_str::<DeepseekFileEntry>(&response_body) else {
            return Ok(ctx.make_text_result(format!(
                "---\nDeepseek Files API returned unexpected format.\n---\n{}", response_body.trim())));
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
        if ctx.dry {
            return Ok(ctx.make_text_result(format!("delete file {}", input.file_id)));
        }

        let client = reqwest::Client::new();
        let mut url = reqwest::Url::parse("https://api.deepseek.com/files")?;
        url.path_segments_mut().map_err(|_| anyhow::anyhow!("invalid files api url"))?.push(&input.file_id);
        let request = client
            .delete(url)
            .bearer_auth(api_key);
        let response_body = send_files_request(request, "delete file").await?;

        let Ok(result) = serde_json::from_str::<DeepseekFileDeleteResult>(&response_body) else {
            return Ok(ctx.make_text_result(
                format!("---\nDeepseek Files API returned unexpected format.\n---\n{}", response_body.trim())));
        };
        if result.deleted {
            Ok(ctx.make_text_result(format!("Deleted file {}.", result.id)))
        } else {
            Ok(ctx.make_text_result(format!("File {} was not deleted: {}", result.id, response_body.trim())))
        }
    }
}
