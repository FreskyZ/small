use anyhow::Result;
use crate::agent::AgentContext;
use crate::session::{ContentBlock, Message, MessageId, Role, ToolResult, ToolResultContentBlock, ToolUse};
use schema::{Tool, ToolRunContext, ToolRunResult, JsonSchema};
pub use schema::ToolDefinition; // why can you use ToolDefinition variables when it is not reexported and schema is not pub?

// tool definitions and handlers

mod schema;
mod fs;
mod shell;
mod web_access;
mod more_fs;

#[cfg(test)]
mod tests;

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
const SEARCH_TOOLS_DEFINITION: &ToolDefinition = &ToolDefinition {
    name: "search_tools",
    description: "Search the tool catalog for tools that can help with the user's request.",
    input_schema: JsonSchema::object(&[
        ("query", JsonSchema::string("search query")),
    ], &["query"]),
};
#[derive(serde::Deserialize)]
struct SearchToolsInput {
    query: String,
}
fn search_tools(ctx: &AgentContext, tool_use_id: String, input: SearchToolsInput) -> ToolResult {
    // try simply search each keywords by name or description str.contains
    // it seems work for now, good, read keyword matches write tool,
    // change to tooldefinition.keywords instead of match .description if this is really useful in future
    let keywords = input.query.split_ascii_whitespace().collect::<Vec<_>>();
    let candidates = ctx.request_config.tools.iter().filter(|t| !t.state.is_loaded()).collect::<Vec<_>>();
    if candidates.is_empty() {
        return ToolResult::text(tool_use_id, "All tools loaded, no tool to search.".to_string());
    }
    let matches = candidates.into_iter()
        .filter(|t| keywords.iter().any(|k| t.definition.name.contains(k))
            || keywords.iter().any(|k| t.definition.description.contains(k)))
        .map(|t| ToolResultContentBlock::ToolReference { name: t.definition.name.to_string() }).collect();
    ToolResult { id: tool_use_id, content: matches, metadata: Vec::new() }
}

macro_rules! declare_tools {
    ($($tool:ty,)+) => {
        pub static ALL_DEFINITIONS: &[&ToolDefinition] = &[
            $(
                <$tool>::DEFINITION,
            )+
            SEARCH_TOOLS_DEFINITION,
        ];
        async fn dispatch(ctx: ToolRunContext<'_>, name: &str, input: &serde_json::Value) -> Option<ToolRunResult> {
            match name {
                $(
                    name if name == <$tool>::DEFINITION.name => match serde_json::from_value(input.clone()) {
                        Ok(input) => match <$tool>::run(ctx, input).await {
                            // normal result is here
                            Ok(result) => result,
                            // let-else don't have e if you think that looks better
                            Err(e) => Some(ToolRunResult::text(format!("Error: {}", e))),
                        },
                        // let-else don't have e if you think that looks better
                        Err(e) => Some(ToolRunResult::text(format!("Error: failed to parse input: {}", e))),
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
    more_fs::DeepseekFileUploadTool,
    more_fs::DeepseekFilesListTool,
    more_fs::DeepseekFileInfoTool,
    more_fs::DeepseekFileDeleteTool,
}

pub async fn run(ctx: &AgentContext, blocks: &[&ToolUse]) -> Result<Option<Message>> {

    let search_tools_results = blocks.iter()
        .filter(|b| b.name == SEARCH_TOOLS_DEFINITION.name)
        .map(|block| match serde_json::from_value(block.input.clone()) {
            Ok(input) => search_tools(ctx, block.id.clone(), input),
            Err(e) => ToolResult::text(block.id.clone(), format!("Error: failed to parse input: {}", e)),
        }).collect::<Vec<_>>();

    macro_rules! invoke_dispatch {
        ($block:expr) => {{
            let runcx = ToolRunContext{
                logger: ctx.logger.clone(),
                workspace: &ctx.workspace,
                api_key: Some(&ctx.api_key),
                dry: ctx.dry,
            };
            ctx.logger.log(LogEvent::ToolRunStart{ id: &$block.id, name: &$block.name, input: &$block.input });
            let result = dispatch(runcx, &$block.name, &$block.input).await;
            if let Some(result) = result {
                Some(ToolResult{ id: $block.id.clone(), content: r.content, metadata: r.metadata })
            } else {
                // TODO return dry display in Tool::run
                None
            }
            ctx.logger.log(LogEvent::ToolRunStart{ id: &$block.id, name: &$block.name, input: &$block.input });
            result.map(|r| ToolResult{ id: $block.id.clone(), content: r.content, metadata: r.metadata })
        }};
    }
    let mut sequence_results = Vec::new();
    for block in blocks.iter().filter(|b|
        // these are very long, if you change name to const associate they can matches!
        b.name == fs::WriteFileTool::DEFINITION.name
        || b.name == fs::EditFileTool::DEFINITION.name
        || b.name == shell::RunShellTool::DEFINITION.name)
    {
        sequence_results.push(invoke_dispatch!(block));
    }
    // oh, function without Result need join_all not try_join_all
    let parallel_results = futures::future::join_all(blocks.iter()
        .filter(|b| b.name != SEARCH_TOOLS_DEFINITION.name
            && b.name != fs::WriteFileTool::DEFINITION.name
            && b.name != fs::EditFileTool::DEFINITION.name
            && b.name != shell::RunShellTool::DEFINITION.name)
        .map(async |block| {
            invoke_dispatch!(block)
        })).await;

    let mut results = search_tools_results.into_iter()
        // flatten: Option is an Iterator, flat iterated item (inner value) into result iterator
        // I think this reduces readability when you stare at this and wonder where is the nested iterator
        .chain(sequence_results.into_iter().flatten())
        .chain(parallel_results.into_iter().flatten()).collect::<Vec<_>>();
    // recover order, not sure whether llm api require this, but this also improves readability
    results.sort_unstable_by_key(|r| blocks.iter().position(|b| b.id == r.id));

    if ctx.dry {
        // result is not none mean handler return before dry run return, maybe error
        for result in results {
            println!("tool return before dry: {}: {:?}", result.id, result.content);
        }
        return Ok(None);
    }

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
    }))
}
