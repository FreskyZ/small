use std::fs;
use std::path::{Path, PathBuf};
use anyhow::{Context as _, Result, bail};
use serde::ser::SerializeMap;
use crate::logger::Logger;
use crate::session::{ContentBlock, Message, MessageId, Messages, Thinking, ToolResultContentBlock};
use crate::cortex::FileContent;
use crate::tools::{ALL_DEFINITIONS, ToolDefinition};

// detailed logics for agent loop
// // although I'd like to keep them in main.rs, but main.rs's separate file unit test module
// // is src/tests.rs, which is kind of confusion compare to agent.rs's unit test module agent/tests.rs

#[cfg(test)]
mod tests;

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum ToolState {
    NotLazy,
    LazyNotLoaded,
    // is initially deferred but loaded by tool-add or tool-ref
    // difference is tool-add is initial state of a turn, tool-ref may happen inside a turn
    LazyLoaded,
}
impl ToolState {
    pub fn is_lazy(self) -> bool {
        matches!(self, Self::LazyLoaded | Self::LazyNotLoaded)
    }
    pub fn is_loaded(self) -> bool {
        matches!(self, Self::NotLazy | Self::LazyLoaded)
    }
}

// this is very small and can copy
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct ToolAndState {
    pub definition: &'static ToolDefinition,
    pub state: ToolState,
}
// no need for description and input schema in this serialization
impl serde::Serialize for ToolAndState {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: serde::Serializer {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("name", self.definition.name)?;
        map.serialize_entry("state", match self.state {
            ToolState::NotLazy => "not-lazy",
            ToolState::LazyLoaded => "lazy-not-loaded",
            ToolState::LazyNotLoaded => "lazy-loaded",
        })?;
        map.end()
    }
}

// filled version of crate::session::RequestConfig
#[derive(Debug, PartialEq, Clone, serde::Serialize)]
pub struct RequestConfig {
    pub model: String,
    pub thinking: Thinking,
    pub title_suggestion: bool,
    pub tools: Vec<ToolAndState>,
}
pub struct AgentContext {
    pub logger: Logger,
    pub base_url: String,
    pub api_key: String,
    pub dry: bool,
    pub session_text: String,
    pub workspace: PathBuf,
    pub messages: Messages,
    pub thread: Vec<MessageId>,
    pub request_config: RequestConfig,
    pub inline_files: Vec<FileContent>,
}
impl AgentContext {
    pub fn current_message(&self) -> &Message {
        // unwrap: thread is not empty
        // unwrap: id in thread all comes from real message object's id
        self.messages.get(*self.thread.last().unwrap()).unwrap()
    }
}

pub fn get_thread(messages: &Messages, indicate_message_id: Option<usize>, fork_message_id: Option<usize>) -> Result<Vec<MessageId>> {

    let thread_tail = if let Some(message_id) = fork_message_id {
        let Some(message_id) = MessageId::new(message_id) else { bail!("invalid message id {}", message_id) };
        let Some(message) = messages.get(message_id) else { bail!("fork message id {} not found", message_id) };
        // input message id may be a system message
        if message.role.is_system() || message.is_complete_turn() {
            bail!("fork message id must be user message or incomplete assistant message");
        }
        // and the current known segment of thread is the message id
        vec![message_id]
    } else {
        // remainings: (node: message id, path: message id[])[]
        let mut remainings = if let Some(message_id) = indicate_message_id {
            let Some(message_id) = MessageId::new(message_id) else { bail!("invalid message id {}", message_id) };
            let Some(message) = messages.get(message_id) else { bail!("message id {} not found", message_id) };
            // input message id may be a system message
            if message.role.is_system() { bail!("cannot select a system message"); }
            vec![(message_id, vec![message_id])]
        } else {
            // don't forget to exclude system message, and assistant message must have parent id, so filter by is user
            messages.iter().filter(|m| m.role.is_user() && m.parent_id.is_none()).map(|m| (m.id, vec![m.id])).collect()
        };
        let mut candidates = Vec::new();
        while let Some((node, path)) = remainings.pop() {
            let mut has_child = false;
            for child in messages.iter().filter(|m| m.parent_id == Some(node)) {
                has_child = true;
                let mut child_path = path.clone();
                child_path.push(child.id);
                remainings.push((child.id, child_path));
            }
            if !has_child {
                // unwrap: node is always valid
                let message = messages.get(node).unwrap();
                // walk though message tree start from non-system message will not result in system message
                if !message.is_complete_turn() { candidates.push(path); }
            }
        }
        let given = if indicate_message_id.is_some() { " given thread indicator message id" } else { "" };
        if candidates.is_empty() {
            bail!("cannot determine which thread to run{} because all threads are completed", given);
        } else if candidates.len() > 1 {
            println!("candidate threads:");
            candidates.iter().for_each(|t| println!("  {}", t.iter().map(|id| id.to_string()).collect::<Vec<_>>().join("<")));
            bail!("cannot determine which thread to run{} because multiple threads are incompleted", given);
        }
        candidates.pop().unwrap() // unwrap: validated length
    };

    // thread_tail is not empty because branch 1 must have 1 element,
    // branch 2 data get from remainings path, which path start from length 1 and will only append
    let mut thread = messages.ancestors(thread_tail[0]).map(|m| m.id).collect::<Vec<_>>();
    thread.reverse();
    // don't forget ancestors iterator include the input message id
    thread.extend(thread_tail.into_iter().skip(1));
    Ok(thread)
}

pub fn get_request_config(messages: &Messages, thread: &[MessageId]) -> Result<RequestConfig> {

    let mut tools = Vec::new();
    let mut model = "deepseek-flash";
    let mut thinking = Thinking::default();
    let mut title_suggestion = false;
    for &message_id in thread {
        // unwrap: thread message id are all valid
        let message = messages.get(message_id).unwrap();
        let Some(request_config) = &message.request_config else { continue };

        if message.id == thread[0] {
            const EMPTY: &Vec<String> = &Vec::new();
            for (tool_name, state) in request_config.tool_names.as_ref()
                .unwrap_or(EMPTY).iter().map(|n| (n.as_str(), ToolState::NotLazy))
                .chain(request_config.lazy_tool_names.as_ref()
                .unwrap_or(EMPTY).iter().map(|n| (n.as_str(), ToolState::LazyNotLoaded)))
            {
                let Some(&definition) = ALL_DEFINITIONS.iter().find(|t| t.name == tool_name) else {
                    bail!("message[{}]: unknown tool name {}", message.id, tool_name);
                };
                tools.push(ToolAndState{ definition, state });
            }
            // validated root user message's system messages don't have tool-add block
        } else {
            if request_config.tool_names.is_some() || request_config.lazy_tool_names.is_some() {
                bail!("message[{}]: cannot set tool list in the middle of a thread", message.id);
            }
            for &system_message_id in &message.system_message_ids {
                let system_message = messages.get(system_message_id).unwrap();
                for block in &system_message.content {
                    if let ContentBlock::ToolAddition{ name } = block {
                        let Some(tool_state) = tools.iter_mut().find(|t| t.definition.name == name) else {
                            bail!("message[{}]: system message {} added tool name {} not found",
                                message.id, system_message_id, name);
                        };
                        match tool_state.state {
                            ToolState::NotLazy => bail!(
                                "message[{}]: system message {} added tool name {} is not lazy",
                                message.id, system_message_id, name),
                            ToolState::LazyLoaded => bail!(
                                "message[{}]: system message {} added tool name {} is lazy but already loaded",
                                message.id, system_message_id, name),
                            ToolState::LazyNotLoaded => tool_state.state = ToolState::LazyLoaded,
                        }
                    }
                }
            }
            for (block_index, block) in message.content.iter().enumerate() {
                if let ContentBlock::ToolResult(result) = block {
                    for (block_index2, block) in result.content.iter().enumerate() {
                        if let ToolResultContentBlock::ToolReference { name } = block {
                            let Some(tool_state) = tools.iter_mut().find(|t| t.definition.name == name) else {
                                bail!("message[{}].content[{}].content[{}]: tool-ref name {} not found",
                                    message.id, block_index, block_index2, name);
                            };
                            match tool_state.state {
                                ToolState::NotLazy => bail!(
                                    "message[{}].content[{}].content[{}]: tool-ref name {} is not lazy",
                                    message.id, block_index, block_index2, name),
                                ToolState::LazyLoaded => bail!(
                                    "message[{}].content[{}].content[{}]: tool-ref name {} is lazy but already loaded",
                                    message.id, block_index, block_index2, name),
                                ToolState::LazyNotLoaded => tool_state.state = ToolState::LazyLoaded,
                            }
                        }
                    }
                }
            }
        }

        if let Some(modified_model) = &request_config.model {
            model = modified_model;
        }
        if let Some(modified_thinking) = request_config.thinking {
            if message.id != thread[0]
                && thinking.enabled() != modified_thinking.enabled()
                && message.content.iter().any(|c| c.is_tool_result())
            {
                bail!("message[{}]: cannot change thinking switch in the middle of a turn", message.id);
            }
            thinking = modified_thinking;
        }
        // only use title suggestion for first message in a thread and when no tool (general chat)
        if thread.len() == 1 && tools.is_empty() && request_config.title_suggestion {
            title_suggestion = true;
        }
    }
    Ok(RequestConfig {
        model: model.to_string(),
        thinking,
        tools,
        title_suggestion,
    })
}

pub fn prepare_attachment_blocks(messages: &Messages, workspace: &Path, thread: &[MessageId]) -> Result<Vec<FileContent>> {
    let mut results = Vec::<FileContent>::new();
    for &message_id in thread {
        let Some(message) = messages.get(message_id) else { continue };

        // this is insane
        // for (path, attachment) in message.content.iter().enumerate()
        //     .filter_map(|(block_index, block)| match block {
        //         ContentBlock::Attachment(attachment) => Some((format!(".content[{}]", block_index), attachment)),
        //         _ => None,
        //     }).chain(message.content.iter().enumerate()
        //     .flat_map(|(block_index, block)| match block {
        //         ContentBlock::ToolResult(result) => result.content.iter().enumerate().filter_map(|block_index2, block| match block {
        //             ToolResultContentBlock::Attachment(attachment) => Some((format!(".content[{}].content[{}]", block_index, block_index2), attachment)),
        //             _ => None,
        //         }).collect::<Vec<_>>(),
        //         _ => Vec::new(),
        //     }))

        // (attachment, source location as (block index 1, block index 2))
        let mut attachments = Vec::new();
        for (block_index, block) in message.content.iter().enumerate() {
            match block {
                ContentBlock::Attachment(attachment) => attachments.push((attachment, (block_index, None))),
                ContentBlock::ToolResult(result) => for (block_index2, block) in result.content.iter().enumerate() {
                    if let ToolResultContentBlock::Attachment(attachment) = block {
                        attachments.push((attachment, (block_index, Some(block_index2))));
                    }
                },
                _ => {},
            }
        }
        for (attachment, source_location) in attachments {
            // skip file id and url
            if attachment.file_id.is_some() || attachment.url.is_some() { continue };
            let Some(input_path) = &attachment.file_path else { bail!("all fields are empty?") };
            let source_location = format!("message[{}].content[{}]{}", message.id, source_location.0,
                if let Some(block_index2) = source_location.1 { format!(".content[{}]", block_index2) } else { String::new() });

            // not allow duplicate path in a thread, not care different literal value point to the same item
            if results.iter().any(|r| &r.path == input_path) {
                bail!("{}: duplicate path {} in thread", source_location, input_path);
            }
            let file_path = workspace.join(input_path);
            let content = fs::read(&file_path).with_context(|| format!("failed to read {}", file_path.display()))?;
            if attachment.kind.is_image() {
                let Some(inferred_type) = infer::get(&content) else {
                    bail!("{}: cannot infer file type from content? the file may be corrupted?", source_location);
                };
                let inferred_media_type = inferred_type.mime_type();
                if !matches!(inferred_media_type, "image/jpeg" | "image/png" | "image/gif" | "image/webp") {
                    bail!("{}: unsupported media type {}", source_location, inferred_media_type);
                }
                let inferred_extension = inferred_type.extension();
                let actual_extension = file_path.extension().and_then(|v| v.to_str()).unwrap_or("");
                if inferred_extension != actual_extension {
                    // this is a warning
                    println!("{}: inferred ext is not same as actual ext? {} != {}", source_location, inferred_extension, actual_extension);
                }
                results.push(FileContent { path: input_path.clone(), media_type: inferred_media_type, content });
            } else {
                // the `infer` crate don't work with generic plain text, it only checks text files with special headers, like <DOCTYPE, <?xml and #!
                // validate utf8 instead
                if str::from_utf8(&content).is_err() {
                    bail!("{}: currently require valid utf8 for inline document files", source_location);
                }
                results.push(FileContent { path: input_path.clone(), media_type: "text/plain", content });
            }
        }
    }
    Ok(results)
}
