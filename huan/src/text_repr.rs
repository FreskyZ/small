#![allow(clippy::absurd_extreme_comparisons)] // it's natural to compare <=0 when you are already validating ==0
use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt;
use anyhow::Result;
use chrono::Utc;
use serde::{Serialize, Serializer, Deserialize, Deserializer};
use serde::de::{DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Unexpected};
use serde::de::{Error as DeserializeError, Visitor as DeserializeVisitor};
use serde::ser::{Error as SerializeError, SerializeMap as _, SerializeSeq as _};
use crate::session::{Message, RequestConfig, ResponseMetadata, Session, ToolUseContentBlock};
use crate::session::{Thinking, Role, ContentBlock, FileUploadConfig, ToolResultContentBlock, FileContentBlock};

// text representation, serializing and deserializing

// without serde(rename), you use this
// while this is not used in text repr, this is used in response data deserialization
impl Serialize for Role {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
        serializer.serialize_str(self.display())
    }
}

// merge trailing whitespace records into trimmed value, the records are created by side_load function
fn merge_trailing_whitespace_records(trimmed_value: &str, records: Vec<(usize, String)>) -> Result<String, String> {
    let mut b = String::new();
    let mut records = records;
    // NOTE this can \n because the content is guaranteed to \n
    for (line_index, line) in trimmed_value.lines().enumerate() {
        b.push_str(line);
        if let Some(record_index) = records.iter().position(|r| r.0 == line_index) {
            // use remove for later easy to check records should be empty
            b.push_str(&records.remove(record_index).1);
        }
        b.push('\n');
    }
    // pop last redundent newline
    b.pop();
    if !records.is_empty() {
        return Err(format!("side map line number out of range {:?}", records.into_iter().map(|r| r.0).collect::<Vec<_>>()));
    }
    Ok(b)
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

struct FileUploadConfigDeserializeVisitor;

impl<'de> DeserializeVisitor<'de> for FileUploadConfigDeserializeVisitor {
    type Value = FileUploadConfig;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("file upload config")
    }
    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error> where A: MapAccess<'de> {
        let mut purpose = None;
        let mut expire_time = None;
        while let Some(key) = map.next_key::<&str>()? {
            match key {
                "purpose" => {
                    let value = map.next_value::<&str>()?;
                    if matches!(value, "user-data" | "text-recognition" | "rich-layout-recognition") {
                        purpose = Some(value.to_string());
                    } else {
                        return Err(DeserializeError::invalid_value(
                            Unexpected::Str(value), &"user-data, text-recognition, rich-layout-recognition"));
                    }
                },
                "expire-time" => expire_time = Some(map.next_value()?),
                other => return Err(DeserializeError::unknown_field(other, &["purpose", "expire-time"])),
            }
        }
        let Some(purpose) = purpose else { return Err(DeserializeError::missing_field("purpose")) };
        if let Some(expire_time) = expire_time && expire_time > Utc::now() {
            return Err(DeserializeError::custom("file upload config expired, for now I decide this to be an error"));
        }
        Ok(FileUploadConfig { purpose, expire_time })
    }
}

impl<'de> Deserialize<'de> for FileUploadConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error> where D: Deserializer<'de> {
        deserializer.deserialize_map(FileUploadConfigDeserializeVisitor)   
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
        let mut upload_config = None;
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
                "whitespace" if matches!(kind, Some("text" | "think" | "tool-result")) =>
                    whitespace = Some(serde_json::from_str::<Vec<(usize, String)>>(map.next_value::<&str>()?)
                        .map_err(|e| DeserializeError::invalid_value(Unexpected::Str(&format!("{}", e)), &"valid json value"))?),
                "signature" if kind == Some("think") => signature = Some(map.next_value()?),
                "id" if matches!(kind, Some("image" | "document")) => file_id = Some(map.next_value()?),
                "url" if kind == Some("image") => file_url = Some(map.next_value()?),
                "path" if matches!(kind, Some("image" | "document")) => file_path = Some(map.next_value()?),
                "upload" if matches!(kind, Some("image" | "document")) => upload_config = Some(map.next_value()?),
                "id" if matches!(kind, Some("tool-use" | "tool-result")) => tool_use_id = Some(map.next_value()?),
                // tool use input is inline json
                "input" if kind == Some("tool-use") =>
                    // // not this, sometimes underlying deserializer cannot provide a borrowed string,
                    // // like when there is escape in the original text
                    // tool_use_input = Some(serde_json::from_str::<serde_json::Value>(map.next_value::<&str>()?)
                    // // not this, this calls generic impl<T> Deserialize for Cow<T>
                    // // which calls T::Owned::deserialize which always calls String::deserialize and lose the str benefit
                    // tool_use_input = Some(serde_json::from_str::<serde_json::Value>(map.next_value::<Cow<str>>()?.as_ref())
                    // // the correct answer is this, serde has impl Deserializer for Cow<str>,
                    // // and has #[serde(borrow)] for Cow<str> struct fields, but don't have this, why?
                    tool_use_input = Some(serde_json
                        ::from_str::<serde_json::Value>(map.next_value_seed(CowStrDeserializeSeed)?.as_ref())
                        .map_err(|e| DeserializeError::invalid_value(Unexpected::Str(&format!("{}", e)), &"valid json value"))?),
                // no need to precisely read tool execution metadata
                "metadata" if kind == Some("tool-result") => { map.next_value::<IgnoredAny>()?; },
                other => return Err(DeserializeError::unknown_field(other, match kind {
                    None => unreachable!(),
                    Some("text") => &["name", "value", "whitespace"],
                    Some("image") => &["id", "url", "path", "upload"],
                    Some("document") => &["id", "path", "upload"],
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
        // file don't use value, process first, too
        } else if kind == "image" {
            if let Some(file_id) = file_id {
                if file_url.is_some() || file_path.is_some() || upload_config.is_some() {
                    return Err(DeserializeError::custom(concat!("oh to make type definition simple, ",
                        "url, path and upload config is not preserved if file id is provided, ",
                        "to avoid forget when this value really supports write back, an error is thrown here, ",
                        "you can move them to comments for now")));
                }
                return Ok(ContentBlock::File(FileContentBlock::ImageFileId(file_id)));
            } else if let Some(file_url) = file_url {
                if file_path.is_some() || upload_config.is_some() {
                    return Err(DeserializeError::custom(concat!("oh to make type definition simple, ",
                        "path and upload config is not preserved if file url is provided, ",
                        "to avoid forget when this value really supports write back, an error is thrown here, ",
                        "you can move them to comments for now")));
                }
                return Ok(ContentBlock::File(FileContentBlock::ImageUrl(file_url)));
            } else {
                let Some(file_path) = file_path else { return Err(DeserializeError::missing_field("path")) };
                return Ok(ContentBlock::File(FileContentBlock::InlineImage{ path: file_path, upload_config }));
            }
        } else if kind == "dpcument" {
            if let Some(file_id) = file_id {
                if file_url.is_some() || file_path.is_some() || upload_config.is_some() {
                    return Err(DeserializeError::custom(concat!("oh to make type definition simple, ",
                        "url, path and upload config is not preserved if file id is provided, ",
                        "to avoid forget when this value really supports write back, an error is thrown here, ",
                        "you can move them to comments for now")));
                }
                return Ok(ContentBlock::File(FileContentBlock::DocumentFileId(file_id)));
            } else {
                let Some(file_path) = file_path else { return Err(DeserializeError::missing_field("path")) };
                return Ok(ContentBlock::File(FileContentBlock::InlineDocument{ path: file_path, upload_config }));
            }
        }

        // check value before whitespace don't have trailing whitespaces
        let Some(value) = value else { return Err(DeserializeError::missing_field("value")) };
        if value.trim_ascii_end().len() != value.len() {
            return Err(DeserializeError::invalid_value(Unexpected::Str("trailing whitespaces"), &"none"));
        } else if let Some(position) = value.find(" \n") {
            return Err(DeserializeError::invalid_value(Unexpected::Str(&format!("intermediate trailing whitespaces, {}", position)), &"none"));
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

// split trailing whitespaces into a side map, for last line, also include trailing empty lines
fn side_load_trailing_whitespaces(original_value: &str) -> (String, Vec<(usize, String)>) {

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

struct FileUploadConfigSerializeHelper<'a>(&'a FileUploadConfig);

impl<'a> Serialize for FileUploadConfigSerializeHelper<'a> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("purpose", &self.0.purpose)?;
        if let Some(expire_time) = &self.0.expire_time {
            map.serialize_entry("expire-time", expire_time)?;
        }
        map.end()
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
            ContentBlock::File(block) => match block {
                FileContentBlock::ImageFileId(file_id) => {
                    map.serialize_entry("kind", "image")?;
                    map.serialize_entry("id", file_id)?;
                },
                FileContentBlock::DocumentFileId(file_id) => {
                    map.serialize_entry("kind", "document")?;
                    map.serialize_entry("id", file_id)?;
                },
                FileContentBlock::ImageUrl(url) => {
                    map.serialize_entry("kind", "image")?;
                    map.serialize_entry("url", url)?;
                },
                FileContentBlock::InlineImage{ path, upload_config } => {
                    map.serialize_entry("kind", "image")?;
                    map.serialize_entry("path", path)?;
                    if let Some(upload_config) = upload_config {
                        map.serialize_entry("upload", &FileUploadConfigSerializeHelper(upload_config))?;
                    }
                },
                FileContentBlock::InlineDocument{ path, upload_config } => {
                    map.serialize_entry("kind", "document")?;
                    map.serialize_entry("path", path)?;
                    if let Some(upload_config) = upload_config {
                        map.serialize_entry("upload", &FileUploadConfigSerializeHelper(upload_config))?;
                    }
                },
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
        let mut title = None;
        let mut thinking = None;
        let mut tool_names = None;
        while let Some(key) = map.next_key::<&str>()? {
            match key {
                "model" => model = Some(map.next_value::<&str>()?),
                "title" => title = Some(map.next_value()?),
                "think" => thinking = Some(map.next_value()?),
                // can vec string be here? yes
                // can option vec string be here?
                "tools" => tool_names = Some(map.next_value()?),
                other => return Err(DeserializeError::unknown_field(other,
                    &["model", "title", "think", "tools"])),
            }
        }
        Ok(RequestConfig {
            model: model.map(|m| m.to_string()),
            title: title.unwrap_or(false),
            thinking,
            tool_names,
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
            Some(Thinking::Switch(false)) => { map.serialize_entry("think", &false)?; },
            Some(Thinking::Switch(true)) => { map.serialize_entry("think", &true)?; },
            Some(Thinking::Effort(effort)) => { map.serialize_entry("think", effort)?; },
        }
        if self.title { map.serialize_entry("title", &true)?; }
        if let Some(tool_names) = &self.tool_names { map.serialize_entry("tools", tool_names)?; }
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
        while let Some(key) = map.next_key::<&str>()? {
            match key {
                "content" => content = Some(map.next_value_seed(ContentDeserializeSeed(self.0.role))?),
                "request" if self.0.role.is_user() || self.0.role.is_system() =>
                    request_config = Some(map.next_value()?),
                // no need to deserialize additional information of completed messages
                "metadata" => { map.next_value::<IgnoredAny>()?; }
                other => return Err(DeserializeError::unknown_field(other, match self.0.role {
                    Role::System | Role::User => &["content", "metadata"],
                    Role::Assistant => &["content", "metadata", "request", "response"],
                })),
            }
        }
        let Some(content) = content else { return Err(DeserializeError::missing_field("content")); };
        let MessageDeserializeSeed{ role, id, parent_id } = self.0;
        // cannot spread with different type: ..self.0
        Ok(Message{ role, id, parent_id, content, request_config, response_metadata: None })
    }
}
#[derive(Clone)]
struct MessageDeserializeSeed {
    role: Role,
    id: usize,
    parent_id: Option<usize>,
}
impl MessageDeserializeSeed {
    // the serde::de::Error is a trait, in deserialize and visitor implementation,
    // it will call concrete deserializer's error type, that mean this outside function also need D and 'de
    // no, Visitor impl don't know Deserialize type, just let it pass a Error type is enough
    fn from_key<E>(role: Role, key: &str) -> Result<Self, E> where E: DeserializeError {

        let mut split = key[role.display().len() + 1..].trim().split('>');
        // unwrap: split have at least 1 element
        let id = split.next().unwrap().parse().map_err(|_| E::invalid_value(Unexpected::Str(key), &"message id"))?;
        if id <= 0 { return Err(E::invalid_value(Unexpected::Str(key), &"positive value")) }

        let parent_id = split.next().map(|pid| {
            let pid = pid.parse::<usize>().map_err(|_| E::invalid_value(Unexpected::Str(key), &"message parent id"))?;
            if pid <= 0 { return Err(E::invalid_value(Unexpected::Str(key), &"positive value")) }
            else if id == pid { return Err(E::invalid_value(Unexpected::Str(key), &"parent id not same as message id")) }
            Ok(pid)
        }).transpose()?;

        if role.is_system() && parent_id.is_some() {
            // TODO will allow system message in the middle
            // return Err(E::invalid_value(Unexpected::Str(key), &"system message not have parent id"));
        } else if role.is_assistant() && parent_id.is_none() {
            return Err(E::invalid_value(Unexpected::Str(key), &"assistant message to have parent id"));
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
        if let Some(request_config) = &self.0.request_config {
            if request_config.model.is_some()
                || request_config.thinking.is_some()
                || request_config.tool_names.is_some()
                || request_config.title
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

struct SessionDeserializeVisitor;

impl<'de> DeserializeVisitor<'de> for SessionDeserializeVisitor {
    type Value = Session;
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
                    return Err(DeserializeError::unknown_field(key, &["name", "system", "user", "assistant"]));
                }, key)?)?),
            }
        }
        let name = name.ok_or_else(|| DeserializeError::missing_field("name"))?;
        if messages.is_empty() { return Err(DeserializeError::missing_field("system, user or assistant")); }
        Ok(Session { name, workspace: workspace.unwrap_or_default(), messages })
    }
}
// outermost struct cannot seed
impl<'de> Deserialize<'de> for Session {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error> where D: Deserializer<'de> {
        deserializer.deserialize_map(SessionDeserializeVisitor)
    }
}

pub fn from_str(original_value: &str) -> Result<Session> {
    let mut errors = Vec::new();
    macro_rules! raise { ($($arg:tt)*) => {{ errors.push(format!($($arg)*)); }} }

    // only validate intermediate trailing whitespaces,
    // don't validate overall leading and trailing whitespace, it's normal to have trailing or leading empty lines and new lines
    if let Some(position) = original_value.trim().find(" \n") {
        raise!("unexpected intermediate trailing whitespace, byte index {}", position);
    }

    let session: Session = serde_yaml_ng::from_str(original_value)?;

    let mut message_ids = HashSet::new();
    for message in &session.messages {
        // 1. duplicate message id
        if !message_ids.insert(message.id) {
            raise!("message[{}]: duplicate message id", message.id);
        }

        // 2. parent id and parent role relationship
        if let Some(parent_id) = message.parent_id {
            if let Some(parent_message) = session.try_get(parent_id) {
                if !matches!((message.role, parent_message.role),
                    | (Role::User, Role::System) | (Role::User,  Role::Assistant) | (Role::Assistant, Role::User))
                {
                    raise!("message[{}]: unexpected parent message role relationship, {}, {}",
                        message.id, message.role.display(), parent_message.role.display());
                }
            } else {
                raise!("message[{}]: parent-id {} not exist", message.id, parent_id);
            }
        }

        // 3. parent id loops
        let mut path = HashSet::new();
        path.insert(message.id);
        let mut next_parent_id = message.parent_id;
        while let Some(parent_id) = next_parent_id {
            if let Some(parent_message) = session.try_get(parent_id) {
                if !path.insert(parent_message.id) {
                    raise!("loop in parent relationship, path: {:?}", path);
                    break;
                }
                next_parent_id = parent_message.parent_id;
            } else { break; } // else raised error in previous step
        }
    }

    // 6. tool use id reference
    for message in session.messages.iter().filter(|m| m.role.is_user()) {
        let Some(parent_id) = message.parent_id else { continue; };
        // already raised error
        let Some(parent_message) = session.try_get(parent_id) else { continue; };
        // skip parent message is system
        if parent_message.role.is_system() { continue; }

        let mut tool_use_ids = parent_message.content.iter().fold(HashSet::new(),
            |mut acc, block| { if let ContentBlock::ToolUse(b) = block { acc.insert(&b.id); } acc });
        for (block_index, block) in message.content.iter().enumerate() {
            if let ContentBlock::ToolResult(ToolResultContentBlock{ id, .. }) = block {
                // clippy want to use &&, but remove is a major operation and should not hide inside condition
                if !tool_use_ids.remove(id) {
                    raise!("message[{}].content[{}]: tool use id not found in parent message tool use ids, {}, {:?}",
                        message.id, block_index, id, tool_use_ids);
                }
            }
        }
        // allow leaf user message to be incomplete
        if session.messages.iter().any(|m| m.parent_id == Some(message.id)) && !tool_use_ids.is_empty() {
            raise!("message[{}]: parent message tool use id not fully responded, remaining {:?}", message.id, tool_use_ids);
        }
    }

    if !errors.is_empty() {
        anyhow::bail!("validation errors:\n  {}", errors.join("\n  "));
    }
    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;

#[test]
fn test_read() {
    use std::assert_matches;

    let session = from_str(&vec![
        "name: session name",
        "metadata: 2026-10-22T07:59:01Z",
        "",
        "system 1:",
        "  content: You are a coding agent",
        "  request:",
        "    tools: [read, write]",
        "",
        "user 2>1:",
        "  content:",
        "    summary source code file src/main.rs",
        "  request:",
        "    think: high",
        "",
        "assistant 3>2:",
        "  content:",
        "  - kind: think",
        "    value: reasoning content",
        "    signature: signature content",
        "  - kind: text",
        "    value: normal content",
        "  - kind: tool-use",
        "    id: tool-call-id-1",
        "    name: read-file",
        "    # although you can inline json inside yaml line, there is no need to do that",
        "    input: '{ \"pathname\": \"src/main.rs\" }'",
        "  - kind: tool-use",
        "    # even chat completion api support parallel tool calls if you didn't notice",
        "    id: tool-call-id-2",
        "    name: read-file",
        "    input: '{ \"pathname\": \"src/session.rs\" }'",
        "  # store some of the response information in case they are useful",
        "  metadata:",
        "    create-time: 1",
        "    status-code: 200",
        "    header-x-ds-trace-id: x-ds-trace-id1",
        "    header-date: Sun, 25 Oct 2026 08:47:50 GMT",
        "    header-eo-log-uuid: eo-log-uuid1",
        "    model: deepseek-flasher",
        "    complete-time: 2026-10-23T06:29:10Z",
        "    token-usage: 42/325/799",
        "",
        "user 4>3:",
        "  content:",
        "  - kind: text",
        "    name: additional-manual-description",
        "    value: additional manual description",
        "  - kind: tool-result",
        "    id: tool-call-id-1",
        "    value: |-",
        "      use std::fs...",
        "      ...",
        "      struct Message...",
        "",
        "      fn read_session...",
        "      fn test_read...",
        "    metadata:",
        "      create-time: 2",
        "      complete-time: etc.1",
        "      file-size: etc.2",
        "      return-size: etc.3",
        "      git-version: etc.4",
        "  - kind: tool-result",
        "    id: tool-call-id-2",
        "    value: |-",
        "      use std::collections::{HashMap, BinaryHeap};...",
        "      ...",
    ].join("\n")).expect("deserialization failed");

    assert_eq!(session.name, "session name");
    assert_eq!(session.messages.len(), 4);
    assert_eq!(session.messages[0].id, 1);
    assert_eq!(session.messages[0].parent_id, None);
    assert_matches!(session.messages[0].role, Role::System);
    // TODO
    // assert!(session.messages[0].request_config.is_none());
    assert!(session.messages[0].response_metadata.is_none());
    assert_eq!(session.messages[0].content.len(), 1);
    let ContentBlock::Text{ name, value } = &session.messages[0].content[0] else {
        panic!("session.message[0].content[0] is not text");
    };
    assert!(name.is_none());
    assert_eq!(value, "You are a coding agent");
    assert_eq!(session.messages[1].id, 2);
    assert_eq!(session.messages[1].parent_id, Some(1));
    assert_matches!(session.messages[1].role, Role::User);
    // TODO
    // assert!(session.messages[1].request_config.is_none());
    assert!(session.messages[1].response_metadata.is_none());
    assert_eq!(session.messages[1].content.len(), 1);
    let ContentBlock::Text{ name, value } = &session.messages[1].content[0] else {
        panic!("session.messages[1].content is not plain text");
    };
    assert!(name.is_none());
    assert_eq!(value, "summary source code file src/main.rs");
    assert_eq!(session.messages[2].id, 3);
    assert_eq!(session.messages[2].parent_id, Some(2));
    assert_matches!(session.messages[2].role, Role::Assistant);
    assert_eq!(session.messages[2].content.len(), 4);
    assert_matches!(&session.messages[2].content[0], ContentBlock::Thinking{ value, .. } if value == "reasoning content");
    assert_matches!(&session.messages[2].content[1], ContentBlock::Text{ value, .. } if value == "normal content");
    let ContentBlock::ToolUse(ToolUseContentBlock{ id, name, input }) = &session.messages[2].content[2] else {
        panic!("session.messages[2].content[2] not toolcall");
    };
    assert_eq!(id, "tool-call-id-1");
    assert_eq!(name, "read-file");
    assert_eq!(input, &serde_json::json!({ "pathname": "src/main.rs" }));
    let ContentBlock::ToolUse(ToolUseContentBlock{ id, name, input }) = &session.messages[2].content[3] else {
        panic!("session.messages[2].content[3] not toolcall");
    };
    assert_eq!(id, "tool-call-id-2");
    assert_eq!(name, "read-file");
    assert_eq!(input, &serde_json::json!({ "pathname": "src/session.rs" }));
    // TODO
    // assert!(session.messages[2].request_config.is_none());
    assert!(session.messages[2].response_metadata.is_none());

    assert_eq!(session.messages[3].id, 4);
    assert_eq!(session.messages[3].parent_id, Some(3));
    assert_matches!(session.messages[3].role, Role::User);
    assert_eq!(session.messages[3].content.len(), 3);
    assert_matches!(&session.messages[3].content[0], ContentBlock::Text{ value, name }
        if name.as_deref() == Some("additional-manual-description") && value == "additional manual description");
    let ContentBlock::ToolResult(ToolResultContentBlock{ id, value, metadata }) = &session.messages[3].content[1] else {
        panic!("session.messages[3].content[1] not toolcall");
    };
    assert_eq!(id, "tool-call-id-1");
    assert_eq!(value, "use std::fs...\n...\nstruct Message...\n\nfn read_session...\nfn test_read...");
    assert_eq!(metadata.len(), 0);
    let ContentBlock::ToolResult(ToolResultContentBlock{ id, value, metadata }) = &session.messages[3].content[2] else {
        panic!("session.messages[3].content[2] not toolcall");
    };
    assert_eq!(id, "tool-call-id-2");
    assert_eq!(value, "use std::collections::{HashMap, BinaryHeap};...\n...");
    assert_eq!(metadata.len(), 0);

    let session = from_str(&vec![
        "name: session name",
        "user 1:",
        "  content:",
        "  - kind: text",
        "    name: additional-manual-description",
        "    value: additional manual description",
        "  - kind: image",
        "    name: test.jpg",
    ].join("\n")).expect("deserialization failed");

    assert_eq!(session.name, "session name");
    assert_eq!(session.messages.len(), 1);
    assert!(session.messages[0].role.is_user());
    assert_eq!(session.messages[0].id, 1);
    assert!(session.messages[0].parent_id.is_none());
    assert_eq!(session.messages[0].content.len(), 2);
    assert_matches!(&session.messages[0].content[0], ContentBlock::Text{ value, name }
        if name.as_deref() == Some("additional-manual-description") && value == "additional manual description");
    let ContentBlock::File(FileContentBlock::InlineImage{ path, upload_config }) = &session.messages[0].content[1] else {
        panic!("messages[0].content[1] is not file");
    };
    assert_eq!(path, "test.jpg");
    assert!(upload_config.is_none());
}

#[test]
fn test_read_errors() {

    let Err(error) = from_str("name: name\nuser 1>2:\n  content:\n    something1\nassistant 2>1:\n  content:\n    something2") else { panic!("unexpectedly pass") };
    assert!(error.to_string().contains("loop in parent relationship"), "{}", error);

    let Err(error) = from_str("name: name\nuser 1>2:\n  content:\n  - kind: file\n    name: not-exist.jpg") else { panic!("unexpectedly pass") };
    assert!(error.to_string().contains("file name not-exist.jpg not found"), "{}", error);
}

#[test]
fn test_write() {
    use chrono::Utc;
    use chrono::TimeZone;

    assert_eq!(serde_yaml_ng::to_string(&Message {
        id: 3,
        parent_id: Some(2),
        role: Role::Assistant,
        content: vec![
            ContentBlock::Thinking{
                value: "why do you enable reasoning for this simple work?".to_string(),
                signature: "12345678-1234-1234-123456".to_string(),
            },
            ContentBlock::Text{
                value: "let me read the files...".to_string(),
                name: None,
            },
            ContentBlock::ToolUse(ToolUseContentBlock{
                id: "id1".to_string(),
                name: "read-file".to_string(),
                input: serde_json::json!({ "pathname": "src/main.rs" }),
            }),
            ContentBlock::ToolUse(ToolUseContentBlock{
                id: "id2".to_string(),
                name: "read-file".to_string(),
                input: serde_json::json!({ "pathname": "src/session.rs" }),
            }),
        ],
        request_config: None,
        response_metadata: Some(ResponseMetadata{
            start_time: Utc.with_ymd_and_hms(2026, 10, 31, 12, 33, 0).unwrap(),
            complete_time: Utc.with_ymd_and_hms(2026, 10, 31, 12, 35, 0).unwrap(),
            status_code: 200,
            headers: vec![("x-ds-trace-id".to_string(), "x-ds-trace-id-1".to_string())],
            model: "deepseek-flasher".to_string(),
            provider_message_id: "their-message-id".to_string(),
            stop_reason: "tool_use".to_string(),
            usage: r#"{"input_tokens":400,"cache_read_input_tokens":0,"output_tokens":40}"#.to_string(),
            additional: Vec::new(),
        }),
    }).expect("failed to serialize"), vec![
        "assistant 3>2:",
        // by the way, if you forgget the untagged, it will be content: !Blocks
        "  content:",
        "  - kind: think",
        "    value: why do you enable reasoning for this simple work?",
        "    signature: 12345678-1234-1234-123456",
        "  - kind: text",
        "    value: let me read the files...",
        "  - kind: tool-use",
        "    id: id1",
        "    name: read-file",
        "    input: '{\"pathname\":\"src/main.rs\"}'",
        "  - kind: tool-use",
        "    id: id2",
        "    name: read-file",
        "    input: '{\"pathname\":\"src/session.rs\"}'",
        "  metadata:",
        "    start-time: 2026-10-31T12:33:00Z",
        "    status-code: 200",
        "    header-x-ds-trace-id: x-ds-trace-id-1",
        "    complete-time: 2026-10-31T12:35:00Z",
        "    model: deepseek-flasher",
        "    provider-message-id: their-message-id",
        "    stop-reason: tool_use",
        r#"    usage: '{"input_tokens":400,"cache_read_input_tokens":0,"output_tokens":40}'"#, "",
    ].join("\n"));

    assert_eq!(serde_yaml_ng::to_string(&Message {
        id: 5,
        parent_id: Some(42),
        role: Role::Assistant,
        content: vec![ContentBlock::Text{ name: None, value: "this file contains...\nand this file...".to_string() }],
        request_config: None,
        response_metadata: None,
    }).expect("failed to serialize"), vec![
        "assistant 5>42:",
        // what's this |-
        // compare to |, |- means remove trailing new line
        "  content:",
        "  - kind: text",
        "    value: |-",
        "      this file contains...",
        "      and this file...", "",
    ].join("\n"));

    assert_eq!(serde_yaml_ng::to_string(&Message {
        id: 5,
        parent_id: Some(42),
        role: Role::Assistant,
        content: vec![
            ContentBlock::Thinking{ value: "this file contains...\nand this file...\n".to_string(), signature: "signature value".to_string() }
        ],
        request_config: None,
        response_metadata: None,
    }).expect("failed to serialize"), vec![
        "assistant 5>42:",
        "  content:",
        "  - kind: think",
        "    value: |-",
        "      this file contains...",
        "      and this file...",
        "    whitespace: '[[1,\"\\n\"]]'",
        "    signature: signature value", "",
    ].join("\n"));
}

#[test]
fn test_basic_compression() {
    let input = "hello  \nworld\t\nno_trailing";
    let (compressed, map) = side_load_trailing_whitespaces(input);

    assert_eq!(compressed, "hello\nworld\nno_trailing");
    assert_eq!(map.len(), 2);
    assert_eq!(map[0], (0, "  ".to_string()));
    assert_eq!(map[1], (1, "\t".to_string()));

    let restored = merge_trailing_whitespace_records(&compressed, map).unwrap();
    assert_eq!(restored, input);
}

#[test]
fn test_trailing_newlines() {
    let input = "line1\n\n\n";
    let (compressed, map) = side_load_trailing_whitespaces(input);

    println!("compressed: {:?}", compressed);
    println!("map: {:?}", map);

    let restored = merge_trailing_whitespace_records(&compressed, map).unwrap();
    assert_eq!(restored, input);
}

#[test]
fn test_empty_string() {
    let input = "";
    let (compressed, map) = side_load_trailing_whitespaces(input);
    let restored = merge_trailing_whitespace_records(&compressed, map).unwrap();
    assert_eq!(restored, input);
}
}
