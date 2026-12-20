use std::fmt::Write as _;
use std::fs;
use anyhow::{bail, Result, Context as _};
use serde::{Deserialize, Serializer};
use serde::ser::SerializeMap as _;

use super::MAX_CONTENT_BYTES;
use super::schema::{ToolDefinition, JsonSchema};
use super::schema::{ToolRunContext, ToolRunResult, Tool};

// access web by search and fetch

#[derive(Deserialize)]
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
    async fn handle(ctx: ToolRunContext<'_>, input: WebSearchInput) -> Result<ToolRunResult> {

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
        if ctx.dry { return Ok(ToolRunResult::dry()); }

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
            return Ok(ToolRunResult::from_value(
                format!("---\nWeb search returned results with unexpected format.\n---\n{}", response_body.trim())));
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
        Ok(ToolRunResult::from_value(text_result))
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

    const NAME: &str = "web-fetch";
    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: Self::NAME,
        description: "Retrieves a single web page and returns its main content.",
        input_schema: JsonSchema::object(&[
            ("url", JsonSchema::string("The page URL to fetch.")),
        ], &["url"]),
    };

    type Input = WebFetchInput;
    async fn handle(ctx: ToolRunContext<'_>, input: WebFetchInput) -> Result<ToolRunResult> {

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
            return Ok(ToolRunResult::dry());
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
            return Ok(ToolRunResult::from_value(
                format!("---\nWeb fetch returned results with unexpected format.\n---\n{}", response_body.trim())));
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
        Ok(ToolRunResult::from_value(text_result))
    }
}
