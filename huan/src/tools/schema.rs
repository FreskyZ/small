use std::path::Path;
use anyhow::Result;
use serde::{Serialize, Serializer};
use serde::ser::SerializeMap as _;

use crate::agent::ToolAndState;
use crate::logger::Logger;
pub use crate::session::ToolResult;
use crate::session::ToolResultContentBlock;

// tool schema include json schema and trait that include name, json schema, types and handle functions

// json schema specification https://json-schema.org/specification
// specification repository https://github.com/json-schema-org/json-schema-spec
// is a draft at the time of writing, is unexpectedly not ietf rfc while latest draft came out at 2020
// a 800 star json schema library https://docs.rs/jsonschema include spec definition and validation, has its own derive macro
// a 1.4k star json schema library https://docs.rs/schemars can extract json schema from serde derive definitions

// I guess all strings here are static?
type Str = &'static str;

fn serialize_kv_slice_as_map<S>(value: &&'static [(Str, JsonSchema)], serializer: S) -> Result<S::Ok, S::Error> where S: Serializer {
    let mut map = serializer.serialize_map(Some(value.len()))?;
    for (key, value) in *value { map.serialize_entry(key, value)?; }
    map.end()
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(untagged)] // anyof pattern don't use a type
pub enum JsonSchema {
    Base(JsonSchemaBase),
    #[allow(dead_code)] // not used currently
    AnyOf {
        #[serde(rename = "anyOf")]
        any_of: &'static [JsonSchema],
    },
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "type")]
pub enum JsonSchemaBase {
    #[serde(rename = "object")]
    Object {
        #[serde(serialize_with = "serialize_kv_slice_as_map")]
        properties: &'static [(Str, JsonSchema)],
        required: &'static [Str],
        #[serde(rename = "additionalProperties")]
        additional_properties: bool,
    },
    #[serde(rename = "string")]
    String {
        #[serde(skip_serializing_if = "Option::is_none")]
        description: Option<Str>,
        // if you miss this skip, it will result in a "":null in result
        #[serde(skip_serializing_if = "Option::is_none")]
        pattern: Option<Str>,
        // currently support email, hostname, ipv4, ipv6, uuid
        #[serde(skip_serializing_if = "Option::is_none")]
        format: Option<Str>,
    },
    #[serde(rename = "enum")]
    StringLiteral {
        #[serde(skip_serializing_if = "Option::is_none")]
        description: Option<Str>,
        r#enum: &'static [Str],
    },
    #[serde(rename = "integer")]
    Number {
        description: Option<Str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        r#const: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        default: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        minimum: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        maximum: Option<i32>,
        #[serde(rename = "exclusiveMinimum", skip_serializing_if = "Option::is_none")]
        exclusive_minimum: Option<i32>,
        #[serde(rename = "exclusiveMaximum", skip_serializing_if = "Option::is_none")]
        exclusive_maximum: Option<i32>,
        #[serde(rename = "multipleOf", skip_serializing_if = "Option::is_none")]
        multiple_of: Option<i32>,
    },
    #[serde(rename = "boolean")]
    Bool {
        #[serde(skip_serializing_if = "Option::is_none")]
        description: Option<Str>,
    },
    #[serde(rename = "array")]
    Array {
        #[serde(skip_serializing_if = "Option::is_none")]
        description: Option<Str>,
        items: &'static JsonSchema,
    },
}

impl JsonSchema {
    pub const fn object(properties: &'static [(Str, JsonSchema)], required: &'static [Str]) -> Self {
        Self::Base(JsonSchemaBase::Object{ properties, required, additional_properties: false })
    }
    pub const fn string(desc: &'static str) -> Self {
        Self::Base(JsonSchemaBase::String { description: Some(desc), pattern: None, format: None })
    }
    pub const fn number(desc: &'static str) -> Self {
        Self::Base(JsonSchemaBase::Number {
            description: Some(desc),
            r#const: None,
            default: None,
            minimum: None,
            maximum: None,
            exclusive_minimum: None,
            exclusive_maximum: None,
            multiple_of: None,
        })
    }
    pub const fn ranged_number(desc: &'static str, range: std::range::RangeInclusive<usize>) -> Self {
        Self::Base(JsonSchemaBase::Number {
            description: Some(desc),
            r#const: None,
            default: None,
            minimum: Some(range.start as _),
            maximum: Some(range.last as _),
            exclusive_minimum: None,
            exclusive_maximum: None,
            multiple_of: None,
        })
    }
    pub const fn bool(desc: &'static str) -> Self {
        Self::Base(JsonSchemaBase::Bool { description: Some(desc) })
    }
    pub const fn array(desc: &'static str, item: &'static JsonSchema) -> Self {
        Self::Base(JsonSchemaBase::Array { description: Some(desc), items: item })
    }
}

#[derive(Debug, PartialEq)]
pub struct ToolDefinition {
    pub name: &'static str,
    // this is optional, but I guess you should not do that or else the model will imagine a description
    pub description: &'static str,
    // but for now this is plain json value
    pub input_schema: JsonSchema,
    // many tools are read only tools and may be default approved
    pub readonly: bool,
}


pub struct ToolRunContext<'a> {
    #[allow(dead_code)] // TODO remove
    pub logger: Logger,
    pub workspace: &'a Path,
    // currently all these web services use api key
    pub api_key: Option<&'a str>,
    pub dry: bool,
    // search tools tool need this
    pub tools: &'a [ToolAndState],
    pub tool_use_id: &'a str,
}
impl<'a> ToolRunContext<'a> {

    pub fn make_result(&self, content: Vec<ToolResultContentBlock>) -> ToolResult {
        ToolResult {
            id: self.tool_use_id.to_string(),
            content,
            metadata: Vec::new(),
        }
    }
    pub fn make_text_result(&self, value: String) -> ToolResult {
        ToolResult {
            id: self.tool_use_id.to_string(),
            content: vec![ToolResultContentBlock::Text{ value }],
            metadata: Vec::new(),
        }
    }
}

// oh, you can attach everything about a tool into a trait
pub trait Tool {
    const DEFINITION: &ToolDefinition;
    type Input;
    async fn run(ctx: ToolRunContext<'_>, input: Self::Input) -> Result<ToolResult>;
}
