use std::{fmt, num::NonZero};
use std::path::PathBuf;
use chrono::{DateTime, Utc};

// in memory session structure

mod parse;

#[cfg(test)]
mod tests;

// you need system in role because you need system message in main message array
// because you need multiple system messages
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Role {
    System,
    User,
    Assistant,
}
impl Role {
    pub fn is_system(&self) -> bool { matches!(self, Role::System) }
    pub fn is_user(&self) -> bool { matches!(self, Role::User) }
    pub fn is_assistant(&self) -> bool { matches!(self, Role::Assistant) }
    pub fn display(&self) -> &'static str {
        match self { Self::System => "system", Self::User => "user", Self::Assistant => "assistant" }
    }
}

// separate tool use types so that tools dispatch function can receive a use block and produce a result block
#[derive(Debug, PartialEq)]
pub struct ToolUseContentBlock {
    pub id: String,
    pub name: String,
    // the value types in serde_json and serde_yaml_anything are just flexible objects,
    // it's ok to serialize and deserialize between serde_json value type and yaml text,
    // but the actual serializing implementation is converting between json text and this
    // value object, to aovid occupying too many short lines and decrease information density
    pub input: serde_json::Value,
}
#[derive(Debug, PartialEq)]
pub struct ToolResultContentBlock {
    pub id: String,
    pub value: String,
    // tool execution metadata, logs, etc.
    pub metadata: Vec<(String, serde_json::Value)>,
}

#[derive(Debug, PartialEq)]
pub enum AttachmentKind {
    Image,
    Document,
}
impl AttachmentKind {
    pub fn is_image(&self) -> bool { matches!(self, AttachmentKind::Image) }
    // pub fn is_document(&self) -> bool { matches!(self, AttachmentKind::Document) }
}

#[derive(Debug, PartialEq)]
pub struct AttachmentContentBlock {
    pub kind: AttachmentKind,
    pub file_id: Option<String>,
    pub url: Option<String>,
    pub file_path: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum ContentBlock {
    Text{
        // use this to wrap text chunks in xml tag: <name>value</name>
        name: Option<String>,
        value: String,
    },
    // - if you have learned that thinking content don't need to be sent in message history in
    //   following conversation rounds, it is different in tool call scenario, it is required
    //   for tool use turns to let the model "continue thinking", this also implies all requests
    //   in same tool use turn should use same thinking switch, all enabled or all disabled,
    //   thinking effort is not restricted, you can use low effort for minor requests
    // - signature is required for a/ messages api to validate thinking content is not changed
    //   or made up, it is currently not required for deepseek compatible api, but always save
    //   and send the signature back is simpler and easier to understand
    Thinking {
        value: String,
        signature: String,
    },
    Attachment(AttachmentContentBlock),
    ToolUse(ToolUseContentBlock),
    ToolResult(ToolResultContentBlock),
}
impl ContentBlock {
    pub fn is_tool_use(&self) -> bool { matches!(self, Self::ToolUse{..}) }
    pub fn is_tool_result(&self) -> bool { matches!(self, Self::ToolResult{..}) }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Thinking {
    Switch(bool),
    // can use static str for known limited values
    Effort(&'static str),
}
// currently you cannot #[default] on the variant and expect default into variant fields
impl Default for Thinking {
    fn default() -> Self {
        Self::Switch(false)
    }
}
impl Thinking {
    pub fn enabled(&self) -> bool {
        matches!(self, Self::Switch(true) | Self::Effort(_))
    }
    fn display(&self) -> &'static str {
        match self {
            Self::Switch(true) => "true",
            Self::Switch(false) => "false",
            Self::Effort(effort) => effort,
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct RequestConfig {
    pub model: Option<String>,
    pub thinking: Option<Thinking>,
    // option: need to distinguish omitted key and explicit empty list
    pub tool_names: Option<Vec<String>>,
    pub title_suggestion: bool,
    // - traditional parameters, temperature, top_p, top_k, presence_penalty and frequency_penalty
    //   don't work with thinking mode, actually they are not that useful or respected in nowadays
    //   models even without thinking mode, so not include them here
    // - traditional parameter max-tokens seems not useful?
    // - non traditional parameter tool_choice don't work with thinking mode either, so not include
}

#[derive(Debug, PartialEq)]
pub struct ResponseMetadata {
    pub start_time: DateTime<Utc>,
    pub status_code: usize,
    // include some not constant header values in case they are useful
    pub headers: Vec<(String, String)>,
    // response stream complete time
    pub complete_time: DateTime<Utc>,
    pub model: String,
    // returned message object have a guid id
    pub provider_message_id: String,
    pub stop_reason: String,
    // save json text here, currently no need to parse them precisely, actually
    // you can use postgresql's rich json functionality to query values in future if need
    pub usage: String,
    // additional information if need
    pub additional: Vec<(String, serde_json::Value)>,
}

// message id is not 0
// use a wrapper type so that it can display a MessageId in IDE instead of NonZero<usize>
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct MessageId(NonZero<usize>);

impl MessageId {
    pub fn new(value: usize) -> Option<Self> {
        NonZero::new(value).map(Self)
    }
    pub fn get(self) -> usize {
        self.0.get()
    }
}
impl fmt::Display for MessageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, PartialEq)]
pub struct Message {
    pub id: MessageId,
    pub parent_id: Option<MessageId>,
    // it's super complex to mix user, assistant and system message inside a message tree
    // and want to validate parent relationship and check there is only 1 incomplete thread,
    // and the answer is associate with system message with user message
    pub system_message_ids: Vec<MessageId>,
    pub role: Role,
    pub content: Vec<ContentBlock>,
    // in user or system message, additional properties into the request to create the response message
    pub request_config: Option<RequestConfig>,
    // only in assistant message, additional properties from the response to create this message
    pub response_metadata: Option<ResponseMetadata>,
}
impl Message {
    pub fn is_complete_turn(&self) -> bool {
        self.role.is_assistant() && !self.content.iter().any(|b| b.is_tool_use())
    }
}

// this seems useful
// iterator from input message (inclusive) through its ancestors until root
pub struct Ancestors<'a> {
    messages: &'a [Option<Message>],
    current_id: Option<MessageId>,
}
impl<'a> Ancestors<'a> {
    pub fn new(messages: &'a [Option<Message>], message_id: MessageId) -> Self {
        Self{ messages, current_id: Some(message_id) }
    }
}
impl<'a> std::iter::Iterator for Ancestors<'a> {
    type Item = &'a Message;
    fn next(&mut self) -> Option<Self::Item> {
        self.current_id.map(|id| {
            let result = self.messages[id.get()].as_ref().unwrap();
            self.current_id = result.parent_id;
            result
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct Session {
    pub name: String,
    pub workspace: Option<PathBuf>,
    // sparse array of message id to message, or in other words, message id is index, index is message id,
    // system message and user and assistant message use same namespace, or else you cannot put them into same sparse array
    pub messages: Vec<Option<Message>>,
}

pub struct LongText<'a>(pub &'a str);
// display major text chunks by limit length, add ellipsis and replace \n with \n
impl<'a> fmt::Display for LongText<'a> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        // don't directly [..80], that will cut inside code points
        // simple way is to collect chars into string, this non copy approach is counting byte length
        let leading_len = self.0.chars().take(42).fold(0, |acc, c| acc + c.len_utf8());
        let trailing_len = self.0.chars().rev().take(16).fold(0, |acc, c| acc + c.len_utf8());
        // don't forget these 2 lengths will overlap if content is short, in that case, cmp result is >
        if leading_len + trailing_len >= self.0.len() {
            write!(f, "{}", self.0.replace('\n', "\\n"))
        } else {
            write!(f, "{}...({} bytes)...{}", self.0[..leading_len].replace('\n', "\\n"),
                self.0.len() - leading_len - trailing_len, self.0[self.0.len() - trailing_len..].replace('\n', "\\n"))
        }
    }
}

impl fmt::Display for ContentBlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ContentBlock::Text{ name: Some(name), value, .. } =>
                write!(f, "   text: {}:\n   {}", name, LongText(value)),
            ContentBlock::Text{ value, .. } =>
                write!(f, "   text:\n   {}", LongText(value)),
            ContentBlock::Thinking{ value, .. } =>
                write!(f, "   think:\n   {}", LongText(value)),
            ContentBlock::Attachment(_) =>
                write!(f, "   attachment: (some attachment)"),
            ContentBlock::ToolUse(ToolUseContentBlock{ id, name, input }) =>
                write!(f, "   tool-use: {}:\n   {}({})", id, name, input),
            ContentBlock::ToolResult(ToolResultContentBlock{ id, value, .. }) =>
                write!(f, "   tool-result: {}:\n   {}", id, LongText(value)),
        }
    }
}
impl fmt::Display for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.role.display(), self.id)?;
        if let Some(parent_id) = self.parent_id { write!(f, ">{}", parent_id)?; }
        write!(f, ":")?;
        for block in &self.content { write!(f, "\n{}", block)?; }
        if let Some(request_config) = &self.request_config {
            if let Some(model) = &request_config.model { write!(f, "\n   model: {}", model)?; }
            if request_config.title_suggestion { write!(f, "\n   title-suggestion: true")?; }
            if let Some(thinking) = request_config.thinking { write!(f, "\n   thinking: {}", thinking.display())?; }
            if let Some(tool_names) = &request_config.tool_names { write!(f, "\n   tools: [{}]", tool_names.join(","))?; }
        }
        Ok(())
    }
}
