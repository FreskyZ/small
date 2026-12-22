use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt;
use std::path::PathBuf;
use anyhow::Result;
use serde::{Serialize, Serializer, Deserialize, Deserializer};
use serde::de::{DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Unexpected};
use serde::de::{Error as DeserializeError, Visitor as DeserializeVisitor};
use serde::ser::{Error as SerializeError, SerializeMap as _, SerializeSeq as _};
use crate::session::{MessageId, Message, Messages, RequestConfig, ResponseMetadata, Session, ToolUseContentBlock};
use crate::session::{Thinking, Role, AttachmentKind, ContentBlock, ToolResultContentBlock, AttachmentContentBlock};

// session text representation, serializing and deserializing, see also docs/text-format.md

// split trailing whitespaces into a side map, for last line, also include trailing empty lines
pub fn side_load_trailing_whitespaces(original_value: &str) -> (String, Vec<(usize, String)>) {

    let mut b = String::new();
    let mut records = Vec::new();
    // this assignment of 0 will not be used, .split result has at least 1 element
    let mut last_line_index = 0;
    let without_last_trailing_whitespace = original_value.trim_ascii_end();

    // ATTENTION not .lines() because that automatically
    // handles \r\n and if you regard all as \n that is binary change
    for (line_index, line) in without_last_trailing_whitespace.split('\n').enumerate() {
        let trimmed = line.trim_ascii_end();
        if trimmed.len() != line.len() {
            records.push((line_index, line[trimmed.len()..].to_string()));
        }
        b.push_str(trimmed);
        b.push('\n');
        last_line_index = line_index;
    }
    // pop last \n, it must pop something because .split result has at least 1 element
    b.pop();
    if without_last_trailing_whitespace.len() != original_value.len() {
        records.push((last_line_index, original_value[without_last_trailing_whitespace.len()..].to_string()));
    }
    (b, records)
}

// merge trailing whitespace records into trimmed value, the records are created by side_load function
pub fn merge_trailing_whitespace_records(trimmed_value: &str, records: Vec<(usize, String)>) -> Result<String, String> {

    let mut line_numbers = records.iter().map(|v| v.0).collect::<Vec<_>>();
    line_numbers.sort_unstable();
    line_numbers.dedup();
    if line_numbers.len() != records.len() {
        return Err("duplicate line number, how do you make that?".to_string());
    }

    let mut b = String::new();
    let mut records = records;
    // empty trimmed value still represents a single empty line, which .lines() does not yield
    if trimmed_value.is_empty() {
        if let Some(record_index) = records.iter().position(|r| r.0 == 0) {
            b.push_str(&records.remove(record_index).1);
        }
    }
    // NOTE this can \n because the content is guaranteed to \n
    for (line_index, line) in trimmed_value.lines().enumerate() {
        b.push_str(line);
        if let Some(record_index) = records.iter().position(|r| r.0 == line_index) {
            // use remove for later easy to check records should be empty
            b.push_str(&records.remove(record_index).1);
        }
        b.push('\n');
    }
    // pop last redundent newline, only when the loop added one
    if !trimmed_value.is_empty() {
        b.pop();
    }
    if !records.is_empty() {
        return Err(format!("side map line numbers out of range: {:?}", records.into_iter().map(|r| r.0).collect::<Vec<_>>()));
    }
    Ok(b)
}

// without serde(rename), you use this
// while this is not used in text repr, this is used in response data deserialization
impl Serialize for Role {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
        serializer.serialize_str(self.display())
    }
}

struct CowStrDeserializeVisitor;
impl<'de> DeserializeVisitor<'de> for CowStrDeserializeVisitor {
    type Value = Cow<'de, str>;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("str")
    }
    // this is borrowed from input data
    fn visit_borrowed_str<E>(self, v: &'de str) -> Result<Self::Value, E> where E: DeserializeError {
        Ok(Cow::Borrowed(v))
    }
    // this is not borrowed from input data, may be smaller lifetime in concrete Deserializer parse function etc.
    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> where E: DeserializeError {
        Ok(Cow::Owned(v.to_string()))
    }
    fn visit_string<E>(self, v: String) -> Result<Self::Value, E> where E: DeserializeError {
        Ok(Cow::Owned(v))
    }
}

struct CowStrDeserializeSeed;
impl<'de> DeserializeSeed<'de> for CowStrDeserializeSeed {
    type Value = Cow<'de, str>;
    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error> where D: Deserializer<'de> {
        deserializer.deserialize_any(CowStrDeserializeVisitor)
    }
}

// to collect value from value+whitespace multiple keys, you must custom deserialize
// include some validations here by the way to improve source location reporting compare to later validation function
struct ContentBlockDeserializeVisitor(Role);

impl<'de> DeserializeVisitor<'de> for ContentBlockDeserializeVisitor {
    type Value = ContentBlock;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("content block")
    }
    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error> where A: MapAccess<'de> {
        let mut kind: Option<&'static str> = None;
        let mut name = None;
        let mut value = None;
        let mut whitespace = None;
        let mut file_id = None;
        let mut file_url = None;
        let mut file_path = None;
        let mut signature = None;
        let mut tool_use_id = None;
        let mut tool_use_input = None;
        while let Some(key) = map.next_key::<&str>()? {
            match key {
                "kind" => {
                    kind = match (map.next_value::<&str>()?, self.0) {
                        ("text", _) => Some("text"),
                        ("image", Role::User) => Some("image"),
                        ("document", Role::User) => Some("document"),
                        ("think", Role::Assistant) => Some("think"),
                        ("tool-use", Role::Assistant) => Some("tool-use"),
                        ("tool-result", Role::User) => Some("tool-result"),
                        (other, _) => return Err(DeserializeError::unknown_variant(other, match self.0 {
                            Role::System => &["text"], // system
                            Role::User => &["text", "image", "document", "tool-result"],
                            Role::Assistant => &["text", "think", "tool-use"],
                        })),
                    };
                },
                other if kind.is_none() => return Err(DeserializeError::unknown_field(other, &["kind before other fields"])),
                "name" if matches!(kind, Some("text" | "tool-use")) => name = Some(map.next_value()?),
                // this also need cowstr similar to tool use input
                "value" if matches!(kind, Some("text" | "think" | "tool-result")) =>
                    value = Some(map.next_value_seed(CowStrDeserializeSeed)?),
                // whitespace records is inline json
                "whitespace" if matches!(kind, Some("text" | "think" | "tool-result")) => {
                    let text = map.next_value::<&str>()?;
                    whitespace = Some(serde_json::from_str::<Vec<(usize, String)>>(text)
                        .map_err(|e| DeserializeError::custom(format!("invalid json value \"{}\", error: {}", text, e)))?);
                }
                "signature" if kind == Some("think") => signature = Some(map.next_value()?),
                "id" if matches!(kind, Some("image" | "document")) => file_id = Some(map.next_value()?),
                "url" if matches!(kind, Some("image" | "document")) => file_url = Some(map.next_value()?),
                "path" if matches!(kind, Some("image" | "document")) => file_path = Some(map.next_value()?),
                "id" if matches!(kind, Some("tool-use" | "tool-result")) => tool_use_id = Some(map.next_value()?),
                // tool use input is inline json
                "input" if kind == Some("tool-use") => {
                    // // not this, sometimes underlying deserializer cannot provide a borrowed string,
                    // // like when there is escape in the original text
                    // tool_use_input = Some(serde_json::from_str::<serde_json::Value>(map.next_value::<&str>()?)
                    // // not this, this calls generic impl<T> Deserialize for Cow<T>
                    // // which calls T::Owned::deserialize which always calls String::deserialize and lose the str benefit
                    // tool_use_input = Some(serde_json::from_str::<serde_json::Value>(map.next_value::<Cow<str>>()?.as_ref())
                    // // the correct answer is this, serde has impl Deserializer for Cow<str>,
                    // // and has #[serde(borrow)] for Cow<str> struct fields, but don't have this, why?
                    let text = map.next_value_seed(CowStrDeserializeSeed)?;
                    tool_use_input = Some(serde_json::from_str::<serde_json::Value>(text.as_ref())
                        // invalid json value \"not json\", error: expected ident at line 1 column 2
                        .map_err(|e| DeserializeError::custom(format!("invalid json value \"{}\", error: {}", text, e)))?);
                }
                // no need to precisely read tool execution metadata
                "metadata" if kind == Some("tool-result") => { map.next_value::<IgnoredAny>()?; },
                other => return Err(DeserializeError::unknown_field(other, match kind {
                    None => unreachable!(),
                    Some("text") => &["name", "value", "whitespace"],
                    Some("image") => &["id", "url", "path"],
                    Some("document") => &["id", "url", "path"],
                    Some("think") => &["value", "signature", "whitespace"],
                    Some("tool-use") => &["id", "name", "input"],
                    Some("tool-result") => &["id", "value", "whitespace", "metadata"],
                    Some(_) => unreachable!(),
                })),
            }
        }

        let Some(kind) = kind else { return Err(DeserializeError::missing_field("kind")) };
        // tool-use don't use value, process first
        if kind == "tool-use" {
            let Some(id) = tool_use_id else { return Err(DeserializeError::missing_field("id")) };
            let Some(name) = name else { return Err(DeserializeError::missing_field("name")) };
            let Some(input) = tool_use_input else { return Err(DeserializeError::missing_field("input")) };
            return Ok(ContentBlock::ToolUse(ToolUseContentBlock{ id, name, input }));
        // attachment don't use value, process first, too
        } else if matches!(kind, "image" | "document") {
            if file_id.is_none() && file_url.is_none() && file_path.is_none() {
                return Err(DeserializeError::custom(format!("{} content require at least one of id, url or path", kind)));
            }
            let kind = if kind == "image" { AttachmentKind::Image } else { AttachmentKind::Document };
            return Ok(ContentBlock::Attachment(AttachmentContentBlock { kind, file_id, url: file_url, file_path }));
        }

        // check value before whitespace don't have trailing whitespaces
        let Some(value) = value else { return Err(DeserializeError::missing_field("value")) };
        if value.trim_ascii_end().len() != value.len() {
            return Err(DeserializeError::custom("unexpected trailing whitespace in text content"));
        } else if let Some(position) = value.find(" \n") {
            return Err(DeserializeError::custom(format!("unexpected intermediate trailing whitespace at byte position {}", position)));
        }
        // then merge whitespace records
        let value = if let Some(whitespace) = whitespace {
            merge_trailing_whitespace_records(&value, whitespace)
                .map_err(|e| DeserializeError::custom(format!("failed to side unload: {}", e)))?
        } else { value.to_string() };

        match kind {
            "text" => Ok(ContentBlock::Text{ name, value }),
            "think" => Ok(ContentBlock::Thinking{
                value,
                // signature is not important in compatible api, no need to be too strict
                signature: signature.unwrap_or_default(),
            }),
            "tool-result" => Ok(ContentBlock::ToolResult(ToolResultContentBlock{
                id: tool_use_id.ok_or_else(|| DeserializeError::missing_field("id"))?,
                value,
                metadata: Vec::new(),
            })),
            _ => unreachable!(),
        }
    }
}
struct ContentBlockDeserializeSeed(Role);
impl<'de> DeserializeSeed<'de> for ContentBlockDeserializeSeed {
    type Value = ContentBlock;
    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error> where D: Deserializer<'de> {
        deserializer.deserialize_map(ContentBlockDeserializeVisitor(self.0))
    }
}

struct ContentDeserializeVisitor(Role);

impl<'de> DeserializeVisitor<'de> for ContentDeserializeVisitor {
    type Value = Vec<ContentBlock>;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("message content")
    }
    // accept numbers so that I can write 1 for not important content
    fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> where E: DeserializeError {
        Ok(vec![ContentBlock::Text{ name: None, value: v.to_string() }])
    }
    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> where E: DeserializeError {
        Ok(vec![ContentBlock::Text{ name: None, value: v.to_string() }])
    }
    fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error> where A: SeqAccess<'de> {
        let mut results = Vec::new();
        while let Some(element) = seq.next_element_seed(ContentBlockDeserializeSeed(self.0))? {
            results.push(element);
        }
        Ok(results)
    }
}
struct ContentDeserializeSeed(Role);
impl<'de> DeserializeSeed<'de> for ContentDeserializeSeed {
    type Value = Vec<ContentBlock>;
    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error> where D: Deserializer<'de> {
        deserializer.deserialize_any(ContentDeserializeVisitor(self.0))
    }
}

// to map value into value+whitespace 2 map keys, you must use a custom serialize
struct ContentBlockSerializeHelper<'a>(&'a ContentBlock);

impl<'a> Serialize for ContentBlockSerializeHelper<'a> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
        let mut map = serializer.serialize_map(None)?;
        match self.0 {
            ContentBlock::Text{ name, value } => {
                map.serialize_entry("kind", "text")?;
                if let Some(name) = name { map.serialize_entry("name", name)?; }
                let (trimmed_value, whitespace) = side_load_trailing_whitespaces(value);
                if whitespace.is_empty() {
                    map.serialize_entry("value", &value)?;
                } else {
                    map.serialize_entry("value", &trimmed_value)?;
                    map.serialize_entry("whitespace", &serde_json::to_string(&whitespace).map_err(SerializeError::custom)?)?;
                }
            },
            ContentBlock::Attachment(AttachmentContentBlock{ kind, file_id, url, file_path }) => {
                map.serialize_entry("kind", if kind.is_image() { "image" } else { "document" })?;
                if let Some(file_id) = file_id {
                    map.serialize_entry("id", file_id)?;
                }
                if let Some(file_url) = url {
                    map.serialize_entry("url", file_url)?;
                }
                if let Some(file_path) = file_path {
                    map.serialize_entry("path", file_path)?;
                }
            },
            ContentBlock::Thinking{ value, signature } => {
                map.serialize_entry("kind", "think")?;
                let (trimmed_value, whitespace) = side_load_trailing_whitespaces(value);
                if whitespace.is_empty() {
                    map.serialize_entry("value", &value)?;
                } else {
                    map.serialize_entry("value", &trimmed_value)?;
                    map.serialize_entry("whitespace", &serde_json::to_string(&whitespace).map_err(SerializeError::custom)?)?;
                }
                map.serialize_entry("signature", signature)?;
            },
            ContentBlock::ToolUse(ToolUseContentBlock{ id, name, input }) => {
                map.serialize_entry("kind", "tool-use")?;
                map.serialize_entry("id", id)?;
                map.serialize_entry("name", name)?;
                map.serialize_entry("input", &serde_json::to_string(input).map_err(SerializeError::custom)?)?;
            },
            ContentBlock::ToolResult(ToolResultContentBlock{ id, value, metadata }) => {
                map.serialize_entry("kind", "tool-result")?;
                map.serialize_entry("id", id)?;
                let (trimmed_value, whitespace) = side_load_trailing_whitespaces(value);
                if whitespace.is_empty() {
                    map.serialize_entry("value", &value)?;
                } else {
                    map.serialize_entry("value", &trimmed_value)?;
                    map.serialize_entry("whitespace", &serde_json::to_string(&whitespace).map_err(SerializeError::custom)?)?;
                }
                if !metadata.is_empty() {
                    map.serialize_entry("metadata", &serde_json::to_string(&metadata).map_err(SerializeError::custom)?)?;
                }
            },
        }
        map.end()
    }
}
struct ContentSerializeHelper<'a>(&'a [ContentBlock]);

impl<'a> Serialize for ContentSerializeHelper<'a> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
        let mut seq = serializer.serialize_seq(Some(self.0.len()))?;
        for element in self.0 {
            seq.serialize_element(&ContentBlockSerializeHelper(element))?;
        }
        seq.end()
    }
}

struct ThinkingDeserializeVisitor;
impl<'de> DeserializeVisitor<'de> for ThinkingDeserializeVisitor {
    type Value = Thinking;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("thinking mode")
    }
    fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E> where E: DeserializeError {
        Ok(Thinking::Switch(v))
    }
    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> where E: DeserializeError {
        match v {
            "low" => Ok(Thinking::Effort("low")),
            "high" => Ok(Thinking::Effort("high")),
            "max" => Ok(Thinking::Effort("max")),
            other => Err(DeserializeError::invalid_value(Unexpected::Str(other), &"true, false, low, high, max")),
        }
    }
}
impl<'de> Deserialize<'de> for Thinking {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error> where D: Deserializer<'de> {
        deserializer.deserialize_any(ThinkingDeserializeVisitor)
    }
}

struct RequestConfigDeserializeVisitor;

impl<'de> DeserializeVisitor<'de> for RequestConfigDeserializeVisitor {
    type Value = RequestConfig;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("request config")
    }
    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error> where A: MapAccess<'de> {
        let mut model = None;
        let mut thinking = None;
        let mut tool_names = None;
        let mut lazy_tool_names = None;
        let mut title_suggestion = None;
        while let Some(key) = map.next_key::<&str>()? {
            match key {
                "model" => model = Some(map.next_value::<&str>()?),
                "thinking" => thinking = Some(map.next_value()?),
                "tools" => tool_names = Some(map.next_value::<Vec<String>>()?),
                "lazy-tools" => lazy_tool_names = Some(map.next_value::<Vec<String>>()?),
                "title-suggestion" => title_suggestion = Some(map.next_value()?),
                other => return Err(DeserializeError::unknown_field(other,
                    &["model", "thinking", "tools", "title-suggestion"])),
            }
        }
        if let (Some(tool_names), Some(lazy_tool_names)) = (&tool_names, &lazy_tool_names) {
            let intersection = tool_names.iter().collect::<HashSet<_>>()
                .intersection(&lazy_tool_names.iter().collect()).map(|v| v.as_str()).collect::<Vec<_>>().join(", ");
            if !intersection.is_empty() {
                return Err(DeserializeError::custom(format!("tools and lazy-tools cannot have intersection: {}", intersection)));
            }
        }
        Ok(RequestConfig {
            model: model.map(|m| m.to_string()),
            thinking,
            tool_names,
            lazy_tool_names,
            title_suggestion: title_suggestion.unwrap_or(false),
        })
    }
}

impl<'de> Deserialize<'de> for RequestConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error> where D: Deserializer<'de> {
        deserializer.deserialize_map(RequestConfigDeserializeVisitor)
    }
}

// this is not used currently if you notice
impl Serialize for RequestConfig {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
        let mut map = serializer.serialize_map(None)?;
        if let Some(model) = &self.model { map.serialize_entry("model", model)?; }
        match self.thinking {
            None => {},
            Some(Thinking::Switch(false)) => { map.serialize_entry("thinking", &false)?; },
            Some(Thinking::Switch(true)) => { map.serialize_entry("thinking", &true)?; },
            Some(Thinking::Effort(effort)) => { map.serialize_entry("thinking", effort)?; },
        }
        if self.title_suggestion { map.serialize_entry("title-suggestion", &true)?; }
        if let Some(tool_names) = &self.tool_names { map.serialize_entry("tools", tool_names)?; }
        if let Some(lazy_tool_names) = &self.lazy_tool_names { map.serialize_entry("lazy-tools", lazy_tool_names)?; }
        map.end()
    }
}

// flatten header+extra, note that serde flatten don't support ordered map types like vec<(string, string)>
impl Serialize for ResponseMetadata {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
        let mut map = serializer.serialize_map(
            Some(6 + self.headers.len() + self.additional.len()))?;
        map.serialize_entry("start-time", &self.start_time)?;
        map.serialize_entry("status-code", &self.status_code)?;
        for (key, value) in &self.headers {
            map.serialize_entry(&format!("header-{}", key), value)?;
        }
        map.serialize_entry("complete-time", &self.complete_time)?;
        map.serialize_entry("model", &self.model)?;
        map.serialize_entry("provider-message-id", &self.provider_message_id)?;
        map.serialize_entry("stop-reason", &self.stop_reason)?;
        map.serialize_entry("usage", &self.usage)?;
        for (key, value) in &self.additional {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

struct SystemMessageIdsDeserializeVisitor;
impl<'de> DeserializeVisitor<'de> for SystemMessageIdsDeserializeVisitor {
    type Value = Vec<usize>;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("system message ids")
    }
    fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> where E: DeserializeError {
        Ok(vec![v as usize])
    }
    fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error> where A: SeqAccess<'de> {
        let mut result = Vec::new();
        while let Some(element) = seq.next_element()? {
            result.push(element);
        }
        Ok(result)
    }
}
struct SystemMessageIdsDeserializeSeed;
impl<'de> DeserializeSeed<'de> for SystemMessageIdsDeserializeSeed {
    type Value = Vec<usize>;
    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error> where D: Deserializer<'de> {
        deserializer.deserialize_any(SystemMessageIdsDeserializeVisitor)
    }
}

struct MessageDeserializeVisitor(MessageDeserializeSeed);

impl<'de> DeserializeVisitor<'de> for MessageDeserializeVisitor {
    // for system message, return its content in message.content
    type Value = Message;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("message body")
    }
    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error> where A: MapAccess<'de> {
        let mut content = None;
        let mut request_config = None;
        let mut system_message_ids = None;
        while let Some(key) = map.next_key::<&str>()? {
            match key {
                "content" => content = Some(map.next_value_seed(ContentDeserializeSeed(self.0.role))?),
                "system" if self.0.role.is_user() =>
                    system_message_ids = Some(map.next_value_seed(SystemMessageIdsDeserializeSeed)?),
                "request" if self.0.role.is_user() => request_config = Some(map.next_value()?),
                // currently no need to read additional information of existing messages
                "metadata" => { map.next_value::<IgnoredAny>()?; }
                other => return Err(DeserializeError::unknown_field(other, match self.0.role {
                    Role::System => &["content", "metadata"],
                    Role::User => &["content", "system", "request", "metadata"],
                    Role::Assistant => &["content", "metadata"],
                })),
            }
        }
        let Some(content) = content else { return Err(DeserializeError::missing_field("content")) };
        let system_message_ids = if let Some(ids) = system_message_ids {
            let input_length = ids.len();
            let nz_ids = ids.into_iter().filter_map(MessageId::new).collect::<Vec<_>>();
            if input_length != nz_ids.len() { return Err(DeserializeError::custom("contains invalid system id")) }
            nz_ids
        } else { Vec::new() };

        let MessageDeserializeSeed{ role, id, parent_id } = self.0;
        // cannot spread with different type: ..self.0
        Ok(Message{ role, id, parent_id, system_message_ids, content, request_config, response_metadata: None })
    }
}
#[derive(Clone)]
struct MessageDeserializeSeed {
    role: Role,
    id: MessageId,
    parent_id: Option<MessageId>,
}
impl MessageDeserializeSeed {
    // the serde::de::Error is a trait, in deserialize and visitor implementation,
    // it will call concrete deserializer's error type, that mean this outside function also need D and 'de
    // no, Visitor impl don't know Deserialize type, just let it pass a Error type is enough
    fn from_key<E>(role: Role, key: &str) -> Result<Self, E> where E: DeserializeError {

        let mut split = key[role.display().len() + 1..].trim().split('>');
        // unwrap: split have at least 1 element
        let id = split.next().unwrap().parse()
            .map_err(|_| E::custom("invalid message id, expected positive integer"))?;
        let id = MessageId::new(id)
            .ok_or_else(|| E::custom("invalid message id 0, expected positive value"))?;

        let parent_id = split.next().map(|pid| {
            let pid = pid.parse::<usize>()
                .map_err(|_| E::custom("invalid message parent id, expected positive integer"))?;
            let pid = MessageId::new(pid)
                .ok_or_else(|| E::custom("invalid parent message id 0, expected positive value"))?;
            if id == pid {
                return Err(E::invalid_value(Unexpected::Str(key), &"parent id not same as message id"));
            }
            Ok(pid)
        }).transpose()?;

        // intermediate system messages (also leading system messages) are not part of
        // message linked list but referenced by user message, should not have parent message
        if role.is_system() && parent_id.is_some() {
            return Err(E::custom("system message can not have parent id"));
        } else if role.is_assistant() && parent_id.is_none() {
            return Err(E::custom("assistant message must have parent id"));
        }
        Ok(MessageDeserializeSeed{ role, id, parent_id })
    }
}
impl<'de> DeserializeSeed<'de> for MessageDeserializeSeed {
    type Value = Message;
    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error> where D: Deserializer<'de> {
        deserializer.deserialize_map(MessageDeserializeVisitor(self))
    }
}

// custom serialize does not directly support nested map, that mean you need this
struct MessageSerializeHelper<'a>(&'a Message);

impl<'a> Serialize for MessageSerializeHelper<'a> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
        let size = 1
            + if self.0.request_config.is_some() { 1 } else { 0 }
            + if self.0.response_metadata.is_some() { 1 } else { 0 };
        let mut map = serializer.serialize_map(Some(size))?;
        map.serialize_entry("content", &ContentSerializeHelper(&self.0.content))?;
        if !self.0.system_message_ids.is_empty() {
            // this collect seems not efficient, and will result in block style values
            // but currently nothing is generating such message so ok
            map.serialize_entry("system", &self.0.system_message_ids.iter().map(|v| v.get()).collect::<Vec<_>>())?;
        }
        if let Some(request_config) = &self.0.request_config {
            if request_config.model.is_some()
                || request_config.thinking.is_some()
                || request_config.tool_names.is_some()
                || request_config.title_suggestion
            {
                map.serialize_entry("request", request_config)?;
            }
        }
        if let Some(response_metadata) = &self.0.response_metadata {
            map.serialize_entry("metadata", response_metadata)?;
        }
        map.end()
    }
}
// this serialize a document that include message key and value
impl Serialize for Message {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
        // you have lifetime errors for simple single usize value ??
        // let parent_id = if let Some(v) = self.parent_id { format_args!("<-{}", v) } else { format_args("") };
        let key = format!("{} {}{}", self.role.display(), self.id,
            if let Some(v) = self.parent_id { format!(">{}", v) } else { String::new() });
        let mut map = serializer.serialize_map(Some(1))?;
        map.serialize_entry(&key, &MessageSerializeHelper(self))?;
        map.end()
    }
}
impl Message {
    // create a document with a message key to this value,
    // which is the current solution that yaml file cannot write back
    pub fn to_string(&self) -> Result<String> {
        Ok(serde_yaml_ng::to_string(self)?)
    }
}

pub struct SessionDeserializeResult {
    pub name: String,
    pub workspace: Option<PathBuf>,
    // this is filled array compared to real session object's sparse array
    pub messages: Vec<Message>,
}
struct SessionDeserializeVisitor;

impl<'de> DeserializeVisitor<'de> for SessionDeserializeVisitor {
    type Value = SessionDeserializeResult;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("session")
    }
    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error> where A: MapAccess<'de> {
        let mut name = None;
        let mut workspace = None;
        let mut messages = Vec::new();
        while let Some(key) = map.next_key::<&str>()? {
            match key {
                "name" => name = Some(map.next_value()?),
                "workspace" => workspace = Some(map.next_value()?),
                // metadata key may vary, no need to precisely read them
                "metadata" => { map.next_value::<IgnoredAny>()?; },
                key => messages.push(map.next_value_seed(MessageDeserializeSeed::from_key(if key.starts_with("system ") {
                    Role::System
                } else if key.starts_with("user ") {
                    Role::User
                } else if key.starts_with("assistant ") {
                    Role::Assistant
                } else {
                    return Err(DeserializeError::unknown_field(key,
                        &["name", "workspace", "metadata", "system", "user", "assistant"]));
                }, key)?)?),
            }
        }
        let name = name.ok_or_else(|| DeserializeError::missing_field("name"))?;
        if messages.is_empty() { return Err(DeserializeError::custom("missing system, user or assistant message")); }
        Ok(SessionDeserializeResult { name, workspace, messages })
    }
}
// outermost struct cannot seed
impl<'de> Deserialize<'de> for SessionDeserializeResult {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error> where D: Deserializer<'de> {
        deserializer.deserialize_map(SessionDeserializeVisitor)
    }
}

// pure/static validation that only look into session data, return session and error messages
pub fn validate(original_value: &str, deserialize_result: SessionDeserializeResult) -> (Session, Vec<String>) {
    let mut errors = Vec::new();
    macro_rules! raise { ($($arg:tt)*) => {{ errors.push(format!($($arg)*)); }} }

    // only validate intermediate trailing whitespaces,
    // don't validate overall leading and trailing whitespace, it's normal to have trailing or leading empty lines and new lines
    if let Some(position) = original_value.trim().find(" \n") {
        raise!("unexpected intermediate trailing whitespace, byte index {}", position);
    }

    let SessionDeserializeResult{ name, workspace, messages } = deserialize_result;

    // unwrap: validated messages is not empty
    let sparse_array_size = messages.iter().map(|m| m.id).max().unwrap().get() + 1;
    let mut sparse_messages = std::iter::repeat_with(|| None).take(sparse_array_size).collect::<Vec<_>>();
    // 1. convert to sparse array
    for message in messages {
        // and check duplicate message id by the way
        if sparse_messages[message.id.get()].is_some() {
            raise!("message[{}]: duplicate message id", message.id);
        } else {
            // ???
            // sparse_messages[message.id.get()] = Some(message);
            let index = message.id.get();
            sparse_messages[index] = Some(message);
        }
    }
    let messages = Messages(sparse_messages);

    // ordered id of loops, e.g. 6>2>3>5>4>2 (legend: id>pid) results in loop 2,3,5,4,2
    // then save 2,3,4,5 here for comparison, or else you need to compare 2354 == 3542 == 5423 == 4235
    let mut reported_loops = Vec::<Vec<MessageId>>::new();
    // 2. validate parent relationship
    for message in messages.iter() {
        // following validations not related to root message
        let Some(parent_id) = message.parent_id else { continue };

        // 2.1. report once invalid parent id
        let Some(parent_message) = messages.get(parent_id) else {
            raise!("message[{}]: parent-id {} not found", message.id, parent_id);
            continue;
        };
        // 2.2. role relationship
        if parent_message.role.is_system() {
            raise!("message[{}]: parent message cannot be system message", message.id);
        } else if !matches!((message.role, parent_message.role),
            (Role::User,  Role::Assistant) | (Role::Assistant, Role::User))
        {
            raise!("message[{}]: unexpected parent message role relationship, {}>{}",
                message.id, message.role.display(), parent_message.role.display());
        }
        // 2.3. parent id loop, need to do this for every node,
        // if you start from root or leaf, may miss pure loop without any root or leaf
        let mut path = vec![message.id];
        let mut next_id = message.parent_id;
        while let Some(current_id) = next_id {
            if let Some(parent_id_position) = path.iter().position(|v| *v == current_id) {
                // find a loop
                // this is super complex, you'd better really have a way to trigger it
                let r#loop = &path[parent_id_position..];
                // chain the duplicate id to make it visually looped
                let formatted_loop = format!("{}", r#loop.iter()
                    .chain(std::iter::once(&r#loop[0]))
                    .map(|id| id.get().to_string()).collect::<Vec<_>>().join(">"));
                let mut r#loop = r#loop.iter().copied().collect::<Vec<_>>();
                r#loop.sort_unstable();
                if !reported_loops.iter().any(|e| e.len() == r#loop.len() && e.iter().zip(r#loop.iter()).all(|(e, n)| e == n)) {
                    reported_loops.push(r#loop);
                    raise!("message parent-id loop: {}", formatted_loop);
                }
                break;
            }
            // ignore invalid parent id because already raised
            let Some(parent_message) = messages.get(current_id) else { break };
            path.push(current_id);
            next_id = parent_message.parent_id;
        }
    }

    // 3. tool use id reference
    for message in messages.iter().filter(|m| m.role.is_user()) {

        // don't directly skip when there is no parent-id, the message may still contain tool-result
        let mut tool_use_ids = message.parent_id
            // except really no parent id, regard invalid parent id out of range of
            // sparse array and invalid parent id into gaps in sparse array as no parent id
            .and_then(|id| messages.get(id))
            .map(|parent_message| parent_message.content.iter().fold(HashSet::new(),
                |mut acc, block| { if let ContentBlock::ToolUse(b) = block { acc.insert(&b.id); } acc }))
            .unwrap_or_default();
        let mut tool_result_ids = HashSet::new();
        for (block_index, block) in message.content.iter().enumerate() {
            if let ContentBlock::ToolResult(ToolResultContentBlock{ id, .. }) = block {
                if !tool_result_ids.insert(id) {
                    raise!("message[{}].content[{}]: duplicate tool result id {}", message.id, block_index, id);
                }
                if !tool_use_ids.remove(id) {
                    raise!("message[{}].content[{}]: tool result id {} not found in parent message tool use blocks", message.id, block_index, id);
                }
            }
        }
        // while allow leaf user message to be incomplete
        if messages.iter().any(|m| m.parent_id == Some(message.id)) && !tool_use_ids.is_empty() {
            let tool_use_ids = tool_use_ids.into_iter().map(|v| v.as_str()).collect::<std::collections::BinaryHeap<_>>().into_sorted_vec();
            raise!("message[{}]: parent message tool use blocks not fully responded, remaining: {}", message.id, tool_use_ids.join(", "));
        }
    }

    (Session{ name, workspace, messages }, errors)
}

impl std::str::FromStr for Session {
    type Err = anyhow::Error;
    fn from_str(original_value: &str) -> Result<Self> {
        let session = serde_yaml_ng::from_str(original_value)?;
        let (session, errors) = validate(original_value, session);
        if !errors.is_empty() {
            anyhow::bail!("validation errors:\n  {}", errors.join("\n  "));
        }
        Ok(session)
    }
}
