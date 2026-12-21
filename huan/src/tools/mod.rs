use std::path::Path;
use anyhow::{bail, Result};

use crate::session::{ToolResultContentBlock, ToolUseContentBlock};

// tool definitions and handlers

mod schema;
mod fs;
mod shell;
mod web_access;
mod more_fs;

#[cfg(test)]
mod tests;

// arbitrary 100k length limit that arbitrarily used in many places
pub const MAX_CONTENT_BYTES: usize = 100_000;

pub struct DispatchParameters<'a> {
    pub workspace: &'a Path,
    // web search and fetch service api key
    pub api_key: Option<&'a str>,
    pub dry: bool,
    pub block: &'a ToolUseContentBlock,
}

// // cannot dyn Tool because they have different associate type and have associate const
// pub static ALL_TOOLS: &[&dyn Tool] = &[&ReadFileTool as &dyn Tool];
// pub static ALL_TOOLS: &[Box<dyn Tool>] = &[Box::new(ReadFileTool)];

// // to store implementations into type erased collection you need:
// // box<dyn fn>, pin<box<dyn future>> return type, *some* send and sync, for<'a> higher ranked lifetime, and a lazylock for static collection type
// pub static ALL_IMPLEMENTATIONS: LazyLock<HashMap<&str, Box<dyn for<'a> Fn(ToolRunContext<'a>, serde_json::Value) -> Pin<Box<dyn Future<Output = Result<ToolRunResult>> + Send>> + Send + Sync>>> = {};
// // so the good-old look-like-sync-code explicit match based dynamic dispatch is really easy to write and understand

macro_rules! declare_tools {
    ($($tool:ty,)+) => {
        use schema::Tool;

        pub static ALL_NAMES: &[&str] = &[
            $(
                <$tool>::NAME,
            )+
        ];
        pub static ALL_DEFINITIONS: &[&schema::ToolDefinition] = &[
            $(
                <$tool>::DEFINITION,
            )+
        ];
        // errors returned as contentblock is going to return to model, errors returned in Err is unexpected error
        pub async fn dispatch(parameters: DispatchParameters<'_>) -> Result<Option<ToolResultContentBlock>> {
            let runcx = schema::ToolRunContext {
                workspace: parameters.workspace,
                api_key: parameters.api_key,
                dry: parameters.dry,
            };
            let result = match parameters.block.name.as_str() {
                $(
                <$tool>::NAME => match serde_json::from_value(parameters.block.input.clone()) {
                    Ok(input) => match <$tool>::run(runcx, input).await {
                        // normal result is here
                        Ok(result) => result,
                        // let-else don't have e if you think that looks better
                        Err(e) => schema::ToolRunResult::from_value(format!("Error: {}", e)),
                    },
                    // let-else don't have e if you think that looks better
                    Err(e) => schema::ToolRunResult::from_value(format!("Error: failed to parse input: {}", e)),
                },
                )+
                other => bail!("you seems forget to add {} into dispatch function", other),
            };
            Ok(result.value.map(|value| ToolResultContentBlock{ id: parameters.block.id.clone(), value, metadata: result.metadata }))
        }
    }
}
declare_tools!{
    fs::ReadFileTool,
    fs::WriteFileTool,
    fs::EditFileTool,
    fs::BatchEditFileTool,
    shell::RunShellTool,
    web_access::WebSearchTool,
    web_access::WebFetchTool,
    more_fs::DeepseekFileUploadTool,
    more_fs::DeepseekFilesListTool,
    more_fs::DeepseekFileInfoTool,
    more_fs::DeepseekFileDeleteTool,
}
