use anyhow::Result;
use crate::agent::AgentContext;
use crate::logger::LogEvent;
use crate::session::{ContentBlock, Message, MessageId, Role, ToolResult, ToolResultContentBlock, ToolUse};

// tool definitions and handlers

mod schema;
mod fs;
mod shell;
mod web_access;

#[cfg(test)]
mod tests;

use schema::{Tool, ToolRunContext, JsonSchema};
// why can you use ToolDefinition variables when it was not reexported and schema was not pub?
pub use schema::ToolDefinition;

// arbitrary 100k length limit that arbitrarily used in many places
const MAX_CONTENT_BYTES: usize = 100_000;

// // cannot dyn Tool because they have different associate type and have associate const
// pub static ALL_TOOLS: &[&dyn Tool] = &[&ReadFileTool as &dyn Tool];
// pub static ALL_TOOLS: &[Box<dyn Tool>] = &[Box::new(ReadFileTool)];

// // to store implementations into type erased collection you need:
// // box<dyn fn>, pin<box<dyn future>> return type, *some* send and sync, for<'a> higher ranked lifetime, and a lazylock for static collection type
// pub static ALL_IMPLEMENTATIONS: LazyLock<HashMap<&str, Box<dyn for<'a> Fn(ToolRunContext<'a>, serde_json::Value) -> Pin<Box<dyn Future<Output = Result<ToolRunResult>> + Send>> + Send + Sync>>> = {};
// // so the good-old look-like-sync-code explicit match based dynamic dispatch is really easy to write and understand

// no category for this meta tool, so put it here
#[derive(serde::Deserialize)]
struct SearchToolsInput {
    query: String,
}
struct SearchToolsTool;
impl Tool for SearchToolsTool {
    const DEFINITION: &ToolDefinition = &ToolDefinition {
        name: "search_tools",
        description: "Search the tool catalog for tools that can help with the user's request.",
        input_schema: JsonSchema::object(&[
            ("query", JsonSchema::string("search query")),
        ], &["query"]),
        readonly: true,
    };
    type Input = SearchToolsInput;
    async fn run(ctx: ToolRunContext<'_>, input: Self::Input) -> Result<ToolResult> {
        // try simply search each keywords by name or description str.contains
        // it seems work for now, good, read keyword matches write tool,
        // change to tooldefinition.keywords instead of match .description if this is really useful in future
        let keywords = input.query.split_ascii_whitespace().collect::<Vec<_>>();
        let candidates = ctx.tools.iter().filter(|t| !t.state.is_loaded()).collect::<Vec<_>>();
        if candidates.is_empty() {
            anyhow::bail!("All tools loaded, no tool to search.");
        }
        let matches = candidates.into_iter()
            .filter(|t| keywords.iter().any(|k| t.definition.name.contains(k))
                || keywords.iter().any(|k| t.definition.description.contains(k)))
            .map(|t| ToolResultContentBlock::ToolReference { name: t.definition.name.to_string() }).collect();
        Ok(ctx.make_result(matches))
    }
}

macro_rules! declare_tools {
    ($($tool:ty,)+) => {
        pub static ALL_DEFINITIONS: &[&ToolDefinition] = &[
            $(
                <$tool>::DEFINITION,
            )+
        ];
        async fn dispatch(ctx: ToolRunContext<'_>, name: &str, input: &serde_json::Value) -> Result<ToolResult, String> {
            match name {
                $(
                    name if name == <$tool>::DEFINITION.name => match serde_json::from_value(input.clone()) {
                        Ok(input) => match <$tool>::run(ctx, input).await {
                            // normal result is here
                            Ok(result) => Ok(result),
                            // let-else don't have e if you think that looks better
                            Err(e) => Err(format!("Error: {}", e)),
                        },
                        // let-else don't have e if you think that looks better
                        // this is for schema error, json syntax error is rejected by assistant message receiving
                        // or session file parsing
                        Err(e) => Err(format!("Error: failed to parse input: {}", e)),
                    },
                )+
                _ => unreachable!("nowadays you need error in request builder to make unknown tool go to here"),
            }
        }
    }
}
declare_tools!{
    fs::ReadFileTool,
    fs::WriteFileTool,
    fs::EditFileTool,
    fs::GlobFileTool,
    fs::GrepFileTool,
    shell::RunShellTool,
    web_access::WebSearchTool,
    web_access::WebFetchTool,
    web_access::DeepseekFileUploadTool,
    web_access::DeepseekFilesListTool,
    web_access::DeepseekFileInfoTool,
    web_access::DeepseekFileDeleteTool,
    SearchToolsTool,
}

async fn run_once(ctx: &AgentContext, block: &ToolUse) -> ToolResult {
    let runcx = ToolRunContext{
        logger: ctx.logger.clone(),
        workspace: &ctx.workspace,
        api_key: Some(&ctx.api_key),
        dry: ctx.dry,
        tools: &ctx.request_config.tools,
        tool_use_id: &block.id,
    };
    ctx.logger.log(LogEvent::ToolRunStart(block));
    let result = match dispatch(runcx, &block.name, &block.input).await {
        Ok(result) => result,
        Err(error) => ToolResult {
            id: block.id.clone(),
            content: vec![ToolResultContentBlock::Text { value: error }],
            metadata: Vec::new(),
        },
    };
    ctx.logger.log(LogEvent::ToolRunEnd(&result));
    result
}

pub async fn run(ctx: &AgentContext, blocks: &[&ToolUse]) -> Result<Option<Message>> {

    let mut results = Vec::new();
    // unwrap: can you send an invalid tool name here?
    if blocks.iter().any(|b| !ALL_DEFINITIONS.iter().find(|d| d.name == b.name).unwrap().readonly) {
        // if any non readonly, run all in sequence
        for block in blocks {
            results.push(run_once(ctx, block).await);
        }
    } else {
        // else run all in parallel
        results = futures::future::join_all(blocks.iter().map(|block| run_once(ctx, block))).await;
    }
    // recover order, not sure whether llm api require this, but this also improves readability
    results.sort_unstable_by_key(|r| blocks.iter().position(|b| b.id == r.id));

    // do not create new message with dry run
    if ctx.dry { return Ok(None) }

    let current_message = ctx.messages.get(*ctx.thread.last().unwrap()).unwrap();
    let result_message_id = if current_message.role.is_user() {
        // magically assign current message id to result message for incomplete tool-result message
        // so that can process in memory state in later mutate stage, while results in a duplicate id
        // in text representation which will cause validation error if you forget to manually merge them
        current_message.id
    } else {
        // if you can always maintain session.messages max index == max message id, use this is enough for new id
        MessageId::new(ctx.messages.sparse_length()).unwrap()
    };
    Ok(Some(Message {
        id: result_message_id,
        parent_id: Some(current_message.id),
        system_message_ids: Vec::new(),
        role: Role::User,
        content: results.into_iter().map(ContentBlock::ToolResult).collect(),
        request_config: None,
        response_metadata: None,
        stop: false,
    }))
}
