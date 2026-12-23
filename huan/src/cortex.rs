use std::collections::HashMap;
use std::fs;
use std::fmt;
use anyhow::Context as _;
use anyhow::{Result, bail};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::{Timelike as _, Utc};
use futures_util::StreamExt;
use serde::{Serialize, Serializer, Deserialize, Deserializer};
use serde::de::{DeserializeSeed, IgnoredAny, MapAccess};
use serde::de::{Error as DeserializeError, Visitor as DeserializeVisitor};
use serde::ser::{SerializeMap as _, SerializeSeq as _};
use crate::session::MessageId;
use crate::session::Messages;
use crate::session::ToolResultContentBlock;
use crate::sse::{EventStreamParser, ServerSentEvent};
use crate::session::{Attachment, Role, Thinking, ToolUse};
use crate::session::{ContentBlock, Message, ResponseMetadata, ToolResult};
use crate::tools::ToolDefinition;

// specific api provider's request type, response type and sse handling, not include sse itself

#[cfg(test)]
mod tests;

pub struct FileContent {
    // path from AttachmentContentBlock, not based on workspace path, not canonicalized
    pub path: String,
    pub media_type: &'static str,
    pub content: Vec<u8>,
}
struct AttachmentSerializeHelper<'a> {
    block: &'a Attachment,
    files: &'a [FileContent],
}
// this renders the source object of type: image or type: document
impl<'a> Serialize for AttachmentSerializeHelper<'a> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
        let mut map = serializer.serialize_map(None)?;
        if let Some(file_id) = &self.block.file_id {
            map.serialize_entry("type", "file")?;
            map.serialize_entry("file_id", file_id)?;
        } else if let Some(url) = &self.block.url {
            map.serialize_entry("type", "url")?;
            map.serialize_entry("url", url)?;
        } else if let Some(file_path) = &self.block.file_path {
            let Some(file) = self.files.iter().find(|f| &f.path == file_path) else {
                return Err(serde::ser::Error::custom("file path {} not found collected contents?"));
            };
            if self.block.kind.is_image() {
                map.serialize_entry("type", "base64")?;
                map.serialize_entry("media_type", file.media_type)?;
                // base64.encode does not fail
                map.serialize_entry("data", &STANDARD.encode(&file.content))?;
            } else {
                map.serialize_entry("type", "text")?;
                map.serialize_entry("media_type", file.media_type)?;
                // api docs say currently document only supports simple text
                // str don't have from_utf8_lossy
                map.serialize_entry("data", &String::from_utf8_lossy(&file.content))?;
            }
        }
        map.end()
    }
}

struct ToolResultContentBlockSerializeHelper<'a> {
    block: &'a ToolResultContentBlock,
    files: &'a [FileContent],
}
impl<'a> Serialize for ToolResultContentBlockSerializeHelper<'a> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
        let mut map = serializer.serialize_map(None)?;
        match self.block {
            ToolResultContentBlock::Text { value } => {
                map.serialize_entry("type", "text")?;
                map.serialize_entry("text", value)?;
            },
            ToolResultContentBlock::Attachment(block) => {
                // this currently only supports image, but lazy to remove this after copy code
                map.serialize_entry("type", if block.kind.is_image() { "image" } else { "document" })?;
                map.serialize_entry("source", &AttachmentSerializeHelper{ block, files: self.files })?;
            },
            ToolResultContentBlock::ToolReference { name } => {
                map.serialize_entry("type", "tool_reference")?;
                // oh good system message tool addition tool reference object use name,
                // user message tool result content tool reference object use tool_name
                map.serialize_entry("tool_name", name)?;
            },
        }
        map.end()
    }
}
struct ToolResultContentSerializeHelper<'a>{
    blocks: &'a [ToolResultContentBlock],
    files: &'a [FileContent],
}
impl<'a> Serialize for ToolResultContentSerializeHelper<'a> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
        let mut seq = serializer.serialize_seq(Some(self.blocks.len()))?;
        for block in self.blocks {
            seq.serialize_element(&ToolResultContentBlockSerializeHelper{ block, files: self.files })?;
        }
        seq.end()
    }
}

struct ToolAdditionSerializeHelper<'a> {
    name: &'a str,
}
impl<'a> Serialize for ToolAdditionSerializeHelper<'a> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
        let mut map = serializer.serialize_map(Some(2))?;
        map.serialize_entry("type", "tool_reference")?;
        // oh good system message tool addition tool reference object use name,
        // user message tool result content tool reference object use tool_name
        map.serialize_entry("name", self.name)?;
        map.end()
    }
}

struct MessageContentBlockSerializeHelper<'a>{
    block: &'a ContentBlock,
    files: &'a [FileContent],
}
impl<'a> Serialize for MessageContentBlockSerializeHelper<'a> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
        let mut map = serializer.serialize_map(None)?;
        match self.block {
            ContentBlock::Text{ name, value, .. } => {
                map.serialize_entry("type", "text")?;
                if let Some(name) = name {
                    map.serialize_entry("text", &format!("<{}>\n{}\n</{}>", name, value, name))?;
                } else {
                    map.serialize_entry("text", value)?;
                }
            },
            ContentBlock::Attachment(block) => {
                map.serialize_entry("type", if block.kind.is_image() { "image" } else { "document" })?;
                map.serialize_entry("source", &AttachmentSerializeHelper{ block, files: self.files })?;
            },
            ContentBlock::Thinking{ value, signature } => {
                map.serialize_entry("type", "thinking")?;
                map.serialize_entry("thinking", value)?;
                map.serialize_entry("signature", signature)?;
            },
            ContentBlock::ToolUse(ToolUse{ id, name, input }) => {
                map.serialize_entry("type", "tool_use")?;
                map.serialize_entry("id", id)?;
                map.serialize_entry("name", name)?;
                map.serialize_entry("input", input)?;
            },
            ContentBlock::ToolResult(ToolResult{ id, content, .. }) => {
                map.serialize_entry("type", "tool_result")?;
                map.serialize_entry("tool_use_id", id)?;
                // same as message content, after supporting tool result content blocks alaways send as
                // content block is simpler, correct to cache and no more network traffic compare to data size
                map.serialize_entry("content", &ToolResultContentSerializeHelper{ blocks: content, files: self.files })?;
            },
            ContentBlock::ToolAddition{ name } => {
                map.serialize_entry("type", "tool_addition")?;
                map.serialize_entry("tool", &ToolAdditionSerializeHelper{ name })?;
            },
        }
        map.end()
    }
}

struct MessageContentSerializeHelper<'a>{
    blocks: &'a [ContentBlock],
    files: &'a [FileContent],
}
impl<'a> Serialize for MessageContentSerializeHelper<'a> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
        let mut seq = serializer.serialize_seq(Some(self.blocks.len()))?;
        for block in self.blocks {
            seq.serialize_element(&MessageContentBlockSerializeHelper{ block, files: self.files })?;
        }
        seq.end()
    }
}

struct MessageSerializeHelper<'a>{
    message: &'a Message,
    files: &'a [FileContent],
}
impl<'a> Serialize for MessageSerializeHelper<'a> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
        let mut map = serializer.serialize_map(Some(2))?;
        map.serialize_entry("role", &self.message.role)?;
        map.serialize_entry("content", &MessageContentSerializeHelper{ blocks: &self.message.content, files: self.files })?;
        map.end()
    }
}

struct ToolDefinitionSerializeHelper {
    definition: &'static ToolDefinition,
    lazy: bool,
}
impl Serialize for ToolDefinitionSerializeHelper {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
        let mut map = serializer.serialize_map(Some(4))?;
        map.serialize_entry("name", self.definition.name)?;
        map.serialize_entry("description", self.definition.description)?;
        map.serialize_entry("input_schema", &self.definition.input_schema)?;
        if self.lazy { map.serialize_entry("defer_loading", &true)?; }
        map.end()
    }
}

// you need add ?sized to struct to use that in impl
struct MinorSerializeHelper<'k, 'v, K: ?Sized, V: ?Sized>(&'k K, &'v V);

impl<'k, 'v, K, V> Serialize for MinorSerializeHelper<'k, 'v, K, V>
    where K: ?Sized + Serialize, V: ?Sized + Serialize
{
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
        let mut map = serializer.serialize_map(Some(1))?; map.serialize_entry(self.0, self.1)?; map.end()
    }
}

// flatten system messages and pick first system message out if have
fn flatten_system_messages<'a>(messages: &'a Messages, thread: &[MessageId]) -> (Option<&'a Message>, Vec<&'a Message>) {
    let mut first_system_message = None;
    let mut flatten_messages = Vec::new();
    for &message_id in thread {
        let message = messages.get(message_id).unwrap();
        if message_id == thread[0] && !message.system_message_ids.is_empty() {
            first_system_message = messages.get(message.system_message_ids[0]);
        }
        if message.content.iter().any(|b| b.is_tool_result()) {
            flatten_messages.push(message);
            flatten_messages.extend(message.system_message_ids.iter().filter_map(|id| messages.get(*id)));
        } else {
            let skip = if message_id == thread[0] { 1 } else { 0 };
            flatten_messages.extend(message.system_message_ids.iter().skip(skip).filter_map(|id| messages.get(*id)));
            flatten_messages.push(message);
        }
    }
    (first_system_message, flatten_messages)
}

// you can now directly serialize the input context
impl<'a> Serialize for ThinkStepContext<'a> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("model", &self.request_config.model)?;

        let (first_system_message, flatten_messages) = flatten_system_messages(self.messages, self.thread);
        map.serialize_entry("messages", &flatten_messages.into_iter()
            .map(|m| MessageSerializeHelper{ message: m, files: self.files }).collect::<Vec<_>>())?;
        if let Some(system_message) = first_system_message {
            map.serialize_entry("system", &MessageContentSerializeHelper{ blocks: &system_message.content, files: self.files })?;
        }
        map.serialize_entry("stream", &true)?;

        match self.request_config.thinking {
            Thinking::Switch(true) => map.serialize_entry("thinking", &MinorSerializeHelper("type", "enabled"))?,
            Thinking::Switch(false) => map.serialize_entry("thinking", &MinorSerializeHelper("type", "disabled"))?,
            Thinking::Effort(effort) => map.serialize_entry("output_config", &MinorSerializeHelper("effort", effort))?,
        }

        let tools = self.request_config.tool_definitions.iter()
            .map(|d| ToolDefinitionSerializeHelper { definition: d, lazy: false })
            .chain(self.request_config.lazy_tool_definitions.iter()
            .map(|d| ToolDefinitionSerializeHelper { definition: d, lazy: true }))
            .collect::<Vec<_>>();
        if !tools.is_empty() {
            map.serialize_entry("tools", &tools)?;
        }
        if self.request_config.title_suggestion {
            map.serialize_entry("title", &MinorSerializeHelper("enabled", &true))?;
        }
        map.end()
    }
}

struct MessageStart {
    id: String,
    model: String,
    // initial usage is not same as completing usage, record for fun
    usage: serde_json::Value,
    // even if you only do basic deserializing in this deserialize,
    // the caller is also a deserialize has similar context, so directly validate here is easier
    warnings: Vec<String>,
}
struct MessageStartDeserializeVisitor;

impl<'de> DeserializeVisitor<'de> for MessageStartDeserializeVisitor {
    type Value = MessageStart;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("message_start.message")
    }
    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error> where A: MapAccess<'de> {
        let mut id = None;
        let mut model = None;
        let mut usage = None;
        let mut warnings = Vec::new();
        while let Some(key) = map.next_key::<&str>()? {
            match key {
                "id" => id = Some(map.next_value()?),
                "type" => {
                    let value = map.next_value::<&str>()?;
                    if value != "message" { warnings.push(format!("message-start.type != message?, {}", value)) }
                },
                "role" => {
                    let value = map.next_value::<&str>()?;
                    if value != "assistant" { warnings.push(format!("message-start.role != assistant? {}", value)) }
                },
                "model" => model = Some(map.next_value()?),
                "content" => {
                    let content = map.next_value::<serde_json::Value>()?;
                    if !matches!(&content, serde_json::Value::Array(array) if array.is_empty()) {
                        warnings.push(format!("message-start.content is not empty array? {:?}", content));
                    }
                },
                "stop_reason" | "stop_sequence" | "title" => {
                    let value = map.next_value::<serde_json::Value>()?;
                    if !matches!(value, serde_json::Value::Null) {
                        warnings.push(format!("message-start.{} is not null? {:?}", key, value));
                    }
                },
                "usage" => usage = Some(map.next_value()?),
                // you need to consume next value if not aborting deserializing process
                other => {
                    map.next_value::<IgnoredAny>()?;
                    warnings.push(format!("message-start: unknown property {}", other));
                },
            }
        }
        // according to original implementation, all these fields will always exist,
        // but no need to be too strict, they are all information only and not required
        let id = id.unwrap_or_else(|| "(none?)".to_string());
        let model = model.unwrap_or_else(|| "(none?)".to_string());
        let usage = usage.unwrap_or(serde_json::Value::Null);
        Ok(MessageStart{ id, model, usage, warnings })
    }
}
impl<'de> Deserialize<'de> for MessageStart {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error> where D: Deserializer<'de> {
        deserializer.deserialize_map(MessageStartDeserializeVisitor)
    }
}

// this is content-block-start event's content block if you ask
struct ContentBlockDeserializeVisitor;
impl<'de> DeserializeVisitor<'de> for ContentBlockDeserializeVisitor {
    // value and warnings, warnings should be for value (like unexpected empty) not for schema
    type Value = (ContentBlock, Vec<String>);
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("content block")
    }
    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error> where A: MapAccess<'de> {
        let mut kind: Option<&'static str> = None;
        let mut text = None;
        let mut thinking = None;
        let mut signature = None;
        let mut tool_use_id = None;
        let mut tool_use_name = None;
        let mut tool_use_input = None;
        let mut warnings = Vec::new();
        while let Some(key) = map.next_key::<&str>()? {
            match (kind, key) {
                (_, "type") => {
                    kind = match map.next_value::<&str>()? {
                        "text" => Some("text"),
                        "thinking" => Some("thinking"),
                        "tool_use" => Some("tool-use"),
                        other => return Err(DeserializeError::unknown_variant(other, &["text", "thinking", "tool_use"])),
                    };
                },
                // according to history data, major fields should be empty
                (Some("text"), "text") | (Some("thinking"), "thinking" | "signature") => {
                    let value = map.next_value::<String>()?;
                    if !value.is_empty() {
                        // record warning and continue
                        // existing content will be appended in delta event regardless of whether initial empty
                        warnings.push(format!("content-start: {} is not empty in start event? {}", key, value));
                    }
                    if key == "text" { text = Some(value); }
                    else if key == "thinking" { thinking = Some(value); }
                    else if key == "signature" { signature = Some(value); }
                },
                // tool use id and name are filled in start event, there is no place for them in delta and stop event
                (Some("tool-use"), "id" | "name") => {
                    let value = map.next_value::<String>()?;
                    if value.is_empty() {
                        // record warning and continue
                        // no name will make tool handling throw error, no id will make api throw error I guess
                        warnings.push(format!("content-start: {} is empty in start event?", key));
                    }
                    if key == "id" { tool_use_id = Some(value); } else { tool_use_name = Some(value); }
                },
                // except tool use input, it seems to be empty object in start event
                (Some("tool-use"), "input") => {
                    let value = map.next_value::<serde_json::Value>()?;
                    if !matches!(&value, serde_json::Value::Object(object) if object.is_empty()) {
                        // record warning and continue, existing content will be overwritten in stop events
                        warnings.push(format!("contente-start: input is not an empty object? {:?}", value));
                    }
                    tool_use_input = Some(value);
                },
                // you need to consume next value if the whole deserialize process is not aborted
                (_, other) => {
                    map.next_value::<IgnoredAny>()?;
                    warnings.push(format!("content-start: unknown property {}", other));
                },
            }
        }
        let Some(kind) = kind else { return Err(DeserializeError::missing_field("type")) };
        match kind {
            "text" => {
                let Some(value) = text else { return Err(DeserializeError::missing_field("text")) };
                Ok((ContentBlock::Text{ name: None, value }, warnings))
            },
            "thinking" => {
                let Some(value) = thinking else { return Err(DeserializeError::missing_field("thinking")) };
                let Some(signature) = signature else { return Err(DeserializeError::missing_field("signature")) };
                Ok((ContentBlock::Thinking{ value, signature }, warnings))
            },
            "tool-use" => {
                let Some(id) = tool_use_id else { return Err(DeserializeError::missing_field("id")) };
                let Some(name) = tool_use_name else { return Err(DeserializeError::missing_field("name")) };
                let Some(input) = tool_use_input else { return Err(DeserializeError::missing_field("input")) };
                Ok((ContentBlock::ToolUse(ToolUse{ id, name, input }), warnings))
            },
            _ => unreachable!("content-start deserialize impl kind"),
        }
    }
}
// use deserializeseed is one of the approaches to support type outside this crate (tuple is not defined in this crate)
struct ContentBlockDeserializeHelper;
impl<'de> DeserializeSeed<'de> for ContentBlockDeserializeHelper {
    type Value = (ContentBlock, Vec<String>);
    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error> where D: Deserializer<'de> {
        deserializer.deserialize_map(ContentBlockDeserializeVisitor)
    }
}

// although currently all of the variants are single string
// but in future it may be more complex for multimodal or server side tools, etc.
#[derive(Debug)]
enum ContentBlockDelta {
    Text{ text: String },
    Thinking{ thinking: String },
    Signature{ signature: String },
    ToolUse{ input: String },
}
struct ContentBlockDeltaDeserializeVisitor;
impl<'de> DeserializeVisitor<'de> for ContentBlockDeltaDeserializeVisitor {
    // value and warnings, warnings should be for value (like unexpected empty) not for schema
    type Value = (ContentBlockDelta, Vec<String>);
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("content block delta")
    }
    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error> where A: MapAccess<'de> {
        let mut kind = None;
        let mut value = None;
        let mut warnings = Vec::new();
        while let Some(key) = map.next_key::<&str>()? {
            match (kind, key) {
                (_, "type") => match map.next_value::<&str>()? {
                    "text_delta" => kind = Some("text"),
                    "thinking_delta" => kind = Some("thinking"),
                    "signature_delta" => kind = Some("signature"),
                    "input_json_delta" => kind = Some("input"),
                    other => return Err(DeserializeError::unknown_variant(other,
                        &["text_delta", "thinking_delta", "signature_delta", "input_json_delta"])),
                },
                | (Some("text"), "text")
                | (Some("thinking"), "thinking")
                | (Some("signature"), "signature")
                | (Some("input"), "partial_json") => {
                    let text = map.next_value::<String>()?;
                    if text.is_empty() {
                        warnings.push(format!("content-delta: {} is empty?", key));
                    }
                    value = Some(text);
                },
                (_, other) => {
                    map.next_value::<IgnoredAny>()?;
                    warnings.push(format!("content-delta: unknown property {}", other));
                },
            }
        }
        let Some(kind) = kind else { return Err(DeserializeError::missing_field("type")) };
        match kind {
            "text" => Ok((ContentBlockDelta::Text{
                text: value.ok_or_else(|| DeserializeError::missing_field("text"))?,
            }, warnings)),
            "thinking" => Ok((ContentBlockDelta::Thinking{
                thinking: value.ok_or_else(|| DeserializeError::missing_field("thinking"))?,
            }, warnings)),
            "signature" => Ok((ContentBlockDelta::Signature {
                signature: value.ok_or_else(|| DeserializeError::missing_field("signature"))?,
            }, warnings)),
            "input" => Ok((ContentBlockDelta::ToolUse{
                input: value.ok_or_else(|| DeserializeError::missing_field("partial_json"))?,
            }, warnings)),
            _ => unreachable!("content-delta deserialize impl kind"),
        }
    }
}
struct ContentBlockDeltaDeserializeSeed;
impl<'de> DeserializeSeed<'de> for ContentBlockDeltaDeserializeSeed {
    type Value = (ContentBlockDelta, Vec<String>);
    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error> where D: Deserializer<'de> {
        deserializer.deserialize_map(ContentBlockDeltaDeserializeVisitor)
    }
}

struct MessageDelta {
    stop_reason: String,
    title: Option<String>,
    warnings: Vec<String>,
}
struct MessageDeltaDeserializeVisitor;
impl<'de> DeserializeVisitor<'de> for MessageDeltaDeserializeVisitor {
    type Value = MessageDelta;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("message delta delta")
    }
    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error> where A: MapAccess<'de> {
        let mut stop_reason = None;
        let mut title = None;
        let mut warnings = Vec::new();
        while let Some(key) = map.next_key::<&str>()? {
            match key {
                // according to history data, stop reason is always available, but no need to be too strict
                "stop_reason" => stop_reason = Some(map.next_value()?),
                // stop sequence is not used
                "stop_sequence" => { map.next_value::<IgnoredAny>()?; },
                "title" => title = Some(map.next_value()?),
                other => {
                    map.next_value::<IgnoredAny>()?;
                    warnings.push(format!("message-delta: unknown property {}", other));
                },
            }
        }
        let stop_reason = stop_reason.unwrap_or_else(|| "(none?)".to_string());
        Ok(MessageDelta{ stop_reason, title, warnings })
    }
}
impl<'de> Deserialize<'de> for MessageDelta {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error> where D: Deserializer<'de> {
        deserializer.deserialize_map(MessageDeltaDeserializeVisitor)
    }
}

// this is not exactly same as the schema in streaming response,
// but validated and normalized format to use in response builder
enum ResponseDelta {
    // although ignored in response builder,
    // need to return something Ok to let response builder skip
    Ping,
    // usage is valid json object, it is not used later so directly convert to string here
    // initial usage is not same as completing usage, record for fun
    MessageStart{ id: String, model: String, usage: serde_json::Value },
    ContentStart{ index: usize, block: ContentBlock },
    ContentDelta{ index: usize, delta: ContentBlockDelta },
    ContentStop{ index: usize },
    // response schema is valid json object, it is not used later so directly convert to string here
    MessageDelta{ stop_reason: String, title: Option<String>, usage: serde_json::Value },
    MessageStop,
}
// now that top level deserialize cannot use deserializeseed, you have to newtype a tuple
struct ResponseDeltaW(ResponseDelta, Vec<String>);

struct ResponseDeltaDeserializeVisitor;

impl<'de> DeserializeVisitor<'de> for ResponseDeltaDeserializeVisitor {
    type Value = ResponseDeltaW;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("partial response")
    }
    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error> where A: MapAccess<'de> {
        let mut kind = None;
        let mut message_start = None;
        let mut content_index = None;
        let mut content_start = None;
        let mut content_delta = None;
        let mut message_delta = None;
        let mut usage = None;
        let mut all_warnings = Vec::new();
        while let Some(key) = map.next_key::<&str>()? {
            match key {
                "type" => match map.next_value::<&str>()? {
                    "ping" => kind = Some("ping"),
                    "message_start" => kind = Some("message-start"),
                    "content_block_start" => kind = Some("content-start"),
                    "content_block_delta" => kind = Some("content-delta"),
                    "content_block_stop" => kind = Some("content-stop"),
                    "message_delta" => kind = Some("message-delta"),
                    "message_stop" => kind = Some("message-stop"),
                    other => return Err(DeserializeError::unknown_variant(other, &["ping", "message_start",
                        "content_block_start", "content_block_delta", "content_block_stop", "message_delta", "message_stop"])),
                }
                "message" if kind == Some("message-start") => {
                    let mut value = map.next_value::<MessageStart>()?;
                    all_warnings.extend(std::mem::take(&mut value.warnings));
                    message_start = Some(value);
                },
                "index" if matches!(kind, Some("content-start" | "content-delta" | "content-stop")) => {
                    content_index = Some(map.next_value()?);
                },
                "content_block" if kind == Some("content-start") => {
                    let (value, warnings) = map.next_value_seed(ContentBlockDeserializeHelper)?;
                    all_warnings.extend(warnings);
                    content_start = Some(value);
                },
                "delta" if kind == Some("content-delta") => {
                    let (value, warnings) = map.next_value_seed(ContentBlockDeltaDeserializeSeed)?;
                    all_warnings.extend(warnings);
                    content_delta = Some(value);
                },
                // why do you split properties into .usage and .delta?
                "usage" if kind == Some("message-delta") => {
                    usage = Some(map.next_value()?);
                },
                "delta" if kind == Some("message-delta") => {
                    let mut value = map.next_value::<MessageDelta>()?;
                    all_warnings.extend(std::mem::take(&mut value.warnings));
                    message_delta = Some(value);
                },
                other => {
                    map.next_value::<IgnoredAny>()?;
                    all_warnings.push(format!("response-delta: unknown property {}", other));
                },
            }
        }
        let Some(kind) = kind else { return Err(DeserializeError::missing_field("type")); };
        match kind {
            "ping" => Ok(ResponseDeltaW(ResponseDelta::Ping, all_warnings)),
            "message-start" => {
                let Some(start) = message_start else { return Err(DeserializeError::missing_field("message")); };
                Ok(ResponseDeltaW(ResponseDelta::MessageStart{
                    id: start.id,
                    model: start.model,
                    usage: start.usage,
                }, all_warnings))
            },
            "content-start" => {
                let Some(index) = content_index else { return Err(DeserializeError::missing_field("index")); };
                let Some(block) = content_start else { return Err(DeserializeError::missing_field("content_block")); };
                Ok(ResponseDeltaW(ResponseDelta::ContentStart{ index, block }, all_warnings))
            },
            "content-delta" => {
                let Some(index) = content_index else { return Err(DeserializeError::missing_field("index")); };
                let Some(delta) = content_delta else { return Err(DeserializeError::missing_field("delta")); };
                Ok(ResponseDeltaW(ResponseDelta::ContentDelta{ index, delta }, all_warnings))
            },
            "content-stop" => {
                let Some(index) = content_index else { return Err(DeserializeError::missing_field("index")); };
                Ok(ResponseDeltaW(ResponseDelta::ContentStop{ index }, all_warnings))
            },
            "message-delta" => {
                let usage = usage.unwrap_or(serde_json::Value::Null);
                let Some(delta) = message_delta else { return Err(DeserializeError::missing_field("delta")); };
                Ok(ResponseDeltaW(ResponseDelta::MessageDelta{
                    usage,
                    title: delta.title,
                    stop_reason: delta.stop_reason,
                }, all_warnings))
            },
            "message-stop" => Ok(ResponseDeltaW(ResponseDelta::MessageStop, all_warnings)),
            _ => unreachable!("response delta impl deserialize kind"),
        }
    }
}
impl<'de> Deserialize<'de> for ResponseDeltaW {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error> where D: Deserializer<'de> {
        deserializer.deserialize_map(ResponseDeltaDeserializeVisitor)
    }
}

struct ResponseData {
    message_id: String,
    model: String,
    title: Option<String>,
    content: Vec<ContentBlock>,
    stop_reason: String,
    usage: (serde_json::Value, serde_json::Value),
}
// integrator: sum of delta is integration
struct ResponseIntegrator {
    data: ResponseData,
    started: bool, // message started
    stopped: bool, // message stopped
    // started and not completed blocks
    active_blocks: HashMap<usize, ContentBlock>,
    // content-block.tool-use.input is json value, but delta event only has
    // stringified segments, so need a separate string builder to store them
    json_builders: HashMap<usize, String>,
    // completed blocks, not sure whether will receive blocks by index,
    // so completed blocks still need map and validate index gap after complete
    completed_blocks: HashMap<usize, ContentBlock>,
    // try collect unexpected conditions and continue handling to end of the stream
    warnings: Vec<String>,
}
impl ResponseIntegrator {

    fn new() -> Self {
        Self {
            started: false,
            stopped: false,
            active_blocks: HashMap::new(),
            json_builders: HashMap::new(),
            completed_blocks: HashMap::new(),
            warnings: Vec::new(),
            // new with default value is easier to use than a mutable Option
            data: ResponseData {
                message_id: String::new(),
                model: String::new(),
                title: None,
                content: Vec::new(),
                stop_reason: String::new(),
                usage: (serde_json::Value::Null, serde_json::Value::Null),
            },
        }
    }

    // no expected error, all collected and try continue
    // you may think this continuous push pattern can reverse into taking an iterator
    // but an async iterator cannot become a plain iterator, so currently this is good for avoid async
    fn push(&mut self, event: ServerSentEvent) {
        // use event.data as message header, it is generally short and distinguishable
        macro_rules! raise { ($($arg:tt)*) => {{ self.warnings.push(format!($($arg)*)); }} }

        let Ok(ResponseDeltaW(delta, warnings)) = serde_json::from_str(&event.data)
            .map_err(|e| raise!("{}: deserialize error: {}", event.data, e)) else { return; };
        self.warnings.extend(warnings);

        let delta_kind = match delta {
            ResponseDelta::Ping => "ping",
            ResponseDelta::MessageStart{..} => "message_start",
            ResponseDelta::ContentStart{..} => "content_block_start",
            ResponseDelta::ContentDelta{..} => "content_block_delta",
            ResponseDelta::ContentStop{..} => "content_block_stop",
            ResponseDelta::MessageDelta{..} => "message_delta",
            ResponseDelta::MessageStop => "message_stop",
        };
        if let Some(event_name) = event.name && event_name != delta_kind {
            raise!("{}: name and data.type mismatch, {} != {}", event.data, event_name, delta_kind);
        }
        // return: no need to action after message stopped
        if self.stopped { raise!("{}: unexpected event after message stopped", event.data); return; }

        match delta {
            // ping is allowed anywhere
            ResponseDelta::Ping => {},
            // normal first event
            ResponseDelta::MessageStart{ id, model, usage } if !self.started => {
                self.started = true;
                self.data.message_id = id;
                self.data.model = model;
                self.data.usage.0 = usage;
            },
            ResponseDelta::MessageStart{..} /* if started */ =>
                raise!("{}: duplicate message_start event", event.data),
            // use this to reject all other events before started
            // no need to return, you can still operate content blocks regardless of message started?
            _ if !self.started =>
                raise!("{}: unexpected event {} before message_start", event.data, delta_kind),
            ResponseDelta::ContentStart { index, block } => {
                println!("\nblock_start {} {:?}", index, block);
                // check completed first, should not insert if is in completed list while not in active list
                if self.completed_blocks.contains_key(&index) {
                    raise!("{}: block {} started after completed", event.data, index);
                } else if self.active_blocks.insert(index, block).is_some() {
                    raise!("{}: block {} started again", event.data, index);
                }
            },
            ResponseDelta::ContentDelta{ index, delta } => {
                if self.completed_blocks.contains_key(&index) {
                    raise!("{}: block {} delta after completed", event.data, index);
                }
                let Some(block) = self.active_blocks.get_mut(&index) else {
                    // return: cannot continue if cannot find target block to manipulate
                    raise!("{}: block {} delta before start", event.data, index); return;
                };
                match (delta, block) {
                    // std string is not rope, cannot merge 2 owned string together without copy
                    (ContentBlockDelta::Text{ text }, ContentBlock::Text { value, .. }) => {
                        print!("{}", text); value.push_str(&text);
                    },
                    (ContentBlockDelta::Thinking{ thinking }, ContentBlock::Thinking{ value, .. }) => {
                        print!("{}", thinking); value.push_str(&thinking);
                    },
                    (ContentBlockDelta::Signature{ signature: signature_delta }, ContentBlock::Thinking{ signature, .. }) => {
                        print!("{}", signature_delta); signature.push_str(&signature_delta);
                    },
                    (ContentBlockDelta::ToolUse{ input }, ContentBlock::ToolUse{..}) => {
                        print!("{}", input); self.json_builders.entry(index).or_default().push_str(&input);
                    },
                    (delta, block) => raise!("{}: block delta type mismatch? {:?}, {:?}", event.data, delta, block),
                }
            },
            ResponseDelta::ContentStop{ index } => {
                println!("\nblock_stop {}", index);
                let Some(mut block) = self.active_blocks.remove(&index) else {
                    // return: cannot continue if cannot find target block to manipulate
                    raise!("{}: block {} stopped before started?", event.data, index); return;
                };
                match &mut block {
                    ContentBlock::Text{ value, .. } if value.is_empty() =>
                        raise!("{}: text block {} stopped before any content?", event.data, index),
                    ContentBlock::Thinking{ value, .. } if value.is_empty() =>
                        raise!("{}: thinking block {} stopped before any thinking?", event.data, index),
                    ContentBlock::ToolUse(ToolUse{ input, .. }) => if let Some(builder) = self.json_builders.remove(&index) {
                        match serde_json::from_str(&builder) {
                            Ok(v) => *input = v,
                            Err(e) => raise!("{}: tool use block {} failed to parse json: {}", event.data, index, e),
                        }
                    } else {
                        raise!("{}: tool use block {} stopped before any json", event.data, index);
                    },
                    _ => {}, // ok if they are not empty
                }
                self.completed_blocks.insert(index, block);
            },
            ResponseDelta::MessageDelta{ stop_reason, usage, title } => {
                self.data.stop_reason = stop_reason;
                self.data.usage.1 = usage;
                self.data.title = title;
            },
            ResponseDelta::MessageStop => {
                self.stopped = true;
                // don't forget to move blocks into message
                if !self.active_blocks.is_empty() {
                    raise!("message_stop: some blocks not stopped when message stopped {:?}", self.active_blocks.keys());
                }
                if self.completed_blocks.is_empty() {
                    raise!("message_stop: while no content block completed?");
                }
                // usize already restricted values >= 0, so compare max and len is enough for find holes
                // unwrap: validated is not empty
                let max_index = self.completed_blocks.keys().max().unwrap();
                if *max_index + 1 > self.completed_blocks.len() {
                    // return: later unwrap relies on validation pass
                    raise!("message_stop: is it possible to have gaps in content block indexes?"); return;
                }
                for index in 0..=*max_index {
                    // unwrap: validated index is continuous start from 0
                    self.data.content.push(self.completed_blocks.remove(&index).unwrap());
                }
            },
        }
    }

    fn end(&mut self) {
        if !self.started {
            self.warnings.push("end: not started when stream end?".to_string());
        }
        if !self.stopped {
            self.warnings.push("end: not stopped when stream end?".to_string());
        }
    }
}

// filled version of crate::session::RequestConfig
#[derive(Debug, PartialEq)]
pub struct RequestConfig {
    pub model: String,
    pub thinking: Thinking,
    pub title_suggestion: bool,
    pub tool_definitions: Vec<&'static ToolDefinition>,
    pub lazy_tool_definitions: Vec<&'static ToolDefinition>,
}
pub struct ThinkStepContext<'a> {
    pub messages: &'a Messages,
    pub base_url: &'a str,
    pub api_key: &'a str,
    pub dry: bool,
    pub request_config: &'a RequestConfig,
    pub thread: &'a [MessageId],
    pub files: &'a [FileContent],
}

// return Ok(Some) for normal result, Ok(None) for dry run
pub async fn run(ctx: ThinkStepContext<'_>) -> Result<Option<Message>> {

    // no files changed or request sent at this time, so can directly ?out
    fs::create_dir_all("/var/log/huan").context("failed to create log directory in /var/log?")?;
    fs::write("/var/log/huan/request.json", &serde_json::to_string_pretty(&ctx)?)?;

    let mut url = reqwest::Url::parse(&ctx.base_url)?;
    let path_name = std::path::PathBuf::from(url.path()).join("v1/messages");
    let path_name = path_name.to_str().ok_or_else(|| anyhow::anyhow!("failed to create request url?"))?;
    url.set_path(path_name);

    if ctx.dry { return Ok(None); }

    let use_files_api = ctx.thread.iter()
        .any(|id| ctx.messages.get(*id).unwrap().content.iter()
        .any(|b| matches!(b, ContentBlock::Attachment(b) if b.file_id.is_some())));

    let client = reqwest::Client::builder().build()?;
    let request = client
        .post(url)
        .header("content-type", "application/json");
    let request = if use_files_api {
        request.header("anthropic-beta", "files-api-2025-04-14")
    } else { request };
    let request = request
        .bearer_auth(ctx.api_key)
        .json(&ctx).build()?;
    // unwrap: provided nanosecond is valid
    let start_time = Utc::now().with_nanosecond(0).unwrap();
    let response = client.execute(request).await?;

    let status = response.status();
    if !status.is_success() {
        let body = response.text().await?;
        bail!("response error {}: {}", status, body);
    }
    let headers = response.headers();
    // NOTE that content-type may be "text/event-stream; charset=utf8"
    // https://www.rfc-editor.org/info/rfc9110/#name-content-type, https://www.rfc-editor.org/info/rfc2046/
    // ignore no such header, will that happen?
    if let Some(content_type) = headers.get("content-type") {
        // ignore to str error, how does that happen?
        if let Ok(content_type) = content_type.to_str() {
            // unwrap: split result must have at least 1 element
            let content_type_wo_parameters = content_type.split(';').next().unwrap().trim_ascii();
            if content_type_wo_parameters != "text/event-stream" {
                println!("content-type is not text/event-stream?, {:?}", content_type);
            }
        }
    }

    let mut noticeable_headers = Vec::new();
    for (name, value) in response.headers() {
        // to include unexpected headers, filter by exclude known boring headers
        if matches!(name.as_str(),
            | "server"
            | "vary"
            | "access-control-allow-credentials"
            | "strict-transport-security"
            | "x-content-type-options"
            | "cache-control"
        ) {
            continue;
        }
        match value.to_str() {
            Ok(value) => noticeable_headers.push((name.to_string(), value.to_string())),
            Err(error) => noticeable_headers.push((name.to_string(), format!("{:?}: {}", value.as_bytes(), error))),
        }
    }

    let mut stream = response.bytes_stream();
    let mut parser = EventStreamParser::new();
    let mut integrator = ResponseIntegrator::new();

    let mut raw_chunks = Vec::new();
    while let Some(chunk) = stream.next().await {
        let Ok(chunk) = chunk else { println!("failed to ? a chunk?"); continue };
        raw_chunks.push(String::from_utf8_lossy(chunk.as_ref()).into_owned());
        parser.push(chunk);
        while let Some(event) = parser.pull()? {
            integrator.push(event);
        }
    }
    integrator.end();

    // unwrap: provided nanosecond is valid
    let complete_time = Utc::now().with_nanosecond(0).unwrap();
    if !integrator.warnings.is_empty() {
        integrator.warnings.iter().for_each(|e| eprintln!("{}", e));
    }
    let response_log = raw_chunks.into_iter().chain(integrator.warnings).collect::<Vec<_>>().join("\n");
    if let Err(error) = fs::write("/var/log/huan/response.log", &response_log) {
        eprintln!("failed to write /var/log/huan/response.log: {}", error);
        eprintln!("{}", response_log);
    }

    let response_data = integrator.data;
    // if you can always maintain session.messages max index == max message id, use this is enough for new id
    let result_message_id = MessageId::new(ctx.messages.len()).unwrap();

    let complete_usage = serde_json::to_string(&response_data.usage.1)?;
    let mut additional = Vec::new();
    additional.push(("start-usage".to_string(), serde_json::Value::String(serde_json::to_string(&response_data.usage.0)?)));
    if let Some(title) = response_data.title {
        additional.push(("title".to_string(), serde_json::Value::String(title)));
    }

    Ok(Some(Message {
        id: result_message_id,
        parent_id: Some(*ctx.thread.last().unwrap()),
        system_message_ids: Vec::new(),
        role: Role::Assistant,
        content: response_data.content,
        request_config: None,
        response_metadata: Some(ResponseMetadata {
            start_time,
            status_code: status.as_u16() as usize,
            headers: noticeable_headers,
            complete_time,
            model: response_data.model,
            provider_message_id: response_data.message_id,
            stop_reason: response_data.stop_reason,
            usage: complete_usage,
            additional,
        }),
    }))
}
