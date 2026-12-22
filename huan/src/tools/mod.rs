use std::path::Path;
use anyhow::Result;
use crate::session::{ContentBlock, Message, MessageId, Messages, Role};
use crate::session::{ToolResultContentBlock, ToolUseContentBlock};

use schema::{Tool, ToolRunContext, ToolRunResult};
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

macro_rules! declare_tools {
    ($($tool:ty,)+) => {
        pub static ALL_DEFINITIONS: &[&ToolDefinition] = &[
            $(
                <$tool>::DEFINITION,
            )+
        ];
        async fn dispatch(ctx: ToolRunContext<'_>, name: &str, input: &serde_json::Value) -> ToolRunResult {
            match name {
                $(
                    name if name == <$tool>::DEFINITION.name => match serde_json::from_value(input.clone()) {
                        Ok(input) => match <$tool>::run(ctx, input).await {
                            // normal result is here
                            Ok(result) => result,
                            // let-else don't have e if you think that looks better
                            Err(e) => ToolRunResult::from_value(format!("Error: {}", e)),
                        },
                        // let-else don't have e if you think that looks better
                        Err(e) => ToolRunResult::from_value(format!("Error: failed to parse input: {}", e)),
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
    shell::RunShellTool,
    web_access::WebSearchTool,
    web_access::WebFetchTool,
    more_fs::DeepseekFileUploadTool,
    more_fs::DeepseekFilesListTool,
    more_fs::DeepseekFileInfoTool,
    more_fs::DeepseekFileDeleteTool,
}

pub struct ToolStepContext<'a> {
    pub workspace: &'a Path,
    pub messages: &'a Messages,
    // currently all these web services use api key
    pub api_key: Option<&'a str>,
    pub dry: bool,
    pub thread: &'a [MessageId],
}

pub async fn run(ctx: ToolStepContext<'_>, blocks: &[&ToolUseContentBlock]) -> Result<Option<Message>> {

    // oh, non-return-Result function need join_all not try_join_all
    let results = futures::future::join_all(blocks.into_iter().map(async |block| {
        let runcx = ToolRunContext{ workspace: ctx.workspace, api_key: ctx.api_key, dry: ctx.dry };
        let result = dispatch(runcx, &block.name, &block.input).await;
        result.value.map(|value| ToolResultContentBlock{ id: block.id.clone(), value, metadata: result.metadata })
    })).await;
    
    if ctx.dry {
        // result is not none mean handler return before dry run return, likely error, may be early return success
        results.into_iter().filter_map(|r| r).for_each(|r| println!("tool return before dry: {}: {}", r.id, r.value));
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
        MessageId::new(ctx.messages.len()).unwrap()
    };
    Ok(Some(Message {
        id: result_message_id,
        parent_id: Some(current_message.id),
        system_message_ids: Vec::new(),
        role: Role::User,
        content: results.into_iter().filter_map(|x| x).map(ContentBlock::ToolResult).collect(),
        request_config: None,
        response_metadata: None,
    }))
}
