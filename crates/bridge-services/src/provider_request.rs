//! Provider-native requests from the same scoped Responses history used by Codex.
//! Unsupported history/content fails before HTTP; native tools are never executed here.
use crate::byok::ByokError;
use bridge_core::*;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::BTreeMap;
type Result<T> = std::result::Result<T, ByokError>;

/// Provider-safe aliases are stable across turns; the response map restores the
/// original namespace/name for native execution. Hash the tuple, not a joined
/// string, so delimiter collisions and provider name limits cannot change it.
#[derive(Clone, Debug)]
pub struct ToolIdentity {
    pub namespace: Option<String>,
    pub name: String,
    pub custom: bool,
    pub search: bool,
}
fn qualified_tool_name(namespace: Option<&str>, name: &str) -> String {
    use sha2::{Digest, Sha256};
    match namespace {
        Some(namespace) => format!(
            "bridge_{:x}",
            Sha256::digest(
                serde_json::to_vec(&(namespace, name)).expect("string tuple serializes")
            )
        )[..63]
            .to_owned(),
        None if !name.is_empty()
            && name.len() <= 64
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)) =>
        {
            name.to_owned()
        }
        None => format!(
            "bridge_{:x}",
            Sha256::digest(
                serde_json::to_vec(&(namespace, name)).expect("string tuple serializes")
            )
        )[..63]
            .to_owned(),
    }
}
fn is_web_search(tool: &Value) -> bool {
    matches!(
        tool["type"].as_str(),
        Some("web_search" | "web_search_preview")
    )
}

fn tool_choice_kind(input: &Value) -> Option<&str> {
    input["tool_choice"]
        .as_str()
        .or_else(|| input["tool_choice"]["type"].as_str())
}

fn unrestricted_live_search(tool: &Value) -> bool {
    (tool["external_web_access"].is_null() || tool["external_web_access"] == true)
        && (tool["indexed_web_access"].is_null() || tool["indexed_web_access"] == false)
        && ["filters", "user_location", "search_context_size"]
            .iter()
            .all(|field| tool[*field].is_null())
}

struct PortableTool<'a> {
    wire: Value,
    identity: ToolIdentity,
    namespace_description: &'a str,
}

// Flat protocols cannot attach instructions to a namespace. Keep them at
// tool-description scope, once per distinct namespace/description pair. The
// other tools point at that declaration. Register only tools actually emitted.
#[derive(Default)]
struct NamespaceDescriptions<'a>(BTreeMap<(&'a str, &'a str), &'a str>);

impl<'a> NamespaceDescriptions<'a> {
    fn for_tool(&mut self, tool: &'a PortableTool<'_>) -> Cow<'a, str> {
        let description = tool_description(&tool.wire);
        let Some(namespace) = tool.identity.namespace.as_deref() else {
            return Cow::Borrowed(description);
        };
        let shared = tool.namespace_description;
        if shared.is_empty() {
            return Cow::Borrowed(description);
        }
        match self.0.entry((namespace, shared)) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(tool.wire["name"].as_str().expect("portable tool alias"));
                format!("{description}\n\nShared description for namespace {namespace}:\n{shared}")
                    .into()
            }
            std::collections::btree_map::Entry::Occupied(entry) => format!(
                "{description}\n\nSee the shared namespace description in tool {}.",
                entry.get()
            )
            .into(),
        }
    }
}

fn portable_tools(input: &Value) -> Result<Vec<PortableTool<'_>>> {
    fn visit<'a>(
        tools: &'a [Value],
        namespace: Option<&str>,
        namespace_description: &'a str,
        out: &mut Vec<PortableTool<'a>>,
    ) -> Result<()> {
        for tool in tools {
            if tool["type"] == "namespace" {
                // Responses namespaces contain ordinary callable tools. Do not
                // silently discard unknown/nested namespace shapes.
                if namespace.is_some() {
                    return Err(ByokError::UnsupportedShape(
                        "nested tool namespaces are not supported",
                    ));
                }
                visit(
                    tool["tools"]
                        .as_array()
                        .ok_or(ByokError::UnsupportedProtocol)?,
                    Some(string(&tool["name"])?),
                    tool_description(tool),
                    out,
                )?;
            } else {
                let name = match tool["type"].as_str() {
                    Some("web_search" | "web_search_preview") => "web_search",
                    Some("tool_search") if tool["execution"] == "client" => "tool_search",
                    _ => tool_name(tool)?,
                };
                let identity = ToolIdentity {
                    namespace: namespace.map(str::to_owned),
                    name: name.into(),
                    custom: tool["type"] == "custom",
                    search: tool["type"] == "tool_search",
                };
                let alias = qualified_tool_name(namespace, name);
                let mut portable = tool.clone();
                portable["name"] = json!(alias);
                // Keep the local description independent of the shared one for
                // exact declaration matching before rendering provider history.
                let description = tool_description(tool);
                let description = if let Some(ns) = namespace {
                    format!("Codex tool {ns}.{name}. {description}")
                } else {
                    description.to_owned()
                };
                portable["description"] = if identity.custom {
                    json!(format!(
                        "Codex raw-input adapter. Return a JSON object with exactly one required string field `input`, containing the complete raw tool input. Raw-input format: {}\n\nOriginal tool documentation:\n{description}",
                        tool["format"]
                    ))
                } else {
                    json!(description)
                };
                let entry = PortableTool {
                    wire: portable,
                    identity,
                    namespace_description,
                };
                if let Some(old) = out.iter_mut().find(|t| {
                    t.wire["name"] == alias && is_web_search(&t.wire) == is_web_search(tool)
                }) {
                    if old.identity.namespace != entry.identity.namespace
                        || old.identity.name != entry.identity.name
                        || old.identity.custom != entry.identity.custom
                        || old.identity.search != entry.identity.search
                    {
                        return Err(ByokError::UnsupportedShape("tool alias collision"));
                    }
                    *old = entry;
                } else {
                    out.push(entry);
                }
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    let discovery_enabled = input["tools"].as_array().is_none_or(|tools| {
        tools
            .iter()
            .any(|tool| tool["type"] == "tool_search" && tool["execution"] == "client")
    });
    for item in input["input"].as_array().into_iter().flatten() {
        if item["type"] == "additional_tools"
            || (discovery_enabled && item["type"] == "tool_search_output")
        {
            visit(
                item["tools"].as_array().ok_or(ByokError::UnsupportedShape(
                    "tool discovery result has no tool definitions",
                ))?,
                None,
                "",
                &mut out,
            )?;
        }
    }
    if let Some(tools) = input["tools"].as_array() {
        visit(tools, None, "", &mut out)?;
    }
    Ok(out)
}
pub fn tool_kinds(input: &Value) -> BTreeMap<String, ToolIdentity> {
    portable_tools(input)
        .unwrap_or_default()
        .into_iter()
        .filter(|tool| !is_web_search(&tool.wire))
        .map(|tool| {
            (
                tool.wire["name"].as_str().unwrap().to_owned(),
                tool.identity,
            )
        })
        .collect()
}
fn call_name(item: &Value) -> Result<String> {
    Ok(qualified_tool_name(
        item["namespace"].as_str(),
        if item["type"] == "tool_search_call" {
            "tool_search"
        } else {
            tool_name(item)?
        },
    ))
}
fn string(v: &Value) -> Result<&str> {
    v.as_str().ok_or(ByokError::UnsupportedProtocol)
}
fn text_parts(v: &Value) -> Result<Vec<Value>> {
    if let Some(s) = v.as_str() {
        return Ok(vec![json!({"type":"text","text":s})]);
    }
    v.as_array()
        .ok_or(ByokError::UnsupportedProtocol)?
        .iter()
        .map(|p| match p["type"].as_str() {
            Some("input_text" | "output_text" | "text") => {
                Ok(json!({"type":"text","text":string(&p["text"])?}))
            }
            Some("input_image") => {
                Ok(json!({"type":"image_url","image_url":{"url":string(&p["image_url"])?}}))
            }
            Some("image_url") => Ok(p.clone()),
            _ => Err(ByokError::UnsupportedProtocol),
        })
        .collect()
}
fn items(input: &Value) -> Result<Vec<Value>> {
    let value = input
        .get("messages")
        .filter(|messages| messages.is_array())
        .unwrap_or(&input["input"]);
    if let Some(s) = value.as_str() {
        return Ok(vec![json!({"role":"user","content":s})]);
    }
    value
        .as_array()
        .ok_or(ByokError::UnsupportedProtocol)
        .and_then(|items| items.iter().map(portable_history_item).collect())
}

fn portable_history_item(item: &Value) -> Result<Value> {
    if item["type"] != "function_call_output" || !item["call_id"].is_null() {
        return Ok(item.clone());
    }
    // Codex app actions can attach a named result to a turn without a model
    // tool call. Provider tool-result roles require an actual matching call.
    let name = item["name"]
        .as_str()
        .filter(|name| !name.trim().is_empty())
        .ok_or(ByokError::UnsupportedShape(
            "standalone Codex tool result is missing its tool name",
        ))?;
    let name = match item["namespace"].as_str().filter(|ns| !ns.is_empty()) {
        Some(namespace) => format!("{namespace}.{name}"),
        None => name.to_owned(),
    };
    let parts = match &item["output"] {
        Value::String(text) => vec![json!({"type":"input_text","text":text})],
        Value::Array(parts) => parts.clone(),
        _ => {
            return Err(ByokError::UnsupportedShape(
                "standalone Codex tool result has no text or content blocks",
            ));
        }
    };
    let mut content =
        vec![json!({"type":"input_text","text":format!("Codex tool result from {name}")})];
    content.extend(parts);
    Ok(json!({"type":"message","role":"user","content":content}))
}
fn append_message(messages: &mut Vec<Value>, role: &str, content: Vec<Value>) {
    if let Some(last) = messages
        .last_mut()
        .filter(|m| m["role"] == role && m["content"].is_array())
    {
        last["content"].as_array_mut().unwrap().extend(content);
    } else {
        messages.push(json!({"role":role,"content":content}));
    }
}
fn arguments(value: &Value, custom: bool) -> Result<Value> {
    if custom {
        return Ok(json!({"input":string(value)?}));
    }
    if value.is_object() {
        return Ok(value.clone());
    }
    let arguments: Value =
        serde_json::from_str(string(value)?).map_err(|_| ByokError::UnsupportedProtocol)?;
    if !arguments.is_object() {
        return Err(ByokError::UnsupportedShape(
            "function arguments must be a JSON object",
        ));
    }
    Ok(arguments)
}
fn tool_schema(tool: &Value) -> Result<Value> {
    match tool["type"].as_str().unwrap_or("function") {
        "function" | "tool_search" => Ok(tool
            .get("parameters")
            .or_else(|| tool.pointer("/function/parameters"))
            .cloned()
            .unwrap_or_else(|| json!({"type":"object","properties":{}}))),
        "custom" => Ok(
            json!({"type":"object","properties":{"input":{"type":"string","description":"The complete original raw tool input, encoded as a JSON string."}},"required":["input"],"additionalProperties":false}),
        ),
        _ => Err(ByokError::UnsupportedShape(
            "server-executed tool has no portable function schema; this provider requires a native equivalent",
        )),
    }
}
fn tool_name(tool: &Value) -> Result<&str> {
    tool.get("name")
        .or_else(|| tool.pointer("/function/name"))
        .and_then(Value::as_str)
        .ok_or(ByokError::UnsupportedProtocol)
}
fn tool_description(tool: &Value) -> &str {
    tool.get("description")
        .or_else(|| tool.pointer("/function/description"))
        .and_then(Value::as_str)
        .unwrap_or("")
}
fn historical_search(item: &Value) -> Value {
    json!({"type":"text","text":format!("Historical web search by another provider (do not execute again): {}",json!({"action":item["action"],"status":item["status"]}))})
}
fn output_string(value: &Value) -> Result<String> {
    if let Some(s) = value.as_str() {
        return Ok(s.into());
    }
    let parts = text_parts(value)?;
    if parts.iter().any(|p| p["type"] != "text") {
        return Err(ByokError::UnsupportedProtocol);
    }
    Ok(parts
        .iter()
        .filter_map(|p| p["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n"))
}
/// Reasoning items returned by some OpenAI-compatible providers carry their
/// visible thinking in `content`. The official Responses API does not accept
/// that provider-specific field when the item is replayed as input: it only
/// permits no reasoning content field. Keep the portable summary
/// and encrypted payload, but remove the incompatible content before forwarding
/// a request to a Responses endpoint.
fn normalize_responses_history(input: &Value) -> Value {
    let mut normalized = input.clone();
    if let Some(items) = normalized["input"].as_array_mut() {
        for item in items {
            if item["type"] == "reasoning" && item["content"].is_array() {
                item.as_object_mut().unwrap().remove("content");
            }
        }
    }
    normalized
}

pub fn chat(model: &str, input: &Value, stream: bool) -> Result<Value> {
    if input
        .get("previous_response_id")
        .is_some_and(|v| !v.is_null())
    {
        return Err(ByokError::UnsupportedProtocol);
    }
    let tools = portable_tools(input)?;
    let mut messages = Vec::new();
    if let Some(instructions) = input["instructions"].as_str() {
        messages.push(json!({"role":"system","content":instructions}));
    }
    let mut pending_reasoning: Option<Value> = None;
    let mut pending_media = Vec::new();
    for item in items(input)? {
        if !matches!(
            item["type"].as_str(),
            Some("function_call_output" | "custom_tool_call_output" | "tool_search_output")
        ) && !pending_media.is_empty()
        {
            messages.push(json!({"role":"user","content":std::mem::take(&mut pending_media)}));
        }
        match item["type"].as_str().unwrap_or("message") {
            "message" => {
                let mut role=string(&item["role"])?;
                if role=="developer" {role="system";}
                if !matches!(role,"user"|"assistant"|"system"|"tool") {return Err(ByokError::UnsupportedProtocol);}
                let mut message=json!({"role":role,"content":text_parts(&item["content"])?});
                if role=="tool" {message["tool_call_id"]=item["tool_call_id"].clone();}
                if role=="assistant" && let Some(reasoning)=pending_reasoning.take() {message["reasoning_content"]=reasoning;}
                messages.push(message);
            }
            "function_call"|"custom_tool_call"|"tool_search_call" => {
                let custom=item["type"]=="custom_tool_call";
                let args=arguments(if custom {&item["input"]} else {&item["arguments"]},custom)?;
                let tool=json!({"id":string(&item["call_id"])?,"type":"function","function":{"name":call_name(&item)?,"arguments":serde_json::to_string(&args).map_err(|_|ByokError::InvalidModel)?}});
                if !messages.last().is_some_and(|m| m["role"]=="assistant") {
                    let mut message=json!({"role":"assistant","content":null,"tool_calls":[]});
                    if let Some(reasoning)=pending_reasoning.take(){message["reasoning_content"]=reasoning;}
                    messages.push(message);
                }
                let last=messages.last_mut().unwrap();
                if let Some(reasoning)=pending_reasoning.take() {last["reasoning_content"]=reasoning;}
                if !last["tool_calls"].is_array(){last["tool_calls"]=json!([]);}
                last["tool_calls"].as_array_mut().unwrap().push(tool);
            }
            "function_call_output"|"custom_tool_call_output" => {
                let parts=text_parts(&item["output"])?;
                let content=parts.iter().filter_map(|p|p["text"].as_str()).collect::<Vec<_>>().join("\n");
                messages.push(json!({"role":"tool","tool_call_id":string(&item["call_id"])?,"content":content}));
                pending_media.extend(parts.into_iter().filter(|p|p["type"]!="text"));
            }
            "local_shell_call" => {
                messages.push(json!({"role":"assistant","content":null,"tool_calls":[{"id":item.get("call_id").filter(|v|v.is_string()).or_else(||item.get("id")).and_then(Value::as_str).ok_or(ByokError::UnsupportedProtocol)?,"type":"function","function":{"name":"local_shell","arguments":item["action"].to_string()}}]}));
            }
            "additional_tools" => {}
            "tool_search_output" => messages.push(json!({"role":"tool","tool_call_id":string(&item["call_id"])?,"content":discovery_result(&item, &tools)?.to_string()})),
            "agent_message" => messages.push(json!({"role":"user","content":format!("Agent message from {} to {}\n{}",string(&item["author"])?,string(&item["recipient"])?,output_string(&item["content"])?)})),
            "web_search_call" => messages.push(json!({"role":"assistant","content":[historical_search(&item)]})),
            "reasoning" => {
                let Some(raw)=item["encrypted_content"].as_str().and_then(|s|s.strip_prefix("bridge-chat:")) else { continue; };
                pending_reasoning=Some(serde_json::from_str(raw).map_err(|_|ByokError::UnsupportedProtocol)?);
            }
            _=>return Err(ByokError::UnsupportedProtocol),
        }
    }
    if !pending_media.is_empty() {
        messages.push(json!({"role":"user","content":pending_media}));
    }
    let mut out = json!({"model":model,"messages":messages,"stream":stream});
    if stream {
        out["stream_options"] = json!({"include_usage":true});
    }
    {
        if !tools.is_empty() {
            let mut descriptions = NamespaceDescriptions::default();
            out["tools"]=Value::Array(tools.iter().map(|tool|Ok(json!({"type":"function","function":{"name":tool_name(&tool.wire)?,"description":descriptions.for_tool(tool),"parameters":tool_schema(&tool.wire)?}}))).collect::<Result<_>>()?);
        }
    }
    if let Some(choice) = input.get("tool_choice").filter(|v| !v.is_null()) {
        out["tool_choice"] = if let Some(mode) = choice.as_str().or_else(|| {
            choice["type"]
                .as_str()
                .filter(|v| matches!(*v, "auto" | "none" | "required"))
        }) {
            json!(mode)
        } else {
            json!({"type":"function","function":{"name":call_name(choice)?}})
        };
    }
    for key in ["temperature", "top_p", "stop", "parallel_tool_calls"] {
        if let Some(v) = input.get(key) {
            out[key] = v.clone();
        }
    }
    if let Some(max) = input
        .get("max_output_tokens")
        .or_else(|| input.get("max_tokens"))
    {
        out["max_tokens"] = max.clone();
    }
    if let Some(format) = input.pointer("/text/format") {
        out["response_format"] = if format["type"] == "json_schema" {
            json!({"type":"json_schema","json_schema":{"name":format["name"],"schema":format["schema"],"strict":format["strict"]}})
        } else {
            format.clone()
        };
    } else if let Some(format) = input.get("response_format") {
        out["response_format"] = format.clone();
    }
    Ok(out)
}

fn anthropic_parts(value: &Value) -> Result<Vec<Value>> {
    text_parts(value)?.into_iter().map(|part| {
        if part["type"] == "text" { return Ok(part); }
        let url = string(&part["image_url"]["url"])?;
        if let Some(data) = url.strip_prefix("data:") {
            let (media, bytes) = data.split_once(";base64,").ok_or(ByokError::UnsupportedProtocol)?;
            Ok(json!({"type":"image","source":{"type":"base64","media_type":media,"data":bytes}}))
        } else { Ok(json!({"type":"image","source":{"type":"url","url":url}})) }
    }).collect()
}

fn anthropic_adaptive_only(model: &str) -> bool {
    matches!(
        model,
        "claude-opus-5-5" | "claude-sonnet-5-5" | "claude-fable-5-2"
    )
}

pub fn anthropic(model: &str, input: &Value, stream: bool) -> Result<Value> {
    if input
        .get("previous_response_id")
        .is_some_and(|v| !v.is_null())
    {
        return Err(ByokError::UnsupportedProtocol);
    }
    let tools = portable_tools(input)?;
    if tools.iter().any(|tool| is_web_search(&tool.wire))
        && tools
            .iter()
            .any(|tool| !is_web_search(&tool.wire) && tool.wire["name"] == "web_search")
    {
        return Err(ByokError::UnsupportedShape(
            "Anthropic web search tool name collision",
        ));
    }

    let mut system = Vec::new();
    let mut messages = Vec::new();
    if let Some(i) = input
        .get("instructions")
        .filter(|v| !v.is_null())
        .or_else(|| input.get("system").filter(|v| !v.is_null()))
    {
        system.extend(text_parts(i)?);
    }
    for item in items(input)? {
        match item["type"].as_str().unwrap_or("message") {
            "message" => {
                let role = string(&item["role"])?;
                let parts = anthropic_parts(&item["content"]).map_err(|_| {
                    ByokError::UnsupportedShape(
                        "message content cannot be represented as Anthropic text/image blocks",
                    )
                })?;
                if matches!(role, "system" | "developer") {
                    system.extend(parts);
                } else if matches!(role, "user" | "assistant") {
                    append_message(&mut messages, role, parts);
                } else {
                    return Err(ByokError::UnsupportedProtocol);
                }
            }
            "agent_message" => {
                // Plaintext inter-agent messages have no tool-execution side effect.
                let content = text_parts(&item["content"]).map_err(|_| {
                    ByokError::UnsupportedShape("encrypted inter-agent content cannot be converted")
                })?;
                append_message(
                    &mut messages,
                    "user",
                    vec![
                        json!({"type":"text","text":format!("Agent message from {} to {}",string(&item["author"])?,string(&item["recipient"])?)}),
                    ],
                );
                append_message(&mut messages, "user", content);
            }
            "local_shell_call" => {
                append_message(
                    &mut messages,
                    "assistant",
                    vec![
                        json!({"type":"tool_use","id":item.get("call_id").filter(|v|v.is_string()).or_else(||item.get("id")).and_then(Value::as_str).ok_or(ByokError::UnsupportedProtocol)?,"name":"local_shell","input":item["action"]}),
                    ],
                );
            }
            "function_call" | "custom_tool_call" | "tool_search_call" => {
                let custom = item["type"] == "custom_tool_call";
                append_message(
                    &mut messages,
                    "assistant",
                    vec![
                        json!({"type":"tool_use","id":string(&item["call_id"])?,"name":call_name(&item)?,"input":arguments(if custom{&item["input"]}else{&item["arguments"]},custom)?}),
                    ],
                );
            }
            "function_call_output" | "custom_tool_call_output" => append_message(
                &mut messages,
                "user",
                vec![
                    json!({"type":"tool_result","tool_use_id":string(&item["call_id"])?,"content":anthropic_parts(&item["output"])?}),
                ],
            ),
            "additional_tools" => {} // Declarations are collected into the request's tools.
            "tool_search_output" => {
                let result = discovery_result(&item, &tools)?;
                append_message(
                    &mut messages,
                    "user",
                    vec![
                        json!({"type":"tool_result","tool_use_id":string(&item["call_id"])?,"content":result.to_string()}),
                    ],
                );
            }
            "web_search_call" => {
                if let Some(raw) = item["encrypted_content"]
                    .as_str()
                    .and_then(|s| s.strip_prefix("bridge-anthropic-web:"))
                {
                    let blocks: Vec<Value> =
                        serde_json::from_str(raw).map_err(|_| ByokError::UnsupportedProtocol)?;
                    if blocks.iter().any(|b| {
                        !matches!(
                            b["type"].as_str(),
                            Some("server_tool_use" | "web_search_tool_result")
                        )
                    }) {
                        return Err(ByokError::UnsupportedProtocol);
                    }
                    append_message(&mut messages, "assistant", blocks);
                } else {
                    append_message(&mut messages, "assistant", vec![historical_search(&item)]);
                }
            }
            "reasoning" => {
                // Reasoning payloads are provider-bound. When a native
                // OpenAI turn is continued on Anthropic, its `bridge-chat:`
                // item cannot be replayed or decrypted by Claude; discard
                // that opaque block and keep the portable conversation.
                let Some(opaque) = item.get("encrypted_content").and_then(Value::as_str) else {
                    continue;
                };
                let Some(raw) = opaque.strip_prefix("bridge-anthropic:") else {
                    continue;
                };
                let block: Value =
                    serde_json::from_str(raw).map_err(|_| ByokError::UnsupportedProtocol)?;
                if !matches!(
                    block["type"].as_str(),
                    Some("thinking" | "redacted_thinking")
                ) {
                    return Err(ByokError::UnsupportedProtocol);
                }
                append_message(&mut messages, "assistant", vec![block]);
            }
            "compaction" | "context_compaction" | "compaction_summary" => {
                return Err(ByokError::UnsupportedShape(
                    "opaque provider compaction cannot be converted; full conversation history or a portable summary is required",
                ));
            }
            _ => {
                return Err(ByokError::UnsupportedShape(
                    "history item type has no Anthropic representation",
                ));
            }
        }
    }
    let default_max_tokens = if matches!(model, "claude-opus-5-5" | "claude-sonnet-5-5") {
        16384
    } else {
        4096
    };
    let mut out = json!({"model":model,"messages":messages,"max_tokens":input.get("max_output_tokens").or_else(||input.get("max_tokens")).cloned().unwrap_or(json!(default_max_tokens)),"stream":stream});
    if !system.is_empty() {
        out["system"] = Value::Array(system);
    }
    {
        if !tools.is_empty() {
            let mut descriptions = NamespaceDescriptions::default();
            out["tools"] = Value::Array(tools.iter().map(|entry| {
            let tool = &entry.wire;
            if matches!(tool["type"].as_str(), Some("web_search" | "web_search_preview")) {
                if tool["external_web_access"] == false || tool["indexed_web_access"] == true {
                    return Err(ByokError::UnsupportedShape("Anthropic web search cannot enforce the requested cached-only/indexed-only search policy"));
                }
                let mut search = json!({"type":"web_search_20250305","name":"web_search"});
                if let Some(domains) = tool.pointer("/filters/allowed_domains") {
                    search["allowed_domains"] = domains.clone();
                }
                if let Some(location) = tool.get("user_location").filter(|v| !v.is_null()) {
                    search["user_location"] = location.clone();
                }
                Ok(search)
            } else {
                let mut definition=json!({"name":tool_name(tool)?,"description":descriptions.for_tool(entry),"input_schema":tool_schema(tool)?});
                if let Some(strict)=tool.get("strict").filter(|v|v.is_boolean()) { definition["strict"]=strict.clone(); }
                Ok(definition)
            }
        }).collect::<Result<_>>()?);
        }
    }
    if let Some(choice) = input.get("tool_choice").filter(|v| !v.is_null()) {
        out["tool_choice"] = match choice.as_str() {
            Some("auto") => json!({"type":"auto"}),
            Some("required") => json!({"type":"any"}),
            Some("none") => json!({"type":"none"}),
            None if choice.is_object()
                && matches!(choice["type"].as_str(), Some("auto" | "none")) =>
            {
                json!({"type":choice["type"].as_str().unwrap()})
            }
            None if choice["type"] == "function" => {
                json!({"type":"tool","name":call_name(choice)?})
            }
            None => json!({"type":"tool","name":call_name(choice)?}),
            _ => return Err(ByokError::UnsupportedProtocol),
        };
    }
    if input["parallel_tool_calls"] == false {
        if !out["tool_choice"].is_object() {
            out["tool_choice"] = json!({"type":"auto"});
        }
        out["tool_choice"]["disable_parallel_tool_use"] = json!(true);
    }
    for key in ["temperature", "top_p", "top_k", "stop_sequences"] {
        if let Some(v) = input.get(key) {
            out[key] = v.clone();
        }
    }
    if anthropic_adaptive_only(model) {
        out.as_object_mut().unwrap().remove("temperature");
        out.as_object_mut().unwrap().remove("top_p");
        out.as_object_mut().unwrap().remove("top_k");
    }
    if let Some(format) = input
        .pointer("/text/format")
        .filter(|v| v["type"] == "json_schema")
    {
        out["output_config"]["format"] = json!({"type":"json_schema","schema":format["schema"]});
    }
    Ok(out)
}

fn discovery_result(item: &Value, active: &[PortableTool<'_>]) -> Result<Value> {
    if !item["tools"].is_array() {
        return Err(ByokError::UnsupportedShape(
            "tool discovery result has no tool definitions",
        ));
    }
    // The result already has a tools array, with no enclosing input to visit.
    let tools = portable_tools(item)?;
    let mut descriptions = NamespaceDescriptions::default();
    let discovered = tools
        .iter()
        .map(|tool| {
            // The provider already sees this exact schema in the current
            // inventory. Keep the historical discovery and its call pairing.
            if active.iter().any(|current| {
                current.wire == tool.wire
                    && current.namespace_description == tool.namespace_description
            }) {
                json!({"name":tool.wire["name"]})
            } else {
                let mut wire = tool.wire.clone();
                wire["description"] = json!(descriptions.for_tool(tool));
                wire
            }
        })
        .collect::<Vec<_>>();
    Ok(json!({"tools":discovered}))
}

fn gemini_append(contents: &mut Vec<Value>, role: &str, parts: Vec<Value>) {
    if parts.is_empty() {
        return;
    }
    if let Some(last) = contents.last_mut().filter(|v| v["role"] == role) {
        last["parts"].as_array_mut().unwrap().extend(parts);
    } else {
        contents.push(json!({"role":role,"parts":parts}));
    }
}
fn gemini_parts(content: &Value) -> Result<Vec<Value>> {
    text_parts(content)?.into_iter().map(|part| {
        if part["type"] == "text" { return Ok(json!({"text":part["text"]})); }
        let raw = string(&part["image_url"]["url"])?;
        let (mime,data) = raw.strip_prefix("data:").and_then(|s|s.split_once(";base64,")).ok_or(ByokError::UnsupportedShape("Gemini image input requires inline base64 data; remote images are not fetched by Bridge"))?;
        Ok(json!({"inlineData":{"mimeType":mime,"data":data}}))
    }).collect()
}

pub fn gemini(model: &str, input: &Value, _stream: bool) -> Result<Value> {
    if input
        .get("previous_response_id")
        .is_some_and(|v| !v.is_null())
    {
        return Err(ByokError::UnsupportedProtocol);
    }
    let tools = portable_tools(input)?;
    let mut contents = Vec::new();
    let mut system = Vec::new();
    let mut tool_names = BTreeMap::new();
    let mut signed_calls = std::collections::BTreeSet::new();
    if let Some(i) = input["instructions"].as_str() {
        system.push(json!({"text":i}));
    }
    for item in items(input)? {
        match item["type"].as_str().unwrap_or("message") {
            "message" => {
                let role = string(&item["role"])?;
                if !matches!(role, "developer" | "system" | "assistant" | "user") {
                    return Err(ByokError::UnsupportedShape("invalid Gemini message role"));
                }
                let parts = if let Some(raw) = item["encrypted_content"]
                    .as_str()
                    .and_then(|s| s.strip_prefix("bridge-gemini-parts:"))
                {
                    serde_json::from_str::<Vec<Value>>(raw)
                        .map_err(|_| ByokError::UnsupportedShape("invalid Gemini signed message"))?
                } else {
                    gemini_parts(&item["content"])?
                };
                if matches!(role, "developer" | "system") {
                    system.extend(parts);
                } else {
                    gemini_append(
                        &mut contents,
                        if role == "assistant" { "model" } else { "user" },
                        parts,
                    );
                }
            }
            "function_call" | "custom_tool_call" | "tool_search_call" => {
                let custom = item["type"] == "custom_tool_call";
                let id = string(&item["call_id"])?;
                let name = call_name(&item)?;
                tool_names.insert(id.to_owned(), name.to_owned());
                if signed_calls.contains(id) {
                    continue;
                }
                // Google documents this sentinel for history transferred from another model.
                gemini_append(
                    &mut contents,
                    "model",
                    vec![
                        json!({"functionCall":{"id":id,"name":name,"args":arguments(if custom{&item["input"]}else{&item["arguments"]},custom)?},"thoughtSignature":"skip_thought_signature_validator"}),
                    ],
                );
            }
            "function_call_output" | "custom_tool_call_output" => {
                let id = string(&item["call_id"])?;
                let name = tool_names.get(id).ok_or(ByokError::UnsupportedProtocol)?;
                let parts = gemini_parts(&item["output"])?;
                let text = parts
                    .iter()
                    .filter_map(|p| p["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                let media = parts
                    .into_iter()
                    .filter(|p| p.get("text").is_none())
                    .collect::<Vec<_>>();
                let mut response =
                    json!({"functionResponse":{"id":id,"name":name,"response":{"output":text}}});
                if !media.is_empty() {
                    response["functionResponse"]["parts"] = json!(media);
                }
                gemini_append(&mut contents, "user", vec![response]);
            }
            "reasoning" => {
                let Some(raw) = item["encrypted_content"]
                    .as_str()
                    .and_then(|s| s.strip_prefix("bridge-gemini:"))
                else {
                    continue;
                };
                let part: Value =
                    serde_json::from_str(raw).map_err(|_| ByokError::UnsupportedProtocol)?;
                if let Some(call) = part.get("functionCall") {
                    let id = string(&call["id"])?;
                    let name = string(&call["name"])?;
                    signed_calls.insert(id.to_owned());
                    tool_names.insert(id.to_owned(), name.to_owned());
                }
                gemini_append(&mut contents, "model", vec![part]);
            }
            "local_shell_call" => {
                let id = item
                    .get("call_id")
                    .filter(|v| v.is_string())
                    .or_else(|| item.get("id"))
                    .and_then(Value::as_str)
                    .ok_or(ByokError::UnsupportedProtocol)?;
                tool_names.insert(id.to_owned(), "local_shell".into());
                gemini_append(
                    &mut contents,
                    "model",
                    vec![
                        json!({"functionCall":{"id":id,"name":"local_shell","args":item["action"]},"thoughtSignature":"skip_thought_signature_validator"}),
                    ],
                );
            }
            "additional_tools" => {}
            "tool_search_output" => {
                let id = string(&item["call_id"])?;
                let name = tool_names.get(id).ok_or(ByokError::UnsupportedShape(
                    "tool discovery output has no matching call",
                ))?;
                gemini_append(
                    &mut contents,
                    "user",
                    vec![
                        json!({"functionResponse":{"id":id,"name":name,"response":discovery_result(&item, &tools)?}}),
                    ],
                );
            }
            "agent_message" => {
                gemini_append(
                    &mut contents,
                    "user",
                    vec![
                        json!({"text":format!("Agent message from {} to {}",string(&item["author"])?,string(&item["recipient"])?)}),
                    ],
                );
                gemini_append(&mut contents, "user", gemini_parts(&item["content"])?);
            }
            "web_search_call" => {
                if let Some(raw) = item["encrypted_content"]
                    .as_str()
                    .and_then(|s| s.strip_prefix("bridge-gemini-web:"))
                {
                    let parts: Vec<Value> = serde_json::from_str(raw).map_err(|_| {
                        ByokError::UnsupportedShape("invalid Gemini server-tool continuation")
                    })?;
                    gemini_append(&mut contents, "model", parts);
                } else {
                    let public = historical_search(&item);
                    gemini_append(&mut contents, "model", vec![json!({"text":public["text"]})]);
                }
            }
            _ => {
                return Err(ByokError::UnsupportedShape(
                    "history item has no Gemini representation",
                ));
            }
        }
    }
    let mut out = json!({"contents":contents});
    if !system.is_empty() {
        out["systemInstruction"] = json!({"parts":system});
    }
    let mut declarations = Vec::new();
    let mut native = Vec::new();
    let mut descriptions = NamespaceDescriptions::default();
    for entry in &tools {
        let tool = &entry.wire;
        if is_web_search(tool) {
            match tool_choice_kind(input) {
                Some("none" | "function" | "custom" | "tool_search") => continue,
                None | Some("auto") if unrestricted_live_search(tool) => {}
                None | Some("auto") => {
                    return Err(ByokError::UnsupportedShape(
                        "Google Search cannot enforce the requested search policy, filters or location",
                    ));
                }
                _ => {
                    return Err(ByokError::UnsupportedShape(
                        "Gemini cannot preserve this tool choice with Google Search enabled",
                    ));
                }
            }
            native.push(json!({"googleSearch":{}}));
            out["toolConfig"]["includeServerSideToolInvocations"] = json!(true);
        } else {
            let mut declaration =
                json!({"name":tool_name(tool)?,"description":descriptions.for_tool(entry)});
            if entry.identity.custom {
                // This schema is Bridge-owned: raw tools have no user JSON
                // schema to weaken. Use Gemini's native typed Schema for the
                // single string wrapper instead of requiring JSON-Schema-aware
                // intermediaries. Preserve user function schemas verbatim below.
                declaration["parameters"] = json!({"type":"object","properties":{"input":{"type":"string","description":"The complete original raw tool input, encoded as a JSON string."}},"required":["input"]});
            } else {
                declaration["parametersJsonSchema"] = tool_schema(tool)?;
            }
            declarations.push(declaration);
        }
    }
    if !declarations.is_empty() {
        native.push(json!({"functionDeclarations":declarations}));
    }
    if !native.is_empty() {
        out["tools"] = json!(native);
    }
    if let Some(choice) = input.get("tool_choice").filter(|v| !v.is_null()) {
        out["toolConfig"]["functionCallingConfig"] = match choice.as_str().or_else(|| {
            choice["type"]
                .as_str()
                .filter(|v| matches!(*v, "auto" | "none" | "required"))
        }) {
            // VALIDATED preserves automatic text/tool selection while enforcing
            // the declared schema, unlike Gemini AUTO's best-effort arguments.
            Some("auto") => json!({"mode":"VALIDATED"}),
            Some("required") => json!({"mode":"ANY"}),
            Some("none") => json!({"mode":"NONE"}),
            _ => json!({"mode":"ANY","allowedFunctionNames":[call_name(choice)?]}),
        };
    }
    for (source, target) in [
        ("temperature", "temperature"),
        ("top_p", "topP"),
        ("max_output_tokens", "maxOutputTokens"),
        ("stop", "stopSequences"),
    ] {
        if matches!(
            model,
            "gemini-4-carbon" | "gemini-4-neon" | "gemini-4-hydrogen"
        ) && matches!(source, "temperature" | "top_p")
        {
            continue;
        }
        if let Some(v) = input.get(source) {
            out["generationConfig"][target] = v.clone();
        }
    }
    if let Some(format) = input
        .pointer("/text/format")
        .filter(|v| v["type"] == "json_schema")
    {
        out["generationConfig"]["responseMimeType"] = json!("application/json");
        out["generationConfig"]["responseJsonSchema"] = format["schema"].clone();
    }
    if input
        .pointer("/text/format/type")
        .or_else(|| input.pointer("/response_format/type"))
        .is_some_and(|v| v == "json_object")
    {
        out["generationConfig"]["responseMimeType"] = json!("application/json");
    }
    Ok(out)
}

/// DeepSeek's Responses endpoint ignores namespaces/discovery and only accepts
/// apply_patch as a custom tool. Send portable functions and restore native
/// identities in the matching response translator instead of losing tools.
#[cfg(test)]
fn deepseek_responses(model: &str, input: &Value) -> Result<Value> {
    function_responses("deepseek", model, input)
}
fn function_responses(provider: &str, model: &str, input: &Value) -> Result<Value> {
    let mut out = input.clone();
    if input
        .get("previous_response_id")
        .is_some_and(|v| !v.is_null())
    {
        return Err(ByokError::UnsupportedShape(
            "This adapter requires full stateless Responses history",
        ));
    }
    if provider == "kimi"
        && input
            .get("tool_choice")
            .filter(|v| !v.is_null())
            .is_some_and(|v| v != "auto" && v["type"] != "auto")
    {
        return Err(ByokError::UnsupportedShape(
            "Kimi Responses currently supports automatic tool choice only; choose Chat Completions for other tool policies",
        ));
    }
    if input
        .get("tool_choice")
        .is_some_and(|v| v["type"] == "auto")
    {
        out["tool_choice"] = json!("auto");
    }
    let tools = portable_tools(input)?;
    let mut definitions = Vec::new();
    let mut descriptions = NamespaceDescriptions::default();
    for entry in &tools {
        let tool = &entry.wire;
        if is_web_search(tool) {
            let search = match provider {
                "deepseek" if matches!(model, "deepseek-flash" | "deepseek-v4-pro") => {
                    let flash = model == "deepseek-flash";
                    match tool_choice_kind(input) {
                        Some("none" | "function" | "custom" | "tool_search") => continue,
                        Some("required" | "web_search" | "web_search_preview") if flash => {
                            return Err(ByokError::UnsupportedShape(
                                "DeepSeek Flash search is selected automatically and cannot be forced",
                            ));
                        }
                        _ => {}
                    }
                    if !unrestricted_live_search(tool) {
                        return Err(ByokError::UnsupportedShape(
                            "DeepSeek cannot enforce the requested search policy, filters or location",
                        ));
                    }
                    json!({"type":if flash {"deepseek_web_search"} else {"web_search"}})
                }
                "xai" => {
                    let mut search = tool.clone();
                    if [
                        "filters",
                        "user_location",
                        "external_web_access",
                        "search_context_size",
                    ]
                    .iter()
                    .any(|field| search.get(field).is_some())
                    {
                        return Err(ByokError::UnsupportedShape(
                            "provider search cannot preserve the requested OpenAI search controls",
                        ));
                    }
                    search["type"] = json!("web_search");
                    search
                }
                _ => {
                    return Err(ByokError::UnsupportedShape(
                        "this model has no equivalent server web search tool",
                    ));
                }
            };
            definitions.push(search);
        } else {
            let mut definition = json!({"type":"function","name":tool_name(tool)?,"description":descriptions.for_tool(entry),"parameters":tool_schema(tool)?});
            if let Some(strict) = tool.get("strict") {
                definition["strict"] = strict.clone();
            }
            definitions.push(definition);
        }
    }
    if !definitions.is_empty() {
        out["tools"] = json!(definitions);
    } else {
        out.as_object_mut().unwrap().remove("tools");
    }
    let mut history = Vec::new();
    for mut item in items(input)? {
        match item["type"].as_str().unwrap_or("message") {
            "additional_tools" => continue,
            "function_call" | "custom_tool_call" | "tool_search_call" => {
                let custom = item["type"] == "custom_tool_call";
                item = json!({"type":"function_call","call_id":string(&item["call_id"])?,"name":call_name(&item)?,"arguments":arguments(if custom{&item["input"]}else{&item["arguments"]},custom)?.to_string()});
            }
            "tool_search_output" => {
                item = json!({"type":"function_call_output","call_id":string(&item["call_id"])?,"output":discovery_result(&item, &tools)?.to_string()});
            }
            "custom_tool_call_output" => {
                item["type"] = json!("function_call_output");
            }
            "reasoning" if provider == "deepseek" => {
                if let Some(raw) = item["encrypted_content"]
                    .as_str()
                    .and_then(|v| v.strip_prefix("bridge-chat:"))
                {
                    let text: Value = serde_json::from_str(raw).map_err(|_| {
                        ByokError::UnsupportedShape("invalid private Chat reasoning")
                    })?;
                    item["content"] = json!([{"type":"reasoning_text","text":text}]);
                    item.as_object_mut().unwrap().remove("encrypted_content");
                }
            }
            "message" => {
                if provider == "deepseek" && item["role"] == "developer" {
                    item["role"] = json!("system");
                }
            }
            "web_search_call" | "function_call_output" | "reasoning" => {}
            _ => {
                return Err(ByokError::UnsupportedShape(
                    "history item has no provider Responses representation",
                ));
            }
        }
        history.push(item);
    }
    out["input"] = json!(history);
    if let Some(choice) = input.get("tool_choice").filter(|v| !v.is_null()) {
        let kind = choice.as_str().or_else(|| choice["type"].as_str());
        out["tool_choice"] = match kind {
            Some(mode @ ("auto" | "none" | "required")) => json!(mode),
            Some("function" | "custom" | "tool_search") if choice.is_object() => {
                let name = if kind == Some("tool_search") {
                    qualified_tool_name(None, "tool_search")
                } else {
                    call_name(choice)?
                };
                if !out["tools"].as_array().is_some_and(|tools| {
                    tools
                        .iter()
                        .any(|t| t["type"] == "function" && t["name"] == name)
                }) {
                    return Err(ByokError::UnsupportedShape("forced tool is not declared"));
                }
                json!({"type":"function","name":name})
            }
            Some("web_search" | "web_search_preview") if choice.is_object() => {
                let tool = out["tools"]
                    .as_array()
                    .and_then(|tools| {
                        tools.iter().find(|t| {
                            matches!(
                                t["type"].as_str(),
                                Some("web_search" | "web_search_preview")
                            )
                        })
                    })
                    .ok_or(ByokError::UnsupportedShape("forced search is not declared"))?;
                json!({"type":tool["type"]})
            }
            _ => {
                return Err(ByokError::UnsupportedShape(
                    "provider Responses cannot preserve the requested tool choice",
                ));
            }
        };
    }
    Ok(out)
}

/// Wire configuration only: no credentials, route authorization or prices.
#[derive(Clone)]
pub struct ProviderModel {
    pub id: String,
    pub protocol: ProviderProtocol,
    pub parameters: BTreeMap<String, String>,
    pub request_options: Option<ByokRequestOptions>,
    pub reasoning: Option<ReasoningConfig>,
}
impl From<&ByokModel> for ProviderModel {
    fn from(model: &ByokModel) -> Self {
        Self {
            id: model.id.clone(),
            protocol: model.protocol,
            parameters: model.parameters.clone(),
            request_options: model.request_options.clone(),
            reasoning: model.reasoning.clone(),
        }
    }
}
impl ProviderModel {
    pub fn hosted(id: &str, protocol: ProviderProtocol) -> Self {
        Self {
            id: id.into(),
            protocol,
            parameters: BTreeMap::new(),
            request_options: None,
            reasoning: None,
        }
    }
}
pub fn build(provider: &str, model: &ByokModel, input: &Value, cache_key: &str) -> Result<Value> {
    compile(provider, &ProviderModel::from(model), input, cache_key)
}
pub fn compile(
    provider: &str,
    model: &ProviderModel,
    input: &Value,
    cache_key: &str,
) -> Result<Value> {
    let options = model.request_options.as_ref();
    let mut input = input.clone();
    if let Some(config) = &model.reasoning {
        bridge_core::validate_parameter_config(config, &model.parameters)
            .map_err(|_| ByokError::UnsupportedProtocol)?;
        for (key, value) in &model.parameters {
            let parameter = config
                .parameters
                .iter()
                .find(|p| p.key == *key)
                .ok_or(ByokError::UnsupportedProtocol)?;
            if !bridge_core::model_parameter_enabled(parameter, &model.parameters, config.default) {
                continue;
            }
            let parsed = if matches!(parameter.kind.as_str(), "number" | "integer" | "json") {
                serde_json::from_str(value).map_err(|_| ByokError::UnsupportedProtocol)?
            } else {
                json!(value)
            };
            match key.as_str() {
                "cache.mode" => {}
                "reasoning.mode" => input["reasoning"]["mode"] = parsed,
                "reasoning.context" => input["reasoning"]["context"] = parsed,
                "text.verbosity" => input["text"]["verbosity"] = parsed,
                "temperature" | "top_p" | "max_output_tokens" | "service_tier" | "tool_choice" => {
                    input[key] = parsed
                }
                _ => return Err(ByokError::UnsupportedProtocol),
            }
        }
    }
    let input = &input;
    if let Some(o) = options
        && !o.cache_modes.contains(&o.cache_mode)
    {
        return Err(ByokError::UnsupportedProtocol);
    }
    let mut out = match model.protocol {
        ProviderProtocol::Responses if matches!(provider, "deepseek" | "xai" | "kimi") => {
            function_responses(provider, &model.id, input)?
        }
        ProviderProtocol::Responses => normalize_responses_history(input),
        ProviderProtocol::LocalNative => input.clone(),
        ProviderProtocol::ChatCompletions => chat(&model.id, input, true)?,
        ProviderProtocol::AnthropicMessages => anthropic(&model.id, input, true)?,
        ProviderProtocol::GeminiGenerateContent => gemini(&model.id, input, true)?,
    };
    if model.protocol != ProviderProtocol::GeminiGenerateContent {
        out["model"] = json!(model.id);
    }
    let mode = model
        .parameters
        .get("cache.mode")
        .map(String::as_str)
        .or_else(|| options.map(|o| o.cache_mode.as_str()))
        .unwrap_or("implicit");
    // A live scoped request carries the user's selected effort in the
    // Responses reasoning object. The catalog value is only a default and
    // must not overwrite a per-thread setting.
    let selected_effort = input
        .pointer("/reasoning/effort")
        .and_then(Value::as_str)
        .map(str::to_owned);
    if let Some(effort) = selected_effort
        .as_deref()
        .or_else(|| options.and_then(|o| o.reasoning_effort.as_deref()))
    {
        match model.protocol {
            ProviderProtocol::Responses => out["reasoning"]["effort"] = json!(effort),
            ProviderProtocol::AnthropicMessages => {
                out["thinking"] = if anthropic_adaptive_only(&model.id) {
                    json!({"type":"adaptive","display":"summarized"})
                } else {
                    json!({"type":"adaptive"})
                };
                out["output_config"]["effort"] = json!(effort);
            }
            ProviderProtocol::GeminiGenerateContent => {
                // Google examples and qualified catalog values use lowercase.
                // Keep the selected value stable across the native relay's
                // strict enum validation instead of changing its casing.
                out["generationConfig"]["thinkingConfig"] =
                    json!({"thinkingLevel":effort.to_ascii_lowercase()})
            }
            _ => {
                out["reasoning_effort"] = json!(effort);
            }
        }
    }
    match provider {
        "openai" => {
            if out["service_tier"] == "standard" {
                out["service_tier"] = json!("default");
            }
            out.as_object_mut()
                .unwrap()
                .remove("prompt_cache_retention");
            out["prompt_cache_key"] = json!(cache_key);
            let explicit = mode.starts_with("explicit_");
            let ttl = mode.trim_start_matches("explicit_");
            if !matches!(ttl, "30m" | "12h") {
                return Err(ByokError::UnsupportedProtocol);
            }
            out["prompt_cache_options"] =
                json!({"mode":if explicit{"explicit"}else{"implicit"},"ttl":ttl});
        }
        "anthropic" => {
            if anthropic_adaptive_only(&model.id)
                && out["tool_choice"]["type"]
                    .as_str()
                    .is_some_and(|t| !matches!(t, "auto" | "none"))
            {
                return Err(ByokError::UnsupportedProtocol);
            }
            if mode != "off" && mode != "implicit" {
                if !matches!(mode, "5m" | "1h") {
                    return Err(ByokError::UnsupportedProtocol);
                }
                out["cache_control"] = json!({"type":"ephemeral","ttl":mode});
            }
        }
        "xai" => {
            out["prompt_cache_key"] = json!(cache_key);
            out.as_object_mut()
                .unwrap()
                .remove("prompt_cache_retention");
            out.as_object_mut().unwrap().remove("prompt_cache_options");
        }
        "kimi" => {
            out["prompt_cache_key"] = json!(cache_key);
            out.as_object_mut()
                .unwrap()
                .remove("prompt_cache_retention");
            if model.protocol == ProviderProtocol::ChatCompletions {
                if let Some(thinking) = options.and_then(|o| o.thinking) {
                    out["thinking"] = json!({"type":if thinking {"enabled"} else {"disabled"}});
                }
                // A forced function is incompatible with enabled/default thinking.
                if out["tool_choice"].is_object() && options.and_then(|o| o.thinking) != Some(false)
                {
                    return Err(ByokError::UnsupportedShape(
                        "Kimi forced function choice requires explicitly disabled thinking",
                    ));
                }
            }
        }
        "deepseek" => {
            if model.protocol == ProviderProtocol::ChatCompletions
                && let Some(effort) = selected_effort.as_deref()
            {
                out["thinking"] = json!({"type":if effort == "none" {"disabled"} else {"enabled"}});
                if effort == "none" {
                    out.as_object_mut().unwrap().remove("reasoning_effort");
                }
            }
            if let Some(items) = out["input"].as_array_mut() {
                for item in items {
                    if item["role"] == "developer" {
                        item["role"] = json!("system");
                    }
                }
            }
            out.as_object_mut()
                .unwrap()
                .remove("prompt_cache_retention");
            out.as_object_mut().unwrap().remove("prompt_cache_options");
            out.as_object_mut().unwrap().remove("prompt_cache_key");
        }
        "zai" => {
            out["thinking"] = json!({"type":"enabled"});
        }
        "minimax" => {
            out["reasoning_split"] = json!(true);
            for key in ["temperature", "top_p", "stop", "parallel_tool_calls"] {
                out.as_object_mut().unwrap().remove(key);
            }
        }
        "qwen" => {
            if let Some(thinking) = options.and_then(|o| o.thinking) {
                out["enable_thinking"] = json!(thinking);
            }
            if mode == "explicit_5m" {
                let messages = out["messages"]
                    .as_array_mut()
                    .ok_or(ByokError::UnsupportedProtocol)?;
                let message = messages
                    .iter_mut()
                    .rev()
                    .find(|m| m["role"] == "user" || m["role"] == "system")
                    .ok_or(ByokError::UnsupportedProtocol)?;
                if message["content"].is_string() {
                    message["content"] = json!([{"type":"text","text":message["content"]}]);
                }
                let block = message["content"]
                    .as_array_mut()
                    .and_then(|a| a.last_mut())
                    .ok_or(ByokError::UnsupportedProtocol)?;
                block["cache_control"] = json!({"type":"ephemeral"});
            }
        }
        _ => {}
    }
    Ok(out)
}

/// A single aggregate cache-write count cannot price mixed lifetimes reliably.
pub fn mixed_cache_ttls(value: &Value) -> bool {
    fn visit(value: &Value, ttls: &mut std::collections::BTreeSet<String>) {
        match value {
            Value::Object(fields) => {
                for key in [
                    "prompt_cache_options",
                    "prompt_cache_breakpoint",
                    "cache_control",
                ] {
                    if let Some(ttl) = fields.get(key).and_then(|v| v["ttl"].as_str()) {
                        ttls.insert(ttl.into());
                    }
                }
                for value in fields.values() {
                    visit(value, ttls);
                }
            }
            Value::Array(values) => {
                for value in values {
                    visit(value, ttls);
                }
            }
            _ => {}
        }
    }
    let mut ttls = std::collections::BTreeSet::new();
    visit(value, &mut ttls);
    ttls.len() > 1
}

#[cfg(test)]
mod desktop_tools {
    use super::*;

    #[test]
    fn large_namespaces_keep_one_shared_description_without_losing_tools() {
        let shared = "SHARED_DOCUMENTATION_MARKER ".repeat(300);
        let schema =
            json!({"type":"object","properties":{"query":{"type":"string"}},"required":["query"]});
        let mut tools = (0..233)
            .map(|i| json!({"type":"function","name":format!("lookup_{i}"),"description":"Look up a record.","parameters":schema}))
            .collect::<Vec<_>>();
        tools.push(json!({"type":"custom","name":"raw","format":{"type":"grammar","syntax":"lark","definition":"start: UNIQUE_RAW_GRAMMAR"}}));
        let input = json!({"input":"hello","tools":[{"type":"namespace","name":"plugin","description":shared,"tools":tools}]});

        let claude = anthropic("claude", &input, true).unwrap();
        let chat = chat("chat", &input, true).unwrap();
        let gemini = gemini("gemini", &input, true).unwrap();
        let responses = function_responses("xai", "responses", &input).unwrap();
        let lookup_alias = qualified_tool_name(Some("plugin"), "lookup_0");
        let raw_alias = qualified_tool_name(Some("plugin"), "raw");
        for (declarations, schema_field, chat_wrapper) in [
            (&claude["tools"], "input_schema", false),
            (&chat["tools"], "parameters", true),
            (
                &gemini["tools"][0]["functionDeclarations"],
                "parametersJsonSchema",
                false,
            ),
            (&responses["tools"], "parameters", false),
        ] {
            assert_eq!(declarations.as_array().unwrap().len(), 234);
            let definition = |i: usize| {
                if chat_wrapper {
                    &declarations[i]["function"]
                } else {
                    &declarations[i]
                }
            };
            assert_eq!(definition(0)["name"], lookup_alias);
            assert_eq!(definition(0)[schema_field], schema);
            assert!(
                definition(0)["description"]
                    .as_str()
                    .unwrap()
                    .contains(&shared)
            );
            assert_eq!(definition(233)["name"], raw_alias);
            let raw = definition(233)["description"].as_str().unwrap();
            assert!(raw.contains("UNIQUE_RAW_GRAMMAR"));
            assert!(raw.contains(&lookup_alias));
            let wire = declarations.to_string();
            assert_eq!(wire.matches("SHARED_DOCUMENTATION_MARKER").count(), 300);
            assert!(wire.len() < 150_000, "{} bytes", wire.len());
        }
    }

    #[test]
    fn arbitrary_names_schemas_grammar_and_empty_inventory_do_not_depend_on_known_tools() {
        let schema = json!({"type":"object","properties":{"payload":{"oneOf":[{"type":"string"},{"type":"array","items":{"type":"integer"}}]}},"required":["payload"],"additionalProperties":false});
        let names = [
            "new_tool",
            "plugin.name/with spaces",
            "工具",
            &"x".repeat(200),
        ];
        for name in names {
            let input = json!({"input":"hello","tools":[
                {"type":"namespace","name":"unseen.plugin","description":"Preserve namespace instructions","tools":[{"type":"function","name":name,"description":"Function description","strict":true,"parameters":schema}]},
                {"type":"custom","name":"freeform","description":"Original custom description","format":{"type":"grammar","syntax":"lark","definition":"start: /[a-z]+/"}}
            ],"parallel_tool_calls":false});
            let shaped = anthropic("synthetic", &input, true).unwrap();
            let alias = shaped["tools"][0]["name"].as_str().unwrap();
            assert!(
                alias.len() <= 64
                    && alias
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            );
            assert_eq!(shaped["tools"][0]["input_schema"], schema);
            assert_eq!(shaped["tools"][0]["strict"], true);
            assert!(
                shaped["tools"][0]["description"]
                    .as_str()
                    .unwrap()
                    .contains("Preserve namespace instructions")
            );
            assert!(
                shaped["tools"][1]["description"]
                    .as_str()
                    .unwrap()
                    .contains("start: /[a-z]+/")
            );
            assert_eq!(shaped["tool_choice"]["disable_parallel_tool_use"], true);
            assert_eq!(tool_kinds(&input).get(alias).unwrap().name, name);
        }
        let empty = anthropic(
            "synthetic",
            &json!({"instructions":null,"input":"hello","tools":[],"tool_choice":null}),
            true,
        )
        .unwrap();
        assert!(empty.get("tools").is_none());
        assert!(empty.get("tool_choice").is_none());
    }
    #[test]
    fn optional_tools_can_be_disabled_without_reexposing_historical_definitions() {
        let declaration = json!({"type":"namespace","name":"disabled_plugin","tools":[{"type":"function","name":"read","parameters":{"type":"object"}}]});
        let input = json!({"input":[
            {"type":"tool_search_call","call_id":"discovery","execution":"client","arguments":{"query":"read"}},
            {"type":"tool_search_output","call_id":"discovery","execution":"client","status":"completed","tools":[declaration]},
            {"type":"function_call","namespace":"disabled_plugin","name":"read","call_id":"old-call","arguments":"{}"},
            {"type":"function_call_output","call_id":"old-call","output":"old result"}
        ],"tools":[]});
        let shaped = anthropic("synthetic", &input, true).unwrap();
        assert!(shaped.get("tools").is_none());
        assert_eq!(
            shaped["messages"][1]["content"][0]["tool_use_id"],
            "discovery"
        );
        assert_eq!(
            shaped["messages"][3]["content"][0]["tool_use_id"],
            "old-call"
        );
    }
    #[test]
    fn unsupported_opaque_history_and_server_policies_fail_without_silent_content_loss() {
        for history in [
            json!({"type":"compaction","encrypted_content":"opaque"}),
            json!({"type":"message","role":"user","content":[{"type":"input_audio","audio_url":"data:audio/wav;base64,AA=="}]}),
        ] {
            assert!(matches!(
                anthropic("synthetic", &json!({"input":[history]}), true),
                Err(ByokError::UnsupportedShape(_))
            ));
        }
        assert!(matches!(
            anthropic(
                "synthetic",
                &json!({"input":"hi","tools":[{"type":"web_search","external_web_access":false}]}),
                true
            ),
            Err(ByokError::UnsupportedShape(_))
        ));
        let input = json!({"input":"hi","tools":[{"type":"function","name":"future_tool","parameters":{"type":"object"}}],"tool_choice":{"type":"function","name":"future_tool"}});
        assert_eq!(
            anthropic("synthetic", &input, true).unwrap()["tool_choice"],
            json!({"type":"tool","name":"future_tool"})
        );
    }
}

#[cfg(test)]
mod portable_adapter_regressions {
    use super::*;

    #[test]
    fn codex_app_results_without_call_ids_keep_text_and_media_as_context() {
        let input = json!({"input":[
            {"type":"message","role":"assistant","content":[{"type":"output_text","text":"previous turn"}]},
            {"type":"function_call_output","id":"native-app-result","name":"open_page","namespace":"connector","output":"page opened"},
            {"type":"function_call_output","id":"native-image-result","name":"capture_page","namespace":"connector","output":[{"type":"input_text","text":"attached screenshot"},{"type":"input_image","image_url":"data:image/png;base64,AA=="}]},
            {"type":"message","role":"user","content":"latest question"},
            {"type":"function_call","name":"read","call_id":"call-read","arguments":"{}"},
            {"type":"function_call_output","name":"read","call_id":"call-read","output":"paired result"}
        ]});
        let claude = anthropic("claude-opus-5-5", &input, true).unwrap();
        assert_eq!(
            claude["messages"][1]["content"][0]["text"],
            "Codex tool result from connector.open_page"
        );
        assert_eq!(claude["messages"][1]["content"][1]["text"], "page opened");
        assert_eq!(
            claude["messages"][1]["content"][4]["source"]["data"],
            "AA=="
        );
        assert_eq!(
            claude["messages"][3]["content"][0]["tool_use_id"],
            "call-read"
        );

        let chat = chat("chat", &input, true).unwrap();
        assert_eq!(chat["messages"][1]["role"], "user");
        assert_eq!(
            chat["messages"][2]["content"][2]["image_url"]["url"],
            "data:image/png;base64,AA=="
        );
        assert_eq!(chat["messages"][5]["tool_call_id"], "call-read");

        let gemini = gemini("gemini", &input, true).unwrap();
        assert_eq!(
            gemini["contents"][1]["parts"][4]["inlineData"]["data"],
            "AA=="
        );
        assert_eq!(
            gemini["contents"][3]["parts"][0]["functionResponse"]["id"],
            "call-read"
        );

        let responses = function_responses("deepseek", "responses", &input).unwrap();
        assert_eq!(responses["input"][1]["type"], "message");
        assert_eq!(
            responses["input"][2]["content"][2],
            input["input"][2]["output"][1]
        );
        assert_eq!(responses["input"][5]["call_id"], "call-read");

        let mut malformed = input.clone();
        malformed["input"][1]
            .as_object_mut()
            .unwrap()
            .remove("name");
        assert!(matches!(
            anthropic("claude-opus-5-5", &malformed, true),
            Err(ByokError::UnsupportedShape(
                "standalone Codex tool result is missing its tool name"
            ))
        ));
        assert_eq!(normalize_responses_history(&input), input);
    }

    pub fn discovery_history() -> Value {
        json!({"input":[
            {"type":"message","role":"user","content":"inspect"},
            {"type":"tool_search_call","call_id":"discover","execution":"client","arguments":{"query":"plugin"}},
            {"type":"tool_search_output","call_id":"discover","execution":"client","tools":[{"type":"namespace","name":"plugin","tools":[{"type":"custom","name":"exec","format":{"type":"grammar","syntax":"lark","definition":"start: /.+/"}}]}]},
            {"type":"custom_tool_call","namespace":"plugin","name":"exec","call_id":"exec-1","input":"read only"},
            {"type":"function_call","name":"other","call_id":"exec-2","arguments":"{}"},
            {"type":"custom_tool_call_output","call_id":"exec-1","output":"done"},
            {"type":"function_call_output","call_id":"exec-2","output":"done too"}
        ],"tools":[{"type":"tool_search","execution":"client","parameters":{"type":"object","properties":{"query":{"type":"string"}}}},{"type":"function","name":"other","parameters":{"type":"object","properties":{}}}],"tool_choice":{"type":"auto"}})
    }

    #[test]
    fn discovery_history_reuses_only_exact_current_tool_schemas() {
        let mut input = discovery_history();
        let grammar = "start: DISCOVERY_SCHEMA_MARKER";
        input["input"][2]["tools"][0]["tools"][0]["format"]["definition"] = json!(grammar);
        let bytes = [
            anthropic("claude", &input, true).unwrap(),
            chat("chat", &input, true).unwrap(),
            gemini("gemini", &input, true).unwrap(),
            function_responses("xai", "responses", &input).unwrap(),
        ];
        for request in bytes {
            let wire = request.to_string();
            assert_eq!(wire.matches(grammar).count(), 1, "{wire}");
            assert_eq!(wire.matches(r#""discover""#).count(), 2, "{wire}");
        }

        let old = input["input"][2].clone();
        let mut updated = old["tools"][0].clone();
        updated["tools"][0]["format"]["definition"] = json!("start: NEW_SCHEMA");
        input["tools"].as_array_mut().unwrap().push(updated);
        let active = portable_tools(&input).unwrap();
        let history = discovery_result(&old, &active).unwrap();
        assert_eq!(history["tools"][0]["format"]["definition"], grammar);

        input["tools"] = json!([]);
        let active = portable_tools(&input).unwrap();
        assert!(active.is_empty());
        assert_eq!(discovery_result(&old, &active).unwrap(), history);
    }

    #[test]
    fn discovery_matches_shared_descriptions_independently_of_emission_order() {
        let old = json!({"tools":[{"type":"namespace","name":"plugin","description":"old shared description","tools":[
            {"type":"function","name":"first","parameters":{"type":"object"}},
            {"type":"function","name":"second","parameters":{"type":"object"}}
        ]}]});
        let mut current = old.clone();
        current["tools"][0]["tools"]
            .as_array_mut()
            .unwrap()
            .reverse();
        let active = portable_tools(&current).unwrap();
        let history = discovery_result(&old, &active).unwrap();
        assert_eq!(
            history["tools"],
            json!([
                {"name":qualified_tool_name(Some("plugin"), "first")},
                {"name":qualified_tool_name(Some("plugin"), "second")}
            ])
        );

        current["tools"][0]["description"] = json!("new shared description");
        let active = portable_tools(&current).unwrap();
        let history = discovery_result(&old, &active).unwrap();
        assert_eq!(history["tools"][0]["parameters"], json!({"type":"object"}));
        assert_eq!(history["tools"][1]["parameters"], json!({"type":"object"}));
        let wire = history.to_string();
        assert_eq!(wire.matches("old shared description").count(), 1);
        assert!(!wire.contains("new shared description"));
    }

    #[test]
    fn discovery_and_parallel_custom_calls_roundtrip_in_chat_and_gemini() {
        let input = discovery_history();
        let chat = chat("arbitrary-model", &input, true).unwrap();
        assert_eq!(chat["tools"].as_array().unwrap().len(), 3);
        assert_eq!(
            chat["messages"][1]["tool_calls"][0]["function"]["name"],
            "tool_search"
        );
        assert_eq!(
            chat["messages"][3]["tool_calls"].as_array().unwrap().len(),
            2
        );
        assert_eq!(
            chat["messages"][3]["tool_calls"][0]["function"]["arguments"],
            r#"{"input":"read only"}"#
        );
        assert_eq!(chat["tool_choice"], "auto");
        let gemini = gemini("gemini-3.8-flash", &input, true).unwrap();
        assert_eq!(
            gemini["tools"][0]["functionDeclarations"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        assert_eq!(gemini["contents"][3]["parts"].as_array().unwrap().len(), 2);
        assert_eq!(gemini["contents"][4]["parts"].as_array().unwrap().len(), 2);
        assert_eq!(
            gemini["contents"][3]["parts"][0]["functionCall"]["args"]["input"],
            "read only"
        );
        assert_eq!(
            gemini["toolConfig"]["functionCallingConfig"]["mode"],
            "VALIDATED"
        );
    }
    #[test]
    fn additional_tools_without_top_level_tools_are_admitted() {
        let input = json!({"input":[{"type":"additional_tools","tools":[{"type":"function","name":"read","parameters":{"type":"object"}}]},{"role":"user","content":"hi"}]});
        assert_eq!(
            chat("x", &input, true).unwrap()["tools"][0]["function"]["name"],
            "read"
        );
        assert_eq!(
            gemini("x", &input, true).unwrap()["tools"][0]["functionDeclarations"][0]["name"],
            "read"
        );
        // additional_tools is an explicit declaration, not a historical discovery result.
        let mut input = input;
        input["tools"] = json!([]);
        assert_eq!(portable_tools(&input).unwrap().len(), 1);
    }
    #[test]
    fn tool_images_follow_all_chat_results_and_stay_in_gemini_response() {
        let mut input = discovery_history();
        input["input"][5]["output"] = json!([{"type":"input_text","text":"screenshot"},{"type":"input_image","image_url":"data:image/png;base64,AA=="}]);
        let chat = chat("x", &input, true).unwrap();
        let messages = chat["messages"].as_array().unwrap();
        assert_eq!(messages[messages.len() - 2]["role"], "tool");
        assert_eq!(messages.last().unwrap()["content"][0]["type"], "image_url");
        let g = gemini("x", &input, true).unwrap();
        assert_eq!(
            g["contents"][4]["parts"][0]["functionResponse"]["parts"][0]["inlineData"]["mimeType"],
            "image/png"
        );
    }
    #[test]
    fn deepseek_does_not_drop_discovery_namespaces_or_custom_inputs() {
        let mut input = discovery_history();
        input["input"]
            .as_array_mut()
            .unwrap()
            .insert(0, json!({"role":"developer","content":"instructions"}));
        input["input"].as_array_mut().unwrap().insert(2,json!({"type":"reasoning","id":"rs","content":[{"type":"reasoning_text","text":"private thinking"}]}));
        let ds = deepseek_responses("deepseek-flash", &input).unwrap();
        assert_eq!(ds["input"][0]["role"], "system");
        assert_eq!(ds["tools"].as_array().unwrap().len(), 3);
        assert_eq!(ds["tools"][0]["type"], "function");
        assert!(
            ds["input"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["content"][0]["text"] == "private thinking")
        );
        assert!(
            ds["input"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["type"] == "function_call"
                    && i["arguments"] == r#"{"input":"read only"}"#)
        );
        assert!(
            ds.to_string()
                .contains(&qualified_tool_name(Some("plugin"), "exec"))
        );
    }
    #[test]
    fn gemini_native_raw_wrapper_keeps_complex_user_function_schemas_verbatim() {
        let schema = json!({"type":"object","properties":{"x":{"oneOf":[{"type":"string"},{"type":"integer"}]}},"additionalProperties":false});
        let input = json!({"input":"hi","tools":[{"type":"custom","name":"exec","format":{"type":"grammar","syntax":"lark","definition":"start: /.+/"}},{"type":"function","name":"complex","parameters":schema}]});
        let request = gemini("gemini-4-argon", &input, true).unwrap();
        let declarations = &request["tools"][0]["functionDeclarations"];
        assert_eq!(
            declarations[0]["parameters"]["properties"]["input"]["type"],
            "string"
        );
        assert_eq!(declarations[0]["parameters"]["required"], json!(["input"]));
        assert!(declarations[0].get("parametersJsonSchema").is_none());
        assert_eq!(declarations[1]["parametersJsonSchema"], schema);
    }
    #[test]
    fn foreign_search_history_is_public_context_and_tool_aliases_are_unambiguous() {
        let input = json!({"input":[{"type":"web_search_call","status":"completed","action":{"type":"search","query":"prior query"}},{"role":"user","content":"continue"}]});
        let chat = chat("x", &input, true).unwrap();
        assert!(
            chat["messages"][0]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("prior query")
        );
        assert!(
            gemini("x", &input, true).unwrap()["contents"][0]["parts"][0]["text"]
                .as_str()
                .unwrap()
                .contains("do not execute again")
        );
        let claude = anthropic("x", &input, true).unwrap();
        assert!(
            claude["messages"][0]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("prior query")
        );
        assert!(claude.get("tools").is_none());
        let input = json!({"input":"hi","tools":[{"type":"function","name":"tool_search","parameters":{"type":"object"}},{"type":"tool_search","execution":"client","parameters":{"type":"object"}}]});
        assert!(portable_tools(&input).is_err());
    }
    #[test]
    fn responses_forced_custom_policy_follows_the_wrapper_and_rejects_unknown_policies() {
        for provider in ["xai", "deepseek"] {
            let input = json!({"input":"hi","tools":[{"type":"namespace","name":"plugin","tools":[{"type":"custom","name":"exec"}]}],"tool_choice":{"type":"custom","namespace":"plugin","name":"exec"}});
            let wire = function_responses(provider, "synthetic", &input).unwrap();
            assert_eq!(wire["tool_choice"]["type"], "function");
            assert_eq!(wire["tool_choice"]["name"], wire["tools"][0]["name"]);
            let mut invalid = input.clone();
            invalid["tool_choice"] = json!({"type":"allowed_tools","mode":"required","tools":[]});
            assert!(function_responses(provider, "synthetic", &invalid).is_err());
            invalid["tool_choice"] = json!({"type":"function","name":"missing"});
            assert!(function_responses(provider, "synthetic", &invalid).is_err());
            assert!(function_responses("kimi", "synthetic", &input).is_err());
        }
    }
    #[test]
    fn desktop_live_search_preserves_client_tools_and_explicit_search_policy() {
        let mut input: Value =
            serde_json::from_str(include_str!("../testdata/desktop-gemini-request.json")).unwrap();
        let desktop_search = input["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| is_web_search(tool))
            .unwrap()
            .clone();
        assert_eq!(desktop_search["external_web_access"], true);
        for model in [
            "gemini-4-carbon",
            "gemini-4-neon",
            "gemini-4-hydrogen",
            "gemini-4-argon",
            "gemini-3.8-flash",
        ] {
            let request = gemini(model, &input, true).unwrap();
            assert_eq!(request["tools"][0], json!({"googleSearch":{}}), "{model}");
            assert!(
                !request["tools"][1]["functionDeclarations"]
                    .as_array()
                    .unwrap()
                    .is_empty()
            );
            assert_eq!(
                request["toolConfig"],
                json!({"includeServerSideToolInvocations":true,"functionCallingConfig":{"mode":"VALIDATED"}})
            );
        }
        input["tools"] = json!([
            {"type":"function","name":"web_search","parameters":{"type":"object"}},
            desktop_search,
        ]);
        assert_eq!(
            deepseek_responses("deepseek-flash", &input).unwrap()["tools"],
            json!([{"type":"function","name":"web_search","description":"","parameters":{"type":"object"}},{"type":"deepseek_web_search"}])
        );
        assert_eq!(tool_kinds(&input)["web_search"].name, "web_search");
        input["tools"][1]["external_web_access"] = json!(false);
        assert!(deepseek_responses("deepseek-flash", &input).is_err());
        input["tools"][1]["external_web_access"] = json!(true);
        input["tool_choice"] = json!({"type":"web_search"});
        assert!(deepseek_responses("deepseek-flash", &input).is_err());
        assert!(gemini("gemini-4-carbon", &input, true).is_err());
        input["tool_choice"] = json!("none");
        let off = gemini("gemini-4-carbon", &input, true).unwrap();
        assert!(off["tools"][0].get("googleSearch").is_none());
        assert!(
            off["toolConfig"]
                .get("includeServerSideToolInvocations")
                .is_none()
        );
        let off = deepseek_responses("deepseek-flash", &input).unwrap();
        assert_eq!(off["tools"].as_array().unwrap().len(), 1);
        assert_eq!(off["tool_choice"], "none");
    }
    #[test]
    fn server_tools_are_native_or_explicitly_rejected() {
        let input = json!({"input":"hi","tools":[{"type":"web_search"}]});
        assert!(matches!(
            chat("x", &input, true),
            Err(ByokError::UnsupportedShape(_))
        ));
        assert_eq!(
            gemini("gemini-3.8-flash", &input, true).unwrap()["tools"][0]["googleSearch"],
            json!({})
        );
        assert_eq!(
            deepseek_responses("deepseek-flash", &input).unwrap()["tools"][0],
            json!({"type":"deepseek_web_search"})
        );
        assert_eq!(
            deepseek_responses("deepseek-v4-pro", &input).unwrap()["tools"][0],
            json!({"type":"web_search"})
        );
        let input =
            json!({"input":"hi","tools":[{"type":"web_search","external_web_access":false}]});
        assert!(gemini("x", &input, true).is_err());
        for tool in ["file_search", "code_interpreter", "computer_use_preview"] {
            let input = json!({"input":"hi","tools":[{"type":tool}]});
            assert!(chat("x", &input, true).is_err());
            assert!(gemini("x", &input, true).is_err());
        }
    }
}
