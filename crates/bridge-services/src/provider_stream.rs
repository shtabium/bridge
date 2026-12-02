//! Bounded streaming translation to Responses events. No tool execution and no retries.
use crate::byok::ByokError;
use bridge_core::ProviderProtocol;
use serde_json::{Value, json};
use std::collections::BTreeMap;

type Result<T> = std::result::Result<T, ByokError>;

fn anthropic_block_index(event: &Value) -> Result<usize> {
    event["index"]
        .as_u64()
        .and_then(|index| usize::try_from(index).ok())
        .ok_or(ByokError::UnsupportedShape(
            "Anthropic content block is missing a valid index",
        ))
}

/// Read pending IDs from the final provider request, after origin-scoped
/// continuation blocks have been restored. Completed searches cannot be reused.
pub fn pending_anthropic_searches(body: &[u8]) -> BTreeMap<String, String> {
    let mut pending = BTreeMap::new();
    let Ok(body) = serde_json::from_slice::<Value>(body) else {
        return pending;
    };
    for block in body["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|message| message["role"] == "assistant")
        .flat_map(|message| message["content"].as_array().into_iter().flatten())
    {
        if block["type"] == "server_tool_use" && block["name"] == "web_search" {
            if let Some(id) = block["id"].as_str() {
                pending.insert(
                    id.to_owned(),
                    block["input"]["query"].as_str().unwrap_or("").to_owned(),
                );
            }
        } else if block["type"] == "web_search_tool_result"
            && let Some(id) = block["tool_use_id"].as_str()
        {
            pending.remove(id);
        }
    }
    pending
}

struct AnthropicToolBlock {
    output: usize,
    block: Value,
    fragments: String,
}

pub struct ResponseStream {
    native: Option<crate::provider_responses::NativeResponsesStream>,
    protocol: ProviderProtocol,
    custom: BTreeMap<String, crate::provider_request::ToolIdentity>,
    model: String,
    id: String,
    buffer: Vec<u8>,
    limit: usize,
    retained: usize,
    seq: u64,
    started: bool,
    finished: bool,
    terminal: bool,
    incomplete: bool,
    output: Vec<Value>,
    blocks: BTreeMap<usize, usize>,
    chat_calls: BTreeMap<usize, Value>,
    anthropic_tools: BTreeMap<usize, AnthropicToolBlock>,
    pending_anthropic_searches: BTreeMap<String, String>,
    anthropic_tool_error: Option<ByokError>,
    anthropic_paused: bool,
    anthropic_waiting_for_client: bool,
    searches: BTreeMap<String, usize>,
    text: Option<usize>,
    reasoning: Option<usize>,
    usage: Value,
    raw_usage: Value,
}
impl ResponseStream {
    pub fn new(
        protocol: ProviderProtocol,
        model: String,
        custom: BTreeMap<String, crate::provider_request::ToolIdentity>,
        limit: usize,
    ) -> Self {
        Self {
            native: (protocol == ProviderProtocol::Responses).then(|| {
                crate::provider_responses::NativeResponsesStream::new(custom.clone(), limit)
            }),
            protocol,
            custom,
            model,
            id: format!("resp_bridge_{}", uuid::Uuid::new_v4().simple()),
            buffer: Vec::new(),
            limit,
            retained: 0,
            seq: 0,
            started: false,
            finished: false,
            terminal: false,
            incomplete: false,
            output: Vec::new(),
            blocks: BTreeMap::new(),
            chat_calls: BTreeMap::new(),
            anthropic_tools: BTreeMap::new(),
            pending_anthropic_searches: BTreeMap::new(),
            anthropic_tool_error: None,
            anthropic_paused: false,
            anthropic_waiting_for_client: false,
            searches: BTreeMap::new(),
            text: None,
            reasoning: None,
            usage: Value::Null,
            raw_usage: json!({}),
        }
    }
    pub fn with_pending_anthropic_searches(mut self, searches: BTreeMap<String, String>) -> Self {
        self.pending_anthropic_searches = searches;
        self
    }
    fn response(&self, status: &str) -> Value {
        // Desktop requires numeric input/output/total when usage is present.
        // Optional counters remain absent, and partial usage stays unknown.
        let usage = if self.usage["input_tokens"].as_i64().is_some()
            && self.usage["output_tokens"].as_i64().is_some()
            && self.usage["total_tokens"].as_i64().is_some()
        {
            self.usage.clone()
        } else {
            Value::Null
        };
        json!({"id":self.id,"object":"response","model":self.model,"status":status,"output":self.output,"usage":usage,"error":null,"incomplete_details":if self.incomplete{json!({"reason":"max_output_tokens"})}else{Value::Null}})
    }
    fn emit(&mut self, mut event: Value, out: &mut Vec<Vec<u8>>) {
        event["sequence_number"] = json!(self.seq);
        self.seq += 1;
        out.push(
            format!(
                "event: {}\ndata: {}\n\n",
                event["type"].as_str().unwrap_or("error"),
                event
            )
            .into_bytes(),
        );
    }
    fn start(&mut self, out: &mut Vec<Vec<u8>>) {
        if !self.started {
            self.started = true;
            self.emit(
                json!({"type":"response.created","response":self.response("in_progress")}),
                out,
            );
        }
    }
    fn add(&mut self, item: Value, out: &mut Vec<Vec<u8>>) -> usize {
        let index = self.output.len();
        self.output.push(item.clone());
        self.emit(
            json!({"type":"response.output_item.added","output_index":index,"item":item}),
            out,
        );
        index
    }
    fn message(&mut self, out: &mut Vec<Vec<u8>>) -> usize {
        if let Some(i) = self.text {
            return i;
        }
        let i=self.add(json!({"type":"message","id":format!("msg_{}_{}",self.id,self.output.len()),"status":"in_progress","role":"assistant","content":[]}),out);
        self.output[i]["content"] = json!([{"type":"output_text","text":"","annotations":[]}]);
        self.emit(json!({"type":"response.content_part.added","output_index":i,"item_id":self.output[i]["id"],"content_index":0,"part":self.output[i]["content"][0]}),out);
        self.text = Some(i);
        i
    }
    fn text_delta(&mut self, text: &str, out: &mut Vec<Vec<u8>>) {
        let i = self.message(out);
        let mut full = self.output[i]["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .to_owned();
        full.push_str(text);
        self.output[i]["content"][0]["text"] = json!(full);
        self.emit(json!({"type":"response.output_text.delta","output_index":i,"item_id":self.output[i]["id"],"content_index":0,"delta":text}),out);
    }
    fn reasoning_delta(&mut self, text: &str, out: &mut Vec<Vec<u8>>) -> usize {
        let i = if let Some(i) = self.reasoning {
            i
        } else {
            let i=self.add(json!({"type":"reasoning","id":format!("rs_{}_{}",self.id,self.output.len()),"summary":[{"type":"summary_text","text":""}]}),out);
            self.reasoning = Some(i);
            i
        };
        let mut full = self.output[i]["summary"][0]["text"]
            .as_str()
            .unwrap_or("")
            .to_owned();
        full.push_str(text);
        self.output[i]["summary"][0]["text"] = json!(full);
        self.emit(json!({"type":"response.reasoning_summary_text.delta","output_index":i,"item_id":self.output[i]["id"],"summary_index":0,"delta":text}),out);
        i
    }
    fn tool(&mut self, id: &str, name: &str, args: &str, out: &mut Vec<Vec<u8>>) -> usize {
        self.text = None;
        self.reasoning = None;
        let identity = self.custom.get(name);
        let custom = identity.is_some_and(|identity| identity.custom);
        let mut item = json!({"type":if custom{"custom_tool_call"}else{"function_call"},"id":format!("fc_{}_{}",self.id,self.output.len()),"call_id":id,"name":identity.map_or(name, |identity|identity.name.as_str()),"arguments":args,"status":"in_progress"});
        if let Some(namespace) = identity.and_then(|identity| identity.namespace.as_ref()) {
            item["namespace"] = json!(namespace);
        }
        if identity.is_some_and(|identity| identity.search) {
            item["type"] = json!("tool_search_call");
            item["execution"] = json!("client");
            item.as_object_mut().unwrap().remove("name");
        }
        if custom {
            // The native CustomToolCall schema requires input even in added events.
            item.as_object_mut().unwrap().remove("arguments");
            item["input"] = json!("");
            let index = self.add(item, out);
            self.output[index].as_object_mut().unwrap().remove("input");
            self.output[index]["arguments"] = json!(args);
            index
        } else {
            self.add(item, out)
        }
    }
    fn tool_delta(&mut self, index: usize, delta: &str, out: &mut Vec<Vec<u8>>) {
        let mut args = self.output[index]["arguments"]
            .as_str()
            .unwrap_or("")
            .to_owned();
        args.push_str(delta);
        self.output[index]["arguments"] = json!(args);
        if self.output[index]["type"] == "function_call" {
            self.emit(json!({"type":"response.function_call_arguments.delta","output_index":index,"item_id":self.output[index]["id"],"delta":delta}),out);
        }
    }
    fn anthropic_event(&mut self, event: &Value, out: &mut Vec<Vec<u8>>) -> Result<()> {
        match event["type"].as_str() {
            Some("message_start") => {
                if let Some(usage) = event["message"].get("usage") {
                    self.normalized_usage(usage);
                }
            }
            Some("content_block_start") => {
                let source = anthropic_block_index(event)?;
                self.anthropic_start_block(source, &event["content_block"], out)?;
            }
            Some("content_block_delta") => {
                let source = anthropic_block_index(event)?;
                self.anthropic_delta(source, &event["delta"], out)?;
            }
            Some("content_block_stop") => {
                self.anthropic_close_tool(anthropic_block_index(event)?, out);
            }
            Some("message_delta") => {
                if let Some(usage) = event.get("usage") {
                    self.normalized_usage(usage);
                }
                self.incomplete |= event["delta"]["stop_reason"] == "max_tokens";
                self.anthropic_paused |= event["delta"]["stop_reason"] == "pause_turn";
                self.anthropic_waiting_for_client |= event["delta"]["stop_reason"] == "tool_use";
            }
            Some("message_stop") => {
                // Some relays omit the individual block stops. The message
                // itself still needs a provider terminal event and valid input.
                let remaining: Vec<_> = self.anthropic_tools.keys().copied().collect();
                for source in remaining {
                    self.anthropic_close_tool(source, out);
                }
                if self.anthropic_paused {
                    return Err(ByokError::UnsupportedShape(
                        "Anthropic paused before completing the server-tool turn",
                    ));
                }
                if self.incomplete
                    && self.output.iter().any(|item| {
                        matches!(
                            item["type"].as_str(),
                            Some("function_call" | "custom_tool_call" | "tool_search_call")
                        )
                    })
                {
                    return Err(ByokError::UnsupportedShape(
                        "Anthropic reached the output limit before completing the tool turn",
                    ));
                }
                if let Some(error) = self.anthropic_tool_error.take() {
                    return Err(error);
                }
                if !self.anthropic_waiting_for_client
                    && !self.incomplete
                    && self.output.iter().any(|item| {
                        item["type"] == "web_search_call" && item["status"] == "in_progress"
                    })
                {
                    return Err(ByokError::UnsupportedShape(
                        "Anthropic ended the turn before returning its web search result",
                    ));
                }
                self.finished = true;
                self.complete(out)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn anthropic_start_block(
        &mut self,
        source: usize,
        block: &Value,
        out: &mut Vec<Vec<u8>>,
    ) -> Result<()> {
        if self.blocks.contains_key(&source) {
            return Err(ByokError::UnsupportedShape(
                "Anthropic repeated a content block index",
            ));
        }
        let index = match block["type"].as_str() {
            Some("text") => {
                self.text = None;
                let index = self.message(out);
                if let Some(text) = block["text"].as_str().filter(|text| !text.is_empty()) {
                    self.text_delta(text, out);
                }
                index
            }
            Some("thinking" | "redacted_thinking") => {
                self.reasoning = None;
                let index = self.reasoning_delta(block["thinking"].as_str().unwrap_or(""), out);
                self.output[index]["encrypted_content"] =
                    json!(format!("bridge-anthropic:{block}"));
                index
            }
            Some("tool_use" | "server_tool_use") => {
                let id = block["id"].as_str().filter(|id| !id.is_empty()).ok_or(
                    ByokError::UnsupportedShape("Anthropic tool start is missing its call ID"),
                )?;
                let name = block["name"]
                    .as_str()
                    .filter(|name| !name.is_empty())
                    .ok_or(ByokError::UnsupportedShape(
                        "Anthropic tool start is missing its name",
                    ))?;
                let index = if block["type"] == "tool_use" {
                    self.tool(id, name, "", out)
                } else if name == "web_search" {
                    if self.searches.contains_key(id)
                        || self.pending_anthropic_searches.contains_key(id)
                    {
                        return Err(ByokError::UnsupportedShape(
                            "Anthropic repeated a web search call ID",
                        ));
                    }
                    let query = block["input"]["query"].as_str().unwrap_or("");
                    let i = self.add(json!({"type":"web_search_call","id":id,"status":"in_progress","action":{"type":"search","query":query}}), out);
                    self.searches.insert(id.to_owned(), i);
                    i
                } else {
                    return Err(ByokError::UnsupportedShape(
                        "Anthropic returned a server tool other than the enabled web search",
                    ));
                };
                self.anthropic_tools.insert(
                    source,
                    AnthropicToolBlock {
                        output: index,
                        block: block.clone(),
                        fragments: String::new(),
                    },
                );
                index
            }
            Some("web_search_tool_result") => self.anthropic_search_result(block, out)?,
            _ => {
                return Err(ByokError::UnsupportedShape(
                    "Anthropic returned an unsupported content block",
                ));
            }
        };
        self.blocks.insert(source, index);
        Ok(())
    }

    fn anthropic_search_result(&mut self, block: &Value, out: &mut Vec<Vec<u8>>) -> Result<usize> {
        let id = match block.get("tool_use_id") {
            Some(Value::String(id)) if !id.is_empty() => id.clone(),
            None | Some(Value::Null | Value::String(_)) => {
                // Some Messages relays omit the result's ID. Use an existing
                // provider ID only when one search is awaiting its result.
                let mut awaiting = self
                    .searches
                    .iter()
                    .filter_map(|(id, &index)| {
                        (self.output[index]["status"] == "in_progress").then_some(id)
                    })
                    .chain(self.pending_anthropic_searches.keys());
                let id = awaiting.next().ok_or(ByokError::UnsupportedShape(
                    "Anthropic web search result has no call ID and no search is awaiting a result",
                ))?;
                if awaiting.next().is_some() {
                    return Err(ByokError::UnsupportedShape(
                        "Anthropic web search result has no call ID and multiple searches are awaiting results",
                    ));
                }
                id.clone()
            }
            _ => {
                return Err(ByokError::UnsupportedShape(
                    "Anthropic web search result has an invalid call ID",
                ));
            }
        };
        let status = if block["content"].is_array() {
            "completed"
        } else if block["content"]["type"] == "web_search_tool_result_error" {
            "failed"
        } else {
            return Err(ByokError::UnsupportedShape(
                "Anthropic web search result content is malformed",
            ));
        };
        let (index, mut blocks) = if let Some(&index) = self.searches.get(&id) {
            if let Some(source) = self
                .anthropic_tools
                .iter()
                .find_map(|(source, tool)| (tool.output == index).then_some(*source))
            {
                self.anthropic_close_tool(source, out);
            }
            let blocks = self.output[index]["encrypted_content"]
                .as_str()
                .and_then(|raw| raw.strip_prefix("bridge-anthropic-web:"))
                .and_then(|raw| serde_json::from_str::<Vec<Value>>(raw).ok())
                .ok_or(ByokError::UnsupportedShape(
                    "Anthropic web search result arrived before valid search input",
                ))?;
            (index, blocks)
        } else if let Some(query) = self.pending_anthropic_searches.remove(&id) {
            // A server search can finish after Codex supplies a client tool
            // result. Use a new sidecar ID so the prior search start is kept.
            let item_id = format!("ws_{}_{}", self.id, self.output.len());
            let index = self.add(json!({"type":"web_search_call","id":item_id,"status":"in_progress","action":{"type":"search","query":query}}), out);
            (index, Vec::new())
        } else {
            return Err(ByokError::UnsupportedShape(
                "Anthropic web search result does not match a current or pending search call",
            ));
        };
        let mut result = block.clone();
        result["tool_use_id"] = json!(id);
        blocks.push(result);
        self.output[index]["encrypted_content"] =
            json!(format!("bridge-anthropic-web:{}", Value::Array(blocks)));
        self.output[index]["status"] = json!(status);
        Ok(index)
    }

    fn anthropic_delta(
        &mut self,
        source: usize,
        delta: &Value,
        out: &mut Vec<Vec<u8>>,
    ) -> Result<()> {
        let index = *self.blocks.get(&source).ok_or(ByokError::UnsupportedShape(
            "Anthropic sent a delta before its content block",
        ))?;
        match delta["type"].as_str() {
            Some("input_json_delta") => {
                let fragment =
                    delta["partial_json"]
                        .as_str()
                        .ok_or(ByokError::UnsupportedShape(
                            "Anthropic tool input delta is missing its JSON fragment",
                        ))?;
                let tool =
                    self.anthropic_tools
                        .get_mut(&source)
                        .ok_or(ByokError::UnsupportedShape(
                            "Anthropic sent tool arguments outside an open tool call",
                        ))?;
                tool.fragments.push_str(fragment);
            }
            Some("text_delta") if self.output[index]["type"] == "message" => {
                self.text = Some(index);
                self.text_delta(
                    delta["text"].as_str().ok_or(ByokError::UnsupportedShape(
                        "Anthropic text delta is missing text",
                    ))?,
                    out,
                );
            }
            Some("thinking_delta") if self.output[index]["type"] == "reasoning" => {
                self.reasoning = Some(index);
                self.reasoning_delta(
                    delta["thinking"]
                        .as_str()
                        .ok_or(ByokError::UnsupportedShape(
                            "Anthropic thinking delta is missing text",
                        ))?,
                    out,
                );
            }
            Some("citations_delta") => {
                let citation = &delta["citation"];
                if let Some(url) = citation["url"].as_str() {
                    let text = self.output[index]["content"][0]["text"]
                        .as_str()
                        .unwrap_or("");
                    let (start, end) = citation["cited_text"]
                        .as_str()
                        .filter(|value| !value.is_empty())
                        .and_then(|value| {
                            text.rfind(value).map(|offset| {
                                (
                                    text[..offset].chars().count(),
                                    text[..offset + value.len()].chars().count(),
                                )
                            })
                        })
                        .unwrap_or((0, text.chars().count()));
                    let annotations = self.output[index]["content"][0]["annotations"]
                        .as_array_mut()
                        .ok_or(ByokError::UnsupportedShape(
                            "Anthropic sent a citation outside a text block",
                        ))?;
                    annotations.push(json!({"type":"url_citation","url":url,"title":citation["title"].as_str().unwrap_or(""),"start_index":start,"end_index":end}));
                }
            }
            Some("signature_delta") if self.output[index]["type"] == "reasoning" => {
                let full = self.output[index]["summary"][0]["text"]
                    .as_str()
                    .unwrap_or("");
                let chunk = delta["signature"]
                    .as_str()
                    .ok_or(ByokError::UnsupportedShape(
                        "Anthropic thinking signature delta is missing its fragment",
                    ))?;
                let previous = self.output[index]["encrypted_content"]
                    .as_str()
                    .and_then(|value| value.strip_prefix("bridge-anthropic:"))
                    .and_then(|value| serde_json::from_str::<Value>(value).ok())
                    .and_then(|value| value["signature"].as_str().map(str::to_owned))
                    .unwrap_or_default();
                self.output[index]["encrypted_content"] = json!(format!(
                    "bridge-anthropic:{}",
                    json!({"type":"thinking","thinking":full,"signature":format!("{previous}{chunk}")})
                ));
            }
            Some("text_delta" | "thinking_delta" | "signature_delta") => {
                return Err(ByokError::UnsupportedShape(
                    "Anthropic delta does not match its content block",
                ));
            }
            _ => {}
        }
        Ok(())
    }

    fn anthropic_close_tool(&mut self, source: usize, out: &mut Vec<Vec<u8>>) {
        let Some(mut tool) = self.anthropic_tools.remove(&source) else {
            return;
        };
        let input = if tool.fragments.trim().is_empty() {
            // An empty input_json_delta can open the stream. A compatible
            // relay may already carry the complete object in the start block.
            Some(
                tool.block
                    .get("input")
                    .filter(|value| !value.is_null())
                    .cloned()
                    .unwrap_or_else(|| json!({})),
            )
        } else {
            serde_json::from_str::<Value>(&tool.fragments).ok()
        };
        let Some(input) = input.filter(Value::is_object) else {
            self.anthropic_tool_error = Some(ByokError::UnsupportedShape(
                "Anthropic returned incomplete or invalid JSON tool arguments",
            ));
            return;
        };
        if tool.block["type"] == "server_tool_use" {
            if let Some(query) = input["query"].as_str() {
                self.output[tool.output]["action"]["query"] = json!(query);
            }
            tool.block["input"] = input;
            self.output[tool.output]["encrypted_content"] =
                json!(format!("bridge-anthropic-web:{}", json!([tool.block])));
        } else {
            self.tool_delta(tool.output, &input.to_string(), out);
        }
    }

    fn normalized_usage(&mut self, raw: &Value) {
        // Anthropic input excludes cached tokens. Merge partial provider frames
        // before normalization so a later input-only update cannot drop cache.
        fn merge(target: &mut Value, incoming: &Value) {
            if let Some(fields) = incoming.as_object() {
                if !target.is_object() {
                    *target = json!({});
                }
                for (key, value) in fields {
                    merge(&mut target[key], value);
                }
            } else if !incoming.is_null() {
                *target = incoming.clone();
            }
        }
        merge(&mut self.raw_usage, raw);
        let c = crate::byok_pricing::counters(&self.raw_usage, self.protocol);
        // Streaming usage frames may be partial; only fields reported by the provider replace prior values.
        if self.usage.is_null() {
            self.usage = json!({});
        }
        if let Some(v) = c.input {
            self.usage["input_tokens"] = json!(v);
        }
        if let Some(v) = c.output {
            self.usage["output_tokens"] = json!(v);
        }
        if let Some(v) = c.cached_input {
            self.usage["input_tokens_details"]["cached_tokens"] = json!(v);
        }
        if let Some(v) = c.reasoning {
            self.usage["output_tokens_details"]["reasoning_tokens"] = json!(v);
        }
        if let Some(v) = c.cache_creation {
            self.usage["cache_creation_input_tokens"] = json!(v);
        }
        if let Some(v) = c.cache_creation_5m {
            self.usage["cache_creation"]["ephemeral_5m_input_tokens"] = json!(v);
        }
        if let Some(v) = c.cache_creation_1h {
            self.usage["cache_creation"]["ephemeral_1h_input_tokens"] = json!(v);
        }
        if let (Some(input), Some(output)) = (c.input, c.output)
            && let Some(total) = input.checked_add(output)
        {
            self.usage["total_tokens"] = json!(total);
        }
    }
    fn complete(&mut self, out: &mut Vec<Vec<u8>>) -> Result<()> {
        if self.terminal {
            return Ok(());
        }
        if !self.finished
            || self
                .chat_calls
                .keys()
                .any(|key| !self.blocks.contains_key(key))
        {
            if self.protocol == ProviderProtocol::AnthropicMessages {
                return Err(ByokError::UnsupportedShape(
                    "Anthropic stream ended before message_stop",
                ));
            }
            return Err(ByokError::UnsupportedProtocol);
        }
        self.start(out);
        for i in 0..self.output.len() {
            if matches!(
                self.output[i]["type"].as_str(),
                Some("function_call" | "tool_search_call")
            ) && self.output[i]["arguments"].as_str() == Some("")
            {
                self.output[i]["arguments"] = json!("{}");
            }
            match self.output[i]["type"].as_str().unwrap_or(""){
                "message"=>{
                    self.emit(json!({"type":"response.output_text.done","output_index":i,"item_id":self.output[i]["id"],"content_index":0,"text":self.output[i]["content"][0]["text"]}),out);
                    self.emit(json!({"type":"response.content_part.done","output_index":i,"item_id":self.output[i]["id"],"content_index":0,"part":self.output[i]["content"][0]}),out);
                }
                "custom_tool_call"=>{
                    let args:Value=serde_json::from_str(self.output[i]["arguments"].as_str().unwrap_or("")).map_err(|_|ByokError::UnsupportedShape("provider returned invalid JSON arguments for a custom tool"))?;
                    let input=args["input"].as_str().ok_or(ByokError::UnsupportedShape("provider custom tool arguments violate the declared schema: a string input is required"))?.to_owned();
                    self.output[i].as_object_mut().unwrap().remove("arguments");self.output[i]["input"]=json!(input);
                    self.emit(json!({"type":"response.custom_tool_call_input.delta","output_index":i,"item_id":self.output[i]["id"],"delta":input}),out);
                    self.emit(json!({"type":"response.custom_tool_call_input.done","output_index":i,"item_id":self.output[i]["id"],"input":input}),out);
                }
                "tool_search_call"=>{
                    self.output[i]["arguments"] = serde_json::from_str(self.output[i]["arguments"].as_str().unwrap_or("{}")).map_err(|_|ByokError::UnsupportedProtocol)?;
                },
                "function_call"=>self.emit(json!({"type":"response.function_call_arguments.done","output_index":i,"item_id":self.output[i]["id"],"arguments":self.output[i]["arguments"]}),out),
                _=>{},
            }
            if self.protocol != ProviderProtocol::AnthropicMessages
                || self.output[i]["type"] != "web_search_call"
            {
                self.output[i]["status"] = json!("completed");
            }
            self.emit(
                json!({"type":"response.output_item.done","output_index":i,"item":self.output[i]}),
                out,
            );
        }
        self.terminal = true;
        self.emit(json!({"type":if self.incomplete{"response.incomplete"}else{"response.completed"},"response":self.response(if self.incomplete{"incomplete"}else{"completed"})}),out);
        Ok(())
    }
    fn gemini_grounding(
        &mut self,
        metadata: &Value,
        text_parts: &BTreeMap<usize, (usize, usize, &str)>,
        out: &mut Vec<Vec<u8>>,
    ) {
        let chunks = metadata["groundingChunks"].as_array();
        let web_sources = chunks.into_iter().flatten().filter_map(|chunk| {
            let web = &chunk["web"];
            Some(json!({"type":"url","url":web["uri"].as_str()?,"title":web["title"].as_str().unwrap_or("")}))
        }).collect::<Vec<_>>();
        let add_sources = |item: &mut Value| {
            if !web_sources.is_empty() {
                let sources = item["action"]["sources"].as_array_mut().unwrap();
                for source in &web_sources {
                    if !sources.contains(source) {
                        sources.push(source.clone());
                    }
                }
            }
        };
        for query in metadata["webSearchQueries"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            let index = match self.searches.get(query) {
                Some(&index) => index,
                None => {
                    let index = self.add(json!({
                        "type":"web_search_call","id":format!("ws_{}_{}",self.id,self.output.len()),
                        "status":"completed","action":{"type":"search","query":query,"sources":[]}
                    }),out);
                    self.searches.insert(query.to_owned(), index);
                    index
                }
            };
            add_sources(&mut self.output[index]);
        }
        for support in metadata["groundingSupports"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let segment = &support["segment"];
            let local_range = || {
                let part = usize::try_from(segment["partIndex"].as_u64().unwrap_or(0)).ok()?;
                let (index, base, text) = *text_parts.get(&part)?;
                let start = usize::try_from(segment["startIndex"].as_u64().unwrap_or(0)).ok()?;
                let end = usize::try_from(segment["endIndex"].as_u64()?).ok()?;
                let cited = text.get(start..end)?;
                if cited.is_empty() || segment["text"].as_str().is_some_and(|v| v != cited) {
                    return None;
                }
                Some((index, base + start, base + end))
            };
            // Some streams send grounding after the text frame. In that case
            // use the cited text only if it identifies a unique visible span.
            let delayed_range = || {
                let cited = segment["text"].as_str().filter(|text| !text.is_empty())?;
                let mut spans = self
                    .output
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| item["type"] == "message")
                    .filter_map(|(index, item)| Some((index, item["content"][0]["text"].as_str()?)))
                    .flat_map(|(index, text)| {
                        text.match_indices(cited)
                            .map(move |(start, _)| (index, start, start + cited.len()))
                    });
                let found = spans.next()?;
                spans.next().is_none().then_some(found)
            };
            let Some((index, start, end)) = local_range().or_else(delayed_range) else {
                continue;
            };
            let item = &mut self.output[index];
            let text = item["content"][0]["text"].as_str().unwrap();
            let (start, end) = (text[..start].chars().count(), text[..end].chars().count());
            let item_id = item["id"].clone();
            let mut added = Vec::new();
            let annotations = item["content"][0]["annotations"].as_array_mut().unwrap();
            for chunk in support["groundingChunkIndices"]
                .as_array()
                .into_iter()
                .flatten()
            {
                let Some(web) = chunk
                    .as_u64()
                    .and_then(|i| usize::try_from(i).ok())
                    .and_then(|i| chunks?.get(i))
                    .map(|chunk| &chunk["web"])
                else {
                    continue;
                };
                if let Some(url) = web["uri"].as_str() {
                    let annotation = json!({"type":"url_citation","url":url,"title":web["title"].as_str().unwrap_or(""),"start_index":start,"end_index":end});
                    if !annotations.contains(&annotation) {
                        added.push((annotations.len(), annotation.clone()));
                        annotations.push(annotation);
                    }
                }
            }
            for (annotation_index, annotation) in added {
                self.emit(json!({"type":"response.output_text.annotation.added","output_index":index,"item_id":item_id,"content_index":0,"annotation_index":annotation_index,"annotation":annotation}),out);
            }
        }
    }
    fn observe(&mut self, data: &str, out: &mut Vec<Vec<u8>>) -> Result<()> {
        if data == "[DONE]" {
            return self.complete(out);
        }
        if self.terminal {
            return Ok(());
        }
        let v: Value = serde_json::from_str(data).map_err(|_| {
            if self.protocol == ProviderProtocol::AnthropicMessages {
                ByokError::UnsupportedShape("Anthropic returned a malformed SSE data frame")
            } else {
                ByokError::UnsupportedProtocol
            }
        })?;
        if v.get("error").is_some_and(|error| !error.is_null()) || v["type"] == "error" {
            if self.protocol == ProviderProtocol::AnthropicMessages {
                return Err(ByokError::UnsupportedShape(
                    match v["error"]["type"].as_str() {
                        Some("overloaded_error") => "Anthropic reported overload during streaming",
                        Some("rate_limit_error") => {
                            "Anthropic reported a rate limit during streaming"
                        }
                        _ => "Anthropic reported a provider error during streaming",
                    },
                ));
            }
            return Err(ByokError::UnsupportedProtocol);
        }
        // A complete Gemini function part is available before any native item
        // is emitted. Reject invalid raw-input wrappers before their signed call
        // could enter Desktop history or the private continuation sidecar.
        if self.protocol == ProviderProtocol::GeminiGenerateContent {
            for part in v["candidates"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|c| c["content"]["parts"].as_array().into_iter().flatten())
            {
                let call = &part["functionCall"];
                if call["name"]
                    .as_str()
                    .and_then(|name| self.custom.get(name))
                    .is_some_and(|kind| kind.custom)
                    && !call["args"]["input"].is_string()
                {
                    return Err(ByokError::UnsupportedShape(
                        "provider custom tool arguments violate the declared schema: a string input is required",
                    ));
                }
            }
        }
        self.start(out);
        match self.protocol {
            ProviderProtocol::AnthropicMessages => self.anthropic_event(&v, out)?,
            ProviderProtocol::Responses => {
                unreachable!("native Responses decoder owns this protocol")
            }
            ProviderProtocol::ChatCompletions => {
                if let Some(u) = v.get("usage").filter(|u| !u.is_null()) {
                    self.normalized_usage(u);
                }
                if let Some(tier) = v["service_tier"].as_str() {
                    self.usage["service_tier"] = json!(tier);
                }
                for choice in v["choices"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|c| c["index"].as_u64().unwrap_or(0) == 0)
                {
                    let delta = &choice["delta"];
                    if let Some(text) = delta["content"].as_str() {
                        self.text_delta(text, out);
                    }
                    if let Some(text) = delta["reasoning_content"].as_str() {
                        let i = self.reasoning_delta(text, out);
                        let full = self.output[i]["summary"][0]["text"].clone();
                        self.output[i]["encrypted_content"] = json!(format!("bridge-chat:{full}"));
                    }
                    for call in delta["tool_calls"].as_array().into_iter().flatten() {
                        let source = call["index"]
                            .as_u64()
                            .ok_or(ByokError::UnsupportedProtocol)?
                            as usize;
                        let pending = self
                            .chat_calls
                            .entry(source)
                            .or_insert_with(|| json!({"id":"","name":"","args":""}));
                        for (source, target) in [
                            (call["id"].as_str(), "id"),
                            (call["function"]["name"].as_str(), "name"),
                            (call["function"]["arguments"].as_str(), "args"),
                        ] {
                            if let Some(fragment) = source {
                                let mut full = pending[target].as_str().unwrap_or("").to_owned();
                                full.push_str(fragment);
                                pending[target] = json!(full);
                            }
                        }
                    }
                    if let Some(reason) = choice["finish_reason"].as_str() {
                        if !matches!(reason, "stop" | "tool_calls" | "length") {
                            return Err(ByokError::UnsupportedProtocol);
                        }
                        // Metadata can be split across frames too. Never expose
                        // a partially decoded namespace/custom identity to Codex.
                        for (source, pending) in self.chat_calls.clone() {
                            if self.blocks.contains_key(&source) {
                                continue;
                            }
                            let id = pending["id"].as_str().filter(|v| !v.is_empty()).ok_or(
                                ByokError::UnsupportedShape("streamed tool call has no id"),
                            )?;
                            let name = pending["name"].as_str().filter(|v| !v.is_empty()).ok_or(
                                ByokError::UnsupportedShape("streamed tool call has no name"),
                            )?;
                            let index = self.tool(id, name, "", out);
                            self.blocks.insert(source, index);
                            self.tool_delta(index, pending["args"].as_str().unwrap_or(""), out);
                        }
                        self.finished = true;
                        self.incomplete |= reason == "length";
                    }
                }
            }
            ProviderProtocol::GeminiGenerateContent => {
                if let Some(u) = v.get("usageMetadata").or_else(|| v.get("usage")) {
                    self.normalized_usage(u);
                }
                for candidate in v["candidates"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|c| c["index"].as_u64().unwrap_or(0) == 0)
                {
                    let mut text_parts = BTreeMap::new();
                    for (part_index, part) in candidate["content"]["parts"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .enumerate()
                    {
                        // Keep visible text on its original side of server/client
                        // invocations. Reusing an earlier message reorders replay.
                        if part.get("functionCall").is_some()
                            || part.get("toolCall").is_some()
                            || part.get("toolResponse").is_some()
                        {
                            self.text = None;
                            self.reasoning = None;
                        }
                        if let Some(text) = part["text"].as_str() {
                            let previous_text = self
                                .text
                                .and_then(|i| self.output[i]["content"][0]["text"].as_str())
                                .unwrap_or("")
                                .to_owned();
                            let i = if part["thought"] == true {
                                self.reasoning_delta(text, out)
                            } else {
                                self.text_delta(text, out);
                                let index = self.text.unwrap();
                                text_parts.insert(part_index, (index, previous_text.len(), text));
                                index
                            };
                            let prefix = if part["thought"] == true {
                                "bridge-gemini:"
                            } else {
                                "bridge-gemini-parts:"
                            };
                            if part["thought"] == true {
                                // Each signed thought part is replayed intact; visible summaries remain portable.
                                if part.get("thoughtSignature").is_some() {
                                    self.add(json!({"type":"reasoning","id":format!("rs_{}_{}",self.id,self.output.len()),"summary":[],"encrypted_content":format!("{prefix}{part}")}),out);
                                }
                            } else {
                                let retained = self.output[i]["encrypted_content"]
                                    .as_str()
                                    .and_then(|s| s.strip_prefix(prefix));
                                if retained.is_some() || part.get("thoughtSignature").is_some() {
                                    let mut parts: Vec<Value> = retained
                                        .and_then(|s| serde_json::from_str(s).ok())
                                        .unwrap_or_else(|| {
                                            if previous_text.is_empty() {
                                                vec![]
                                            } else {
                                                vec![json!({"text":previous_text})]
                                            }
                                        });
                                    parts.push(part.clone());
                                    self.output[i]["encrypted_content"] =
                                        json!(format!("{prefix}{}", json!(parts)));
                                }
                            }
                        }
                        if let Some(call) = part.get("toolCall") {
                            let queries = call["args"]["queries"]
                                .as_array()
                                .cloned()
                                .or_else(|| {
                                    call["args"]["query"]
                                        .as_str()
                                        .map(|query| vec![json!(query)])
                                })
                                .unwrap_or_default();
                            let index = self.add(json!({
                                "type":"web_search_call","id":format!("ws_{}_{}",self.id,self.output.len()),
                                "status":"completed","action":{"type":"search","queries":queries,"sources":[]},
                                "encrypted_content":format!("bridge-gemini-web:{}",json!([part]))
                            }),out);
                            for query in queries.iter().filter_map(Value::as_str) {
                                self.searches.insert(query.to_owned(), index);
                            }
                        }
                        if part.get("toolResponse").is_some() {
                            // A result is a signed continuation part of the
                            // server call, not another search action in Codex.
                            self.add(json!({
                                "type":"reasoning","id":format!("rs_{}_{}",self.id,self.output.len()),
                                "summary":[],"encrypted_content":format!("bridge-gemini:{part}")
                            }),out);
                        }
                        if part.get("text").is_none()
                            && part.get("functionCall").is_none()
                            && part.get("toolCall").is_none()
                            && part.get("toolResponse").is_none()
                        {
                            if part.get("thoughtSignature").is_some() {
                                self.add(json!({"type":"reasoning","id":format!("rs_{}_{}",self.id,self.output.len()),"summary":[],"encrypted_content":format!("bridge-gemini:{part}")}),out);
                            } else {
                                return Err(ByokError::UnsupportedShape(
                                    "Gemini returned an unsupported content part",
                                ));
                            }
                        }
                        if let Some(call) = part.get("functionCall") {
                            let id = call["id"].as_str().map(str::to_owned).unwrap_or_else(|| {
                                format!("call_{}_{}", self.id, self.output.len())
                            });
                            let name = call["name"]
                                .as_str()
                                .ok_or(ByokError::UnsupportedProtocol)?;
                            if part.get("thoughtSignature").is_some() {
                                let mut signed = part.clone();
                                signed["functionCall"]["id"] = json!(id);
                                self.add(json!({"type":"reasoning","id":format!("rs_{}_{}",self.id,self.output.len()),"summary":[],"encrypted_content":format!("bridge-gemini:{signed}")}),out);
                            }
                            let index = self.tool(&id, name, "", out);
                            let args = call.get("args").cloned().unwrap_or_else(|| json!({}));
                            if !args.is_object() {
                                return Err(ByokError::UnsupportedShape(
                                    "Gemini function arguments must be an object",
                                ));
                            }
                            self.tool_delta(index, &args.to_string(), out);
                        }
                    }
                    if let Some(metadata) = candidate.get("groundingMetadata") {
                        self.gemini_grounding(metadata, &text_parts, out);
                    }
                    if let Some(reason) = candidate["finishReason"].as_str() {
                        if !matches!(reason, "STOP" | "MAX_TOKENS") {
                            return Err(ByokError::UnsupportedProtocol);
                        }
                        self.finished = true;
                        self.incomplete |= reason == "MAX_TOKENS";
                    }
                }
            }
            _ => return Err(ByokError::UnsupportedProtocol),
        }
        Ok(())
    }
    pub fn feed(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>> {
        if let Some(native) = &mut self.native {
            return native.feed(bytes);
        }
        if self.protocol == ProviderProtocol::AnthropicMessages && self.terminal {
            return Ok(Vec::new());
        }
        if self.buffer.len() + bytes.len() > self.limit {
            return Err(ByokError::InvalidModel);
        }
        self.buffer.extend_from_slice(bytes);
        self.retained += bytes.len();
        if self.retained > 16 * 1024 * 1024 {
            return Err(ByokError::InvalidModel);
        }
        let mut out = Vec::new();
        loop {
            let lf = self
                .buffer
                .windows(2)
                .position(|w| w == b"\n\n")
                .map(|i| (i, 2));
            let crlf = self
                .buffer
                .windows(4)
                .position(|w| w == b"\r\n\r\n")
                .map(|i| (i, 4));
            let delimiter = lf.into_iter().chain(crlf).min_by_key(|(index, _)| *index);
            let Some((end, width)) = delimiter else {
                break;
            };
            let event = self.buffer[..end].to_vec();
            self.buffer.drain(..end + width);
            let event = std::str::from_utf8(&event).map_err(|_| ByokError::InvalidModel)?;
            let data = event
                .lines()
                .filter_map(|l| l.strip_prefix("data:").map(str::trim_start))
                .collect::<Vec<_>>()
                .join("\n");
            if !data.is_empty() {
                self.observe(&data, &mut out)?;
                if self.protocol == ProviderProtocol::AnthropicMessages && self.terminal {
                    self.buffer.clear();
                    break;
                }
            }
        }
        Ok(out)
    }
    /// A malformed provider call must fail as a Responses event, never as
    /// a broken HTTP body or a completed native tool invocation.
    pub fn failed(&mut self, error: &ByokError) -> Vec<Vec<u8>> {
        if let Some(native) = &mut self.native {
            return native.failed(error);
        }
        if self.terminal {
            return Vec::new();
        }
        let mut out = Vec::new();
        self.start(&mut out);
        self.terminal = true;
        let message = match error {
            ByokError::UnsupportedShape(message) => *message,
            _ => "Provider stream could not be converted to the selected protocol",
        };
        let mut response = self.response("failed");
        response["output"] = json!([]);
        response["error"] = json!({"code":"bridge_provider_protocol_error","message":message});
        self.emit(
            json!({"type":"response.failed","response":response}),
            &mut out,
        );
        out
    }
    pub fn finish(&mut self) -> Result<Vec<Vec<u8>>> {
        if let Some(native) = &mut self.native {
            return native.finish();
        }
        if !self.buffer.iter().all(u8::is_ascii_whitespace) {
            if self.protocol == ProviderProtocol::AnthropicMessages {
                return Err(ByokError::UnsupportedShape(
                    "Anthropic stream ended inside an SSE data frame",
                ));
            }
            return Err(ByokError::UnsupportedProtocol);
        }
        let mut out = Vec::new();
        self.complete(&mut out)?;
        Ok(out)
    }
}

#[cfg(test)]
mod usage_regressions {
    use super::*;
    fn events(frames: Vec<Vec<u8>>) -> Vec<Value> {
        frames
            .into_iter()
            .map(|frame| {
                let frame = String::from_utf8(frame).unwrap();
                serde_json::from_str(
                    frame
                        .lines()
                        .find_map(|s| s.strip_prefix("data: "))
                        .unwrap(),
                )
                .unwrap()
            })
            .collect()
    }
    #[test]
    fn client_tool_search_discovers_new_namespace_and_roundtrips_native_call() {
        let input = json!({"input":[
            {"type":"tool_search_call","execution":"client","call_id":"discovery-1","arguments":{"query":"new plugin"}},
            {"type":"tool_search_output","execution":"client","call_id":"discovery-1","status":"completed","tools":[{"type":"namespace","name":"new_plugin","tools":[{"type":"function","name":"lookup","parameters":{"type":"object","properties":{"query":{"type":"string"}}}}]}]},
            {"type":"additional_tools","role":"developer","tools":[{"type":"namespace","name":"new_plugin","tools":[{"type":"function","name":"lookup","parameters":{"type":"object","properties":{"query":{"type":"string"}}}}]}]}
        ],"tools":[{"type":"tool_search","execution":"client","parameters":{"type":"object","properties":{"query":{"type":"string"}}}}]});
        let shaped = crate::provider_request::anthropic("synthetic", &input, true).unwrap();
        assert_eq!(shaped["tools"].as_array().unwrap().len(), 2);
        assert_eq!(shaped["messages"][0]["content"][0]["name"], "tool_search");
        assert_eq!(
            shaped["messages"][1]["content"][0]["tool_use_id"],
            "discovery-1"
        );
        let mut stream = ResponseStream::new(
            ProviderProtocol::AnthropicMessages,
            "synthetic".into(),
            crate::provider_request::tool_kinds(&input),
            1024 * 1024,
        );
        let mut frames = Vec::new();
        for frame in [
            json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","name":"tool_search","id":"discovery-2","input":{}}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"query\":\"another plugin\"}"}}),
            json!({"type":"message_stop"}),
        ] {
            stream.observe(&frame.to_string(), &mut frames).unwrap();
        }
        let output = events(frames).pop().unwrap()["response"]["output"][0].clone();
        assert_eq!(output["type"], "tool_search_call");
        assert_eq!(output["execution"], "client");
        assert_eq!(output["arguments"]["query"], "another plugin");
    }
    #[test]
    fn desktop_usage_fields_are_numeric_or_absent_instead_of_null() {
        #[allow(dead_code)]
        #[derive(serde::Deserialize)]
        struct RequiredUsage {
            input_tokens: i64,
            output_tokens: i64,
            total_tokens: i64,
            input_tokens_details: Option<InputDetails>,
            output_tokens_details: Option<OutputDetails>,
        }
        #[allow(dead_code)]
        #[derive(serde::Deserialize)]
        struct InputDetails {
            cached_tokens: i64,
        }
        #[allow(dead_code)]
        #[derive(serde::Deserialize)]
        struct OutputDetails {
            reasoning_tokens: i64,
        }
        let mut stream = ResponseStream::new(
            ProviderProtocol::AnthropicMessages,
            "synthetic".into(),
            BTreeMap::new(),
            1024 * 1024,
        );
        stream.normalized_usage(&json!({"input_tokens":5}));
        assert!(stream.response("in_progress")["usage"].is_null());
        stream.normalized_usage(&json!({"output_tokens":3}));
        let usage = stream.response("completed")["usage"].clone();
        let parsed: RequiredUsage = serde_json::from_value(usage.clone()).unwrap();
        assert_eq!(parsed.total_tokens, 8);
        assert!(parsed.input_tokens_details.is_none());
        assert!(parsed.output_tokens_details.is_none());
        assert!(usage.get("output_tokens_details").is_none());
        stream.normalized_usage(&json!({"cache_read_input_tokens":0}));
        assert_eq!(
            stream.response("completed")["usage"]["input_tokens_details"]["cached_tokens"],
            0
        );
    }
    #[test]
    fn namespaced_and_custom_tools_roundtrip_after_inventory_changes() {
        let input = json!({"input":"hello","tools":[
            {"type":"namespace","name":"new_plugin","tools":[{"type":"function","name":"run","parameters":{"type":"object"}}]},
            {"type":"namespace","name":"other_plugin","tools":[{"type":"custom","name":"run","format":{"type":"text"}}]},
            {"type":"function","name":"run","parameters":{"type":"object"}}
        ]});
        let shaped = crate::provider_request::anthropic("synthetic", &input, true).unwrap();
        let names: Vec<_> = shaped["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            3
        );
        let mut stream = ResponseStream::new(
            ProviderProtocol::AnthropicMessages,
            "synthetic".into(),
            crate::provider_request::tool_kinds(&input),
            1024 * 1024,
        );
        let mut frames = Vec::new();
        for (index, args) in [r#"{"key":"value"}"#, r#"{"input":"custom text"}"#]
            .into_iter()
            .enumerate()
        {
            stream.observe(&json!({"type":"content_block_start","index":index,"content_block":{"type":"tool_use","id":format!("call-{index}"),"name":names[index],"input":{}}}).to_string(),&mut frames).unwrap();
            stream.observe(&json!({"type":"content_block_delta","index":index,"delta":{"type":"input_json_delta","partial_json":args}}).to_string(),&mut frames).unwrap();
        }
        stream
            .observe(r#"{"type":"message_stop"}"#, &mut frames)
            .unwrap();
        let complete = events(frames).pop().unwrap();
        let output = complete["response"]["output"].as_array().unwrap();
        assert_eq!(output[0]["name"], "run");
        assert_eq!(output[0]["namespace"], "new_plugin");
        assert_eq!(output[1]["type"], "custom_tool_call");
        assert_eq!(output[1]["namespace"], "other_plugin");
        assert_eq!(output[1]["input"], "custom text");
        let mut replay = input.clone();
        replay["tools"] = json!([]); // Both plugins were disabled after the turn.
        replay["input"] = json!([output[0],output[1],
            {"type":"function_call_output","call_id":"call-0","output":"done"},
            {"type":"custom_tool_call_output","call_id":"call-1","output":"done"}]);
        let replay = crate::provider_request::anthropic("synthetic", &replay, true).unwrap();
        assert_eq!(replay["messages"][0]["content"][0]["name"], names[0]);
        assert_eq!(replay["messages"][0]["content"][1]["name"], names[1]);
        assert_eq!(replay["messages"][1]["content"][0]["tool_use_id"], "call-0");
        assert_eq!(replay["messages"][1]["content"][1]["tool_use_id"], "call-1");
    }
    #[test]
    fn empty_anthropic_tool_input_finishes_as_valid_json_arguments() {
        let input = json!({"input":"hello","tools":[
            {"type":"function","name":"empty_args","parameters":{"type":"object","properties":{}}},
            {"type":"tool_search","execution":"client","parameters":{"type":"object","properties":{}}}
        ]});
        let names: Vec<_> = crate::provider_request::anthropic("synthetic", &input, true).unwrap()
            ["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap().to_owned())
            .collect();
        let mut stream = ResponseStream::new(
            ProviderProtocol::AnthropicMessages,
            "synthetic".into(),
            crate::provider_request::tool_kinds(&input),
            1024 * 1024,
        );
        let mut frames = Vec::new();
        for (index, name) in names.iter().enumerate() {
            stream.observe(&json!({"type":"content_block_start","index":index,"content_block":{"type":"tool_use","id":format!("empty-{index}"),"name":name,"input":{}}}).to_string(), &mut frames).unwrap();
        }
        stream
            .observe(r#"{"type":"message_stop"}"#, &mut frames)
            .unwrap();
        let complete = events(frames).pop().unwrap();
        let output = complete["response"]["output"].as_array().unwrap();
        assert_eq!(output[0]["type"], "function_call");
        assert_eq!(output[0]["arguments"], "{}");
        assert_eq!(output[1]["type"], "tool_search_call");
        assert_eq!(output[1]["arguments"], json!({}));
    }
    #[test]
    fn anthropic_server_search_stream_and_history_preserve_results() {
        let mut stream = ResponseStream::new(
            ProviderProtocol::AnthropicMessages,
            "synthetic".into(),
            BTreeMap::new(),
            1024 * 1024,
        );
        let mut frames = Vec::new();
        for frame in [
            json!({"type":"content_block_start","index":0,"content_block":{"type":"server_tool_use","id":"search-1","name":"web_search","input":{}}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"query\":\"diagnostic\"}"}}),
            json!({"type":"content_block_stop","index":0}),
            json!({"type":"content_block_start","index":1,"content_block":{"type":"web_search_tool_result","tool_use_id":"search-1","content":[{"type":"web_search_result","url":"https://example.test","title":"Result","encrypted_content":"opaque-source"}]}}),
            json!({"type":"content_block_stop","index":1}),
            json!({"type":"content_block_start","index":2,"content_block":{"type":"text","text":""}}),
            json!({"type":"content_block_delta","index":2,"delta":{"type":"text_delta","text":"Result"}}),
            json!({"type":"content_block_delta","index":2,"delta":{"type":"citations_delta","citation":{"type":"web_search_result_location","url":"https://example.test","title":"Result","cited_text":"Result"}}}),
            json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":5}}),
            json!({"type":"message_stop"}),
        ] {
            stream.observe(&frame.to_string(), &mut frames).unwrap();
        }
        let events = events(frames);
        let output = events.last().unwrap()["response"]["output"].clone();
        assert_eq!(output[0]["type"], "web_search_call");
        assert_eq!(output[0]["action"]["query"], "diagnostic");
        assert_eq!(
            output[1]["content"][0]["annotations"][0]["url"],
            "https://example.test"
        );
        assert!(
            output
                .as_array()
                .unwrap()
                .iter()
                .all(|i| i["type"] != "function_call")
        );
        let replay =
            crate::provider_request::anthropic("synthetic", &json!({"input":output}), true)
                .unwrap();
        assert_eq!(
            replay["messages"][0]["content"][0]["type"],
            "server_tool_use"
        );
        assert_eq!(
            replay["messages"][0]["content"][1]["content"][0]["encrypted_content"],
            "opaque-source"
        );
        assert_eq!(replay["messages"][0]["content"][2]["text"], "Result");
    }
    #[test]
    fn partial_anthropic_usage_is_merged_before_cache_exclusive_normalization() {
        let mut stream = ResponseStream::new(
            ProviderProtocol::AnthropicMessages,
            "synthetic".into(),
            BTreeMap::new(),
            1024 * 1024,
        );
        stream.normalized_usage(&json!({"input_tokens":10,"output_tokens":1,"cache_read_input_tokens":90,"cache_creation_input_tokens":20}));
        stream.normalized_usage(&json!({"input_tokens":12,"output_tokens":7}));
        assert_eq!(stream.usage["input_tokens"], 122);
        assert_eq!(stream.usage["input_tokens_details"]["cached_tokens"], 90);
        assert_eq!(stream.usage["cache_creation_input_tokens"], 20);
        assert_eq!(stream.usage["output_tokens"], 7);
        // Reported zero must replace the previous cumulative cache count.
        stream.normalized_usage(&json!({"cache_read_input_tokens":0}));
        assert_eq!(stream.usage["input_tokens"], 32);
        assert_eq!(stream.usage["input_tokens_details"]["cached_tokens"], 0);
    }
}

#[cfg(test)]
mod portable_adapter_regressions {
    use super::*;
    fn decode(frames: Vec<Vec<u8>>) -> Vec<Value> {
        frames
            .into_iter()
            .map(|f| {
                serde_json::from_str(
                    std::str::from_utf8(&f)
                        .unwrap()
                        .lines()
                        .find_map(|l| l.strip_prefix("data: "))
                        .unwrap(),
                )
                .unwrap()
            })
            .collect()
    }
    fn feed(stream: &mut ResponseStream, values: Vec<Value>) -> Vec<Value> {
        let mut frames = Vec::new();
        for value in values {
            // Exercise framing independently of transport chunk boundaries.
            for part in format!("data: {value}\n\n").as_bytes().chunks(7) {
                frames.extend(stream.feed(part).unwrap());
            }
        }
        frames.extend(stream.finish().unwrap());
        decode(frames)
    }
    #[test]
    fn anthropic_pending_search_continues_after_a_client_tool_result() {
        let make_stream = || {
            ResponseStream::new(
                ProviderProtocol::AnthropicMessages,
                "synthetic".into(),
                BTreeMap::new(),
                65536,
            )
        };
        let result = json!({"type":"web_search_tool_result","tool_use_id":"srvtoolu_pending","content":{"type":"web_search_tool_result_error","error_code":"unavailable"}});
        let first = feed(
            &mut make_stream(),
            vec![
                json!({"type":"content_block_start","index":0,"content_block":{"type":"server_tool_use","id":"srvtoolu_pending","name":"web_search","input":{}}}),
                json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"query\":"}}),
                json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"\"synthetic\"}"}}),
                json!({"type":"content_block_stop","index":0}),
                json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"client-1","name":"lookup","input":{}}}),
                json!({"type":"message_delta","delta":{"stop_reason":"tool_use"}}),
                json!({"type":"message_stop"}),
            ],
        );
        let mut history = first.last().unwrap()["response"]["output"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(history[0]["status"], "in_progress");
        assert_eq!(history[1]["call_id"], "client-1");
        history.push(
            json!({"type":"function_call_output","call_id":"client-1","output":"synthetic result"}),
        );
        let compile = |history: &Vec<Value>| {
            crate::provider_request::anthropic("synthetic", &json!({"input":history}), true)
                .unwrap()
        };
        let request = compile(&history);
        assert_eq!(
            request["messages"][0]["content"][0]["id"],
            "srvtoolu_pending"
        );
        assert_eq!(
            request["messages"][1]["content"][0]["tool_use_id"],
            "client-1"
        );
        let pending = pending_anthropic_searches(&serde_json::to_vec(&request).unwrap());
        assert_eq!(
            pending.get("srvtoolu_pending").map(String::as_str),
            Some("synthetic")
        );
        let result_frame = json!({"type":"content_block_start","index":0,"content_block":result});
        let second = feed(
            &mut make_stream().with_pending_anthropic_searches(pending),
            vec![
                result_frame.clone(),
                json!({"type":"content_block_start","index":1,"content_block":{"type":"text","text":"continued"}}),
                json!({"type":"message_stop"}),
            ],
        );
        let output = second.last().unwrap()["response"]["output"]
            .as_array()
            .unwrap();
        assert_eq!(output[0]["type"], "web_search_call");
        assert_ne!(output[0]["id"], history[0]["id"]);
        assert_eq!(output[0]["status"], "failed");
        assert_eq!(output[1]["content"][0]["text"], "continued");
        history.extend_from_slice(output);
        let request = compile(&history);
        assert_eq!(request["messages"][2]["content"][0], result);
        assert!(pending_anthropic_searches(&serde_json::to_vec(&request).unwrap()).is_empty());
        let error = make_stream()
            .observe(&result_frame.to_string(), &mut Vec::new())
            .unwrap_err();
        assert!(matches!(
            error,
            ByokError::UnsupportedShape(
                "Anthropic web search result does not match a current or pending search call"
            )
        ));
    }

    #[test]
    fn anthropic_search_results_do_not_guess_an_ambiguous_or_unknown_call_id() {
        let mut stream = ResponseStream::new(
            ProviderProtocol::AnthropicMessages,
            "synthetic".into(),
            BTreeMap::new(),
            65536,
        )
        .with_pending_anthropic_searches(BTreeMap::from([(
            "srvtoolu_previous".into(),
            "previous".into(),
        )]));
        let mut frames = Vec::new();
        let start = json!({"type":"content_block_start","index":0,"content_block":{"type":"server_tool_use","id":"srvtoolu_current","name":"web_search","input":{"query":"current"}}});
        stream.observe(&start.to_string(), &mut frames).unwrap();
        let mut result = json!({"type":"content_block_start","index":1,"content_block":{"type":"web_search_tool_result","content":[]}});
        let error = stream
            .observe(&result.to_string(), &mut frames)
            .unwrap_err();
        assert!(matches!(
            error,
            ByokError::UnsupportedShape(
                "Anthropic web search result has no call ID and multiple searches are awaiting results"
            )
        ));
        result["content_block"]["tool_use_id"] = json!("srvtoolu_unknown");
        let error = stream
            .observe(&result.to_string(), &mut frames)
            .unwrap_err();
        assert!(matches!(
            error,
            ByokError::UnsupportedShape(
                "Anthropic web search result does not match a current or pending search call"
            )
        ));
        assert_eq!(stream.output[0]["status"], "in_progress");
        assert!(
            stream
                .pending_anthropic_searches
                .contains_key("srvtoolu_previous")
        );
    }

    #[test]
    fn anthropic_partial_tools_and_provider_pause_do_not_complete() {
        for stop_reason in ["tool_use", "max_tokens", "pause_turn"] {
            let mut stream = ResponseStream::new(
                ProviderProtocol::AnthropicMessages,
                "synthetic".into(),
                BTreeMap::new(),
                65536,
            );
            let mut frames = Vec::new();
            for event in [
                json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"partial","name":"lookup","input":{}}}),
                json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"query\":"}}),
                json!({"type":"content_block_stop","index":0}),
                json!({"type":"message_delta","delta":{"stop_reason":stop_reason}}),
            ] {
                frames.extend(
                    stream
                        .feed(format!("data: {event}\n\n").as_bytes())
                        .unwrap(),
                );
            }
            assert!(matches!(
                stream.finish(),
                Err(ByokError::UnsupportedShape(
                    "Anthropic stream ended before message_stop"
                ))
            ));
            let error = stream
                .feed(b"data: {\"type\":\"message_stop\"}\n\n")
                .unwrap_err();
            frames.extend(stream.failed(&error));
            let events = decode(frames);
            assert_eq!(events.last().unwrap()["type"], "response.failed");
            assert!(
                events
                    .iter()
                    .all(|event| event["type"] != "response.output_item.done")
            );
            let expected = match stop_reason {
                "tool_use" => "Anthropic returned incomplete or invalid JSON tool arguments",
                "max_tokens" => {
                    "Anthropic reached the output limit before completing the tool turn"
                }
                _ => "Anthropic paused before completing the server-tool turn",
            };
            assert_eq!(
                events.last().unwrap()["response"]["error"]["message"],
                expected
            );
        }
    }

    fn inventory() -> Value {
        json!({"input":"hi","tools":[{"type":"namespace","name":"plugin","tools":[{"type":"custom","name":"exec","format":{"type":"text"}}]},{"type":"tool_search","execution":"client","parameters":{"type":"object"}}]})
    }
    #[test]
    fn chat_split_names_parallel_tools_and_reasoning_keep_native_identity() {
        let input = inventory();
        let kinds = crate::provider_request::tool_kinds(&input);
        let alias = kinds.iter().find(|(_, v)| v.custom).unwrap().0.clone();
        let (a, b) = alias.split_at(20);
        let mut stream = ResponseStream::new(
            ProviderProtocol::ChatCompletions,
            "deepseek".into(),
            kinds,
            65536,
        );
        let events = feed(
            &mut stream,
            vec![
                json!({"choices":[{"index":0,"delta":{"reasoning_content":"think"}}]}),
                json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"one","function":{"name":a,"arguments":"{\"input\":"}},{"index":1,"id":"two","function":{"name":"tool_search","arguments":"{\"query\":\"read\"}"}}]}}]}),
                json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"name":b,"arguments":"\"read only\"}"}}]},"finish_reason":"tool_calls"}]}),
                json!({"choices":[],"usage":{"prompt_tokens":11,"completion_tokens":4}}),
            ],
        );
        let response = &events.last().unwrap()["response"];
        assert_eq!(
            response["output"][0]["encrypted_content"],
            "bridge-chat:\"think\""
        );
        assert_eq!(response["output"][1]["type"], "custom_tool_call");
        assert_eq!(response["output"][1]["namespace"], "plugin");
        assert_eq!(response["output"][1]["input"], "read only");
        assert_eq!(response["output"][2]["type"], "tool_search_call");
        assert_eq!(response["output"][2]["arguments"], json!({"query":"read"}));
        assert_eq!(response["usage"]["input_tokens"], 11);
        // Complete the next turn, using exactly the history emitted above.
        let mut history = response["output"].as_array().unwrap().clone();
        history.push(json!({"type":"custom_tool_call_output","call_id":"one","output":"result"}));
        history.push(json!({"type":"tool_search_output","call_id":"two","tools":[]}));
        let next = crate::provider_request::chat(
            "deepseek",
            &json!({"input":history,"tools":input["tools"]}),
            true,
        )
        .unwrap();
        assert_eq!(next["messages"][0]["reasoning_content"], "think");
        assert_eq!(
            next["messages"][0]["tool_calls"][0]["function"]["name"],
            alias
        );
    }
    #[test]
    fn gemini_server_invocations_remain_between_signed_text_and_client_calls() {
        let input = inventory();
        let kinds = crate::provider_request::tool_kinds(&input);
        let alias = kinds.iter().find(|(_, v)| v.custom).unwrap().0.clone();
        let parts = json!([
            {"text":"Привет before","thoughtSignature":"before-signature"},
            {"toolCall":{"id":"server-1","toolType":"GOOGLE_SEARCH_WEB","args":{"queries":["synthetic"]}},"thoughtSignature":"server-call-signature"},
            {"toolResponse":{"id":"server-1","toolType":"GOOGLE_SEARCH_WEB","response":{"result":"synthetic"}},"thoughtSignature":"server-result-signature"},
            {"text":"after","thoughtSignature":"after-signature"},
            {"functionCall":{"id":"client-1","name":alias,"args":{"input":"read only"}},"thoughtSignature":"client-signature"}
        ]);
        let mut stream = ResponseStream::new(
            ProviderProtocol::GeminiGenerateContent,
            "synthetic".into(),
            kinds,
            65536,
        );
        let grounding = json!({
            "webSearchQueries":["synthetic"],
            "groundingChunks":[{"web":{"uri":"https://example.test","title":"Source"}}],
            "groundingSupports":[{
                "segment":{"partIndex":0,"startIndex":13,"endIndex":19,"text":"before"},
                "groundingChunkIndices":[0]
            }]
        });
        let result = feed(
            &mut stream,
            vec![
                json!({"candidates":[{"index":0,"content":{"parts":parts},"groundingMetadata":grounding}]}),
                json!({"candidates":[{"index":0,"groundingMetadata":grounding,"finishReason":"STOP"}]}),
            ],
        );
        let mut history = result.last().unwrap()["response"]["output"]
            .as_array()
            .unwrap()
            .clone();
        let searches = history
            .iter()
            .filter(|item| item["type"] == "web_search_call")
            .collect::<Vec<_>>();
        assert_eq!(searches.len(), 1);
        assert_eq!(
            searches[0]["action"]["sources"][0]["url"],
            "https://example.test"
        );
        let citations = history[0]["content"][0]["annotations"].as_array().unwrap();
        assert_eq!(citations.len(), 1);
        assert_eq!(
            citations[0],
            json!({"type":"url_citation","url":"https://example.test","title":"Source","start_index":7,"end_index":13})
        );
        assert_eq!(
            result
                .iter()
                .filter(|event| event["type"] == "response.output_text.annotation.added")
                .count(),
            1
        );
        history
            .push(json!({"type":"custom_tool_call_output","call_id":"client-1","output":"result"}));
        let request = crate::provider_request::gemini(
            "synthetic",
            &json!({"input":history,"tools":input["tools"]}),
            true,
        )
        .unwrap();
        assert_eq!(request["contents"][0]["parts"], parts);
        assert_eq!(
            request["contents"][1]["parts"][0]["functionResponse"]["id"],
            "client-1"
        );
    }
    #[test]
    fn anthropic_empty_thinking_retains_its_fragmented_signature() {
        let mut stream = ResponseStream::new(
            ProviderProtocol::AnthropicMessages,
            "synthetic".into(),
            BTreeMap::new(),
            65536,
        );
        let result = feed(
            &mut stream,
            vec![
                json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}),
                json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"signed-"}}),
                json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"empty"}}),
                json!({"type":"content_block_stop","index":0}),
                json!({"type":"message_stop"}),
            ],
        );
        let history = &result.last().unwrap()["response"]["output"];
        let replay =
            crate::provider_request::anthropic("synthetic", &json!({"input":history}), true)
                .unwrap();
        assert_eq!(
            replay["messages"][0]["content"][0],
            json!({"type":"thinking","thinking":"","signature":"signed-empty"})
        );
    }
    #[test]
    fn gemini_signed_parallel_calls_and_signed_text_replay_without_duplication() {
        let input = inventory();
        let kinds = crate::provider_request::tool_kinds(&input);
        let alias = kinds.iter().find(|(_, v)| v.custom).unwrap().0.clone();
        let mut stream = ResponseStream::new(
            ProviderProtocol::GeminiGenerateContent,
            "gemini-3.8-flash".into(),
            kinds,
            65536,
        );
        let events = feed(
            &mut stream,
            vec![json!({"candidates":[{"index":0,"content":{"parts":[
            {"text":"checking","thoughtSignature":"signed-text"},
            {"functionCall":{"id":"one","name":alias,"args":{"input":"read only"}},"thoughtSignature":"signed-call"},
            {"functionCall":{"id":"two","name":"tool_search","args":{"query":"read"}}}
        ]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":10,"candidatesTokenCount":3,"thoughtsTokenCount":2}})],
        );
        let output = events.last().unwrap()["response"]["output"]
            .as_array()
            .unwrap();
        let mut history = output.clone();
        history.push(json!({"type":"custom_tool_call_output","call_id":"one","output":"result"}));
        history.push(json!({"type":"tool_search_output","call_id":"two","tools":[]}));
        let next = crate::provider_request::gemini(
            "gemini-3.8-flash",
            &json!({"input":history,"tools":input["tools"]}),
            true,
        )
        .unwrap();
        let parts = next["contents"][0]["parts"].as_array().unwrap();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0]["text"], "checking");
        assert_eq!(parts[0]["thoughtSignature"], "signed-text");
        assert_eq!(parts[1]["thoughtSignature"], "signed-call");
        assert_eq!(parts[1]["functionCall"]["name"], alias);
        assert_eq!(next["contents"][1]["parts"].as_array().unwrap().len(), 2);
    }
    #[test]
    fn deepseek_responses_stream_restores_custom_and_discovery() {
        let input = inventory();
        let kinds = crate::provider_request::tool_kinds(&input);
        let alias = kinds.iter().find(|(_, v)| v.custom).unwrap().0.clone();
        let mut stream = ResponseStream::new(
            ProviderProtocol::Responses,
            "deepseek-flash".into(),
            kinds,
            65536,
        );
        let events = feed(
            &mut stream,
            vec![
                json!({"type":"response.reasoning_text.delta","output_index":0,"delta":"think"}),
                json!({"type":"response.output_item.added","output_index":1,"item":{"type":"function_call","call_id":"one","name":alias,"arguments":""}}),
                json!({"type":"response.function_call_arguments.delta","output_index":1,"delta":"{\"input\":\"read only\"}"}),
                json!({"type":"response.output_item.added","output_index":2,"item":{"type":"function_call","call_id":"two","name":"tool_search","arguments":""}}),
                json!({"type":"response.function_call_arguments.delta","output_index":2,"delta":"{\"query\":\"read\"}"}),
                json!({"type":"response.output_item.done","output_index":1,"item":{"type":"function_call","id":"fc-one","call_id":"one","name":alias,"arguments":"{\"input\":\"read only\"}"}}),
                json!({"type":"response.output_item.done","output_index":2,"item":{"type":"function_call","id":"fc-two","call_id":"two","name":"tool_search","arguments":"{\"query\":\"read\"}"}}),
                json!({"type":"response.completed","response":{"output":[{"type":"reasoning","id":"rs","content":[{"type":"reasoning_text","text":"think"}]},{"type":"function_call","id":"fc-one","call_id":"one","name":alias,"arguments":"{\"input\":\"read only\"}"},{"type":"function_call","id":"fc-two","call_id":"two","name":"tool_search","arguments":"{\"query\":\"read\"}"}],"usage":{"input_tokens":10,"output_tokens":3,"total_tokens":13}}}),
            ],
        );
        let output = &events.last().unwrap()["response"]["output"];
        assert_eq!(output[1]["type"], "custom_tool_call");
        assert_eq!(output[1]["input"], "read only");
        assert_eq!(output[2]["type"], "tool_search_call");
        assert_eq!(output[2]["arguments"], json!({"query":"read"}));
    }
    #[test]
    fn malformed_custom_arguments_fail_without_a_completed_tool_or_broken_body() {
        let input = inventory();
        let kinds = crate::provider_request::tool_kinds(&input);
        let alias = kinds.iter().find(|(_, v)| v.custom).unwrap().0.clone();
        let mut stream = ResponseStream::new(
            ProviderProtocol::GeminiGenerateContent,
            "gemini-4-argon".into(),
            kinds,
            65536,
        );
        let frame = json!({"candidates":[{"content":{"parts":[{"functionCall":{"id":"one","name":alias,"args":{"wrong_field":"synthetic"}},"thoughtSignature":"private"}]},"finishReason":"STOP"}]});
        let error = stream
            .feed(format!("data: {frame}\n\n").as_bytes())
            .unwrap_err();
        assert!(matches!(error, ByokError::UnsupportedShape(_)));
        assert!(
            stream.output.is_empty(),
            "invalid signed calls must not enter continuation history"
        );
        let frames = stream.failed(&error);
        let events = decode(frames);
        assert_eq!(events.last().unwrap()["type"], "response.failed");
        assert_eq!(events.last().unwrap()["response"]["output"], json!([]));
        assert!(
            events.last().unwrap()["response"]["error"]["message"]
                .as_str()
                .unwrap()
                .contains("string input is required")
        );
        assert!(!events.iter().any(|e| e["type"] == "response.completed"
            || e["type"] == "response.custom_tool_call_input.done"));
    }
    #[test]
    fn unsigned_gemini_text_is_not_cached_but_a_late_signature_keeps_its_position() {
        for signed in [false, true] {
            let mut stream = ResponseStream::new(
                ProviderProtocol::GeminiGenerateContent,
                "x".into(),
                Default::default(),
                65536,
            );
            let mut values = vec![json!({"candidates":[{"content":{"parts":[{"text":"hello"}]}}]})];
            if signed {
                values.push(json!({"candidates":[{"content":{"parts":[{"text":"","thoughtSignature":"private-signature"}]}}]}));
            }
            values.push(json!({"candidates":[{"finishReason":"STOP"}]}));
            let events = feed(&mut stream, values);
            let message = &events.last().unwrap()["response"]["output"][0];
            assert_eq!(message["content"][0]["text"], "hello");
            assert_eq!(message.get("encrypted_content").is_some(), signed);
            if signed {
                let request =
                    crate::provider_request::gemini("x", &json!({"input":[message]}), true)
                        .unwrap();
                assert_eq!(request["contents"][0]["parts"][0], json!({"text":"hello"}));
                assert_eq!(
                    request["contents"][0]["parts"][1],
                    json!({"text":"","thoughtSignature":"private-signature"})
                );
            }
        }
    }
    #[test]
    fn mixed_sse_delimiters_do_not_merge_separate_json_events() {
        let mut stream = ResponseStream::new(
            ProviderProtocol::ChatCompletions,
            "x".into(),
            Default::default(),
            65536,
        );
        let data = "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hello\"}}]}\r\n\r\ndata: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n";
        let mut frames = stream.feed(data.as_bytes()).unwrap();
        frames.extend(stream.finish().unwrap());
        let events = decode(frames);
        assert_eq!(
            events.last().unwrap()["response"]["output"][0]["content"][0]["text"],
            "hello"
        );
    }
    #[test]
    fn truncated_tool_stream_never_gets_a_success_terminal() {
        for protocol in [
            ProviderProtocol::ChatCompletions,
            ProviderProtocol::GeminiGenerateContent,
            ProviderProtocol::Responses,
        ] {
            let mut stream = ResponseStream::new(protocol, "x".into(), Default::default(), 65536);
            assert!(stream.finish().is_err());
        }
    }
}
