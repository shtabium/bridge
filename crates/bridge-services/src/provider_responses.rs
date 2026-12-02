//! Responses dialect adaptation that preserves provider events and opaque state.
//! Only client tool identities/wrappers change; reasoning and server tools survive.
use crate::{byok::ByokError, provider_request::ToolIdentity};
use serde_json::{Value, json};
use std::collections::BTreeMap;
type Result<T> = std::result::Result<T, ByokError>;

pub struct NativeResponsesStream {
    tools: BTreeMap<String, ToolIdentity>,
    calls: BTreeMap<u64, Value>,
    buffer: Vec<u8>,
    limit: usize,
    sequence: u64,
    terminal: bool,
    id: String,
}
impl NativeResponsesStream {
    pub fn new(tools: BTreeMap<String, ToolIdentity>, limit: usize) -> Self {
        Self {
            tools,
            calls: BTreeMap::new(),
            buffer: Vec::new(),
            limit,
            sequence: 0,
            terminal: false,
            id: String::new(),
        }
    }
    fn restore(&self, item: &mut Value, complete: bool) -> Result<()> {
        if item["type"] != "function_call" {
            return Ok(());
        }
        let Some(identity) = item["name"].as_str().and_then(|name| self.tools.get(name)) else {
            return Ok(());
        };
        item["name"] = json!(identity.name);
        if let Some(namespace) = &identity.namespace {
            item["namespace"] = json!(namespace);
        }
        if identity.custom || identity.search {
            let args = if complete {
                serde_json::from_str::<Value>(item["arguments"].as_str().unwrap_or("{}"))
                    .map_err(|_| ByokError::UnsupportedShape("invalid provider tool arguments"))?
            } else {
                json!({})
            };
            item.as_object_mut().unwrap().remove("arguments");
            if identity.custom {
                item["type"] = json!("custom_tool_call");
                item["input"] = if complete {
                    json!(args["input"].as_str().ok_or(ByokError::UnsupportedShape(
                        "provider custom tool arguments require a string input"
                    ))?)
                } else {
                    json!("")
                };
            } else {
                item["type"] = json!("tool_search_call");
                item["arguments"] = args;
                item["execution"] = json!("client");
                item.as_object_mut().unwrap().remove("name");
            }
        }
        Ok(())
    }
    fn emit(&mut self, mut event: Value, out: &mut Vec<Vec<u8>>) {
        event["sequence_number"] = json!(self.sequence);
        self.sequence += 1;
        out.push(
            format!(
                "event: {}\ndata: {event}\n\n",
                event["type"].as_str().unwrap_or("error")
            )
            .into_bytes(),
        );
    }
    fn event(&mut self, mut event: Value, out: &mut Vec<Vec<u8>>) -> Result<()> {
        if self.terminal {
            return Err(ByokError::UnsupportedShape(
                "data after provider terminal event",
            ));
        }
        if let Some(id) = event["response"]["id"].as_str() {
            self.id = id.to_owned();
        }
        let kind = event["type"].as_str().unwrap_or("").to_owned();
        match kind.as_str() {
            "response.output_item.added" => {
                if event["item"]["type"] == "function_call" {
                    let index = event["output_index"]
                        .as_u64()
                        .ok_or(ByokError::UnsupportedProtocol)?;
                    self.calls.insert(index, event["item"].clone());
                    self.restore(&mut event["item"], false)?;
                }
            }
            "response.function_call_arguments.delta" | "response.function_call_arguments.done" => {
                let index = event["output_index"]
                    .as_u64()
                    .ok_or(ByokError::UnsupportedProtocol)?;
                let call = self
                    .calls
                    .get_mut(&index)
                    .ok_or(ByokError::UnsupportedProtocol)?;
                let wrapped = call["name"]
                    .as_str()
                    .and_then(|n| self.tools.get(n))
                    .is_some_and(|t| t.custom || t.search);
                if kind.ends_with(".delta") {
                    let delta = event["delta"]
                        .as_str()
                        .ok_or(ByokError::UnsupportedProtocol)?;
                    let mut args = call["arguments"].as_str().unwrap_or("").to_owned();
                    args.push_str(delta);
                    if args.len() > self.limit {
                        return Err(ByokError::InvalidModel);
                    }
                    call["arguments"] = json!(args);
                } else {
                    call["arguments"] = event["arguments"].clone();
                }
                if wrapped {
                    return Ok(());
                }
            }
            "response.output_item.done" => {
                self.restore(&mut event["item"], true)?;
                if event["item"]["type"] == "custom_tool_call" {
                    let base =
                        json!({"output_index":event["output_index"],"item_id":event["item"]["id"]});
                    let mut delta = base.clone();
                    delta["type"] = json!("response.custom_tool_call_input.delta");
                    delta["delta"] = event["item"]["input"].clone();
                    self.emit(delta, out);
                    let mut done = base;
                    done["type"] = json!("response.custom_tool_call_input.done");
                    done["input"] = event["item"]["input"].clone();
                    self.emit(done, out);
                }
                if let Some(index) = event["output_index"].as_u64() {
                    self.calls.remove(&index);
                }
            }
            "response.completed" | "response.incomplete" | "response.failed" => {
                if let Some(output) = event["response"]["output"].as_array_mut() {
                    for item in output {
                        self.restore(item, true)?;
                    }
                }
                self.terminal = true;
            }
            "error" => {
                self.terminal = true;
            }
            _ => {}
        }
        self.emit(event, out);
        Ok(())
    }
    pub fn feed(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>> {
        let mut out = Vec::new();
        // Bound individual events, even when a network read coalesces many.
        for byte in bytes {
            self.buffer.push(*byte);
            if self.buffer.len() > self.limit {
                return Err(ByokError::InvalidModel);
            }
            if self.buffer.ends_with(b"\n\n") || self.buffer.ends_with(b"\r\n\r\n") {
                let frame = String::from_utf8(std::mem::take(&mut self.buffer))
                    .map_err(|_| ByokError::InvalidModel)?;
                let data = frame
                    .lines()
                    .filter_map(|l| l.strip_prefix("data:").map(str::trim_start))
                    .collect::<Vec<_>>()
                    .join("\n");
                if data.is_empty() || data == "[DONE]" {
                    continue;
                }
                self.event(
                    serde_json::from_str(&data).map_err(|_| ByokError::UnsupportedProtocol)?,
                    &mut out,
                )?;
            }
        }
        Ok(out)
    }
    pub fn finish(&mut self) -> Result<Vec<Vec<u8>>> {
        if !self.terminal || !self.buffer.iter().all(u8::is_ascii_whitespace) {
            return Err(ByokError::UnsupportedShape(
                "provider stream ended without a terminal event",
            ));
        }
        Ok(Vec::new())
    }
    pub fn failed(&mut self, error: &ByokError) -> Vec<Vec<u8>> {
        if self.terminal {
            return Vec::new();
        }
        self.terminal = true;
        let message = match error {
            ByokError::UnsupportedShape(s) => *s,
            _ => "Provider stream could not be converted",
        };
        let mut out = Vec::new();
        self.emit(json!({"type":"response.failed","response":{"id":self.id,"status":"failed","output":[],"error":{"code":"bridge_provider_protocol_error","message":message}}}), &mut out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn events(frames: Vec<Vec<u8>>) -> Vec<Value> {
        frames
            .into_iter()
            .map(|f| {
                let s = String::from_utf8(f).unwrap();
                serde_json::from_str(s.lines().find_map(|l| l.strip_prefix("data: ")).unwrap())
                    .unwrap()
            })
            .collect()
    }
    #[test]
    fn deepseek_flash_search_extensions_survive_a_desktop_round_trip() {
        let search = json!({
            "type":"web_search_call","id":"srvtoolu_search","status":"completed","kind":"deep_search",
            "action":{"type":"search","queries":["first","second"],"sources":[{"type":"url","url":"https://example.test/news","title":"Source"}]}
        });
        let page = json!({
            "type":"web_search_call","id":"srvtoolu_page","status":"completed","kind":"deep_search",
            "action":{"type":"open_page","url":"https://example.test/news"},
            "page":{"url":"https://example.test/news","title":"Source"},"signature":"scoped-page-signature"
        });
        let message = json!({
            "type":"message","role":"assistant","content":[{"type":"output_text","text":"Source","annotations":[
                {"type":"url_citation","url":"https://example.test/news","title":"Source","start_index":0,"end_index":6}
            ]}]
        });
        let result =
            json!({"type":"response.completed","response":{"output":[search,page,message]}});
        let mut stream = NativeResponsesStream::new(BTreeMap::new(), 65536);
        let translated = stream
            .feed(format!("data: {result}\n\n").as_bytes())
            .unwrap();
        stream.finish().unwrap();
        let mut private = BTreeMap::new();
        let mut canonical = crate::portable_history::CanonicalStream::new(65536, true);
        let clean = canonical
            .feed(&translated.concat(), |id, value| {
                private.insert(id.to_owned(), value.clone());
                Ok(())
            })
            .unwrap();
        let output = events(clean).pop().unwrap()["response"]["output"].clone();
        assert_eq!(output[0]["action"], search["action"]);
        assert_eq!(output[2], message);
        assert!(output[1].get("kind").is_none());
        assert!(output[1].get("signature").is_none());
        let mut input =
            json!({"input":output, "tools":[{"type":"web_search","external_web_access":true}]});
        input["input"]
            .as_array_mut()
            .unwrap()
            .push(json!({"role":"user","content":"Follow up"}));
        crate::portable_history::prepare_input(&mut input, |id| Ok(private.get(id).cloned()))
            .unwrap();
        let model = crate::provider_request::ProviderModel::hosted(
            "deepseek-flash",
            bridge_core::ProviderProtocol::Responses,
        );
        let next =
            crate::provider_request::compile("deepseek", &model, &input, "test-cache").unwrap();
        assert_eq!(next["input"][0], search);
        assert_eq!(next["input"][1], page);
    }
    #[test]
    fn native_responses_keep_private_reasoning_phase_and_fragmented_custom_calls() {
        let inventory = json!({"tools":[{"type":"namespace","name":"plugin","tools":[{"type":"custom","name":"exec"}]}]});
        let tools = crate::provider_request::tool_kinds(&inventory);
        let alias = tools.keys().next().unwrap().clone();
        let call = json!({"type":"function_call","id":"fc-1","call_id":"call-1","name":alias,"arguments":"{\"input\":\"read only\"}","status":"completed"});
        let reasoning = json!({"type":"reasoning","id":"rs-1","encrypted_content":"provider-opaque","summary":[]});
        let message = json!({"type":"message","id":"msg-1","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"done"}]});
        let mut start = call.clone();
        start["arguments"] = json!("");
        start["status"] = json!("in_progress");
        let input = vec![
            json!({"type":"response.created","response":{"id":"provider-id"}}),
            json!({"type":"response.output_item.done","output_index":0,"item":reasoning}),
            json!({"type":"response.output_item.added","output_index":1,"item":start}),
            json!({"type":"response.function_call_arguments.delta","output_index":1,"item_id":"fc-1","delta":"{\"input\":"}),
            json!({"type":"response.function_call_arguments.delta","output_index":1,"item_id":"fc-1","delta":"\"read only\"}"}),
            json!({"type":"response.output_item.done","output_index":1,"item":call}),
            json!({"type":"response.completed","response":{"id":"provider-id","status":"completed","output":[reasoning,message,call],"usage":{"input_tokens":10,"output_tokens":3,"total_tokens":13}}}),
        ];
        let mut stream = NativeResponsesStream::new(tools, 65536);
        let mut frames = Vec::new();
        for value in input {
            for chunk in format!("data: {value}\n\n").as_bytes().chunks(7) {
                frames.extend(stream.feed(chunk).unwrap());
            }
        }
        frames.extend(stream.finish().unwrap());
        let result = events(frames);
        assert!(
            !result
                .iter()
                .any(|v| v["type"] == "response.function_call_arguments.delta")
        );
        let output = &result.last().unwrap()["response"]["output"];
        assert_eq!(output[0], reasoning);
        assert_eq!(output[1], message);
        assert_eq!(output[2]["id"], "fc-1");
        assert_eq!(output[2]["call_id"], "call-1");
        assert_eq!(output[2]["namespace"], "plugin");
        assert_eq!(output[2]["name"], "exec");
        assert_eq!(output[2]["input"], "read only");
        assert_eq!(output[2]["type"], "custom_tool_call");
        let mut canonical = result.last().unwrap().clone();
        let mut state = BTreeMap::new();
        let mut cleaner = crate::portable_history::CanonicalStream::new(65536, true);
        let clean = cleaner
            .feed(format!("data: {canonical}\n\n").as_bytes(), |id, v| {
                state.insert(id.to_owned(), v.clone());
                Ok(())
            })
            .unwrap();
        assert!(
            !String::from_utf8(clean[0].clone())
                .unwrap()
                .contains("provider-opaque")
        );
        canonical["response"]["output"][0]
            .as_object_mut()
            .unwrap()
            .remove("encrypted_content");
        let mut history = json!({"input":canonical["response"]["output"]});
        crate::portable_history::prepare_input(&mut history, |id| Ok(state.get(id).cloned()))
            .unwrap();
        assert_eq!(history["input"][0], reasoning);
    }
    #[test]
    fn errors_and_truncation_are_not_success_and_coalesced_events_are_bounded_individually() {
        let mut stream = NativeResponsesStream::new(BTreeMap::new(), 256);
        let frames = (0..20)
            .map(|_| "data: {\"type\":\"response.in_progress\"}\n\n")
            .collect::<String>();
        assert_eq!(stream.feed(frames.as_bytes()).unwrap().len(), 20);
        assert!(stream.finish().is_err());
        let failed = stream.failed(&ByokError::UnsupportedProtocol);
        assert_eq!(events(failed)[0]["type"], "response.failed");
        let mut stream = NativeResponsesStream::new(BTreeMap::new(), 256);
        let event = json!({"type":"response.failed","response":{"id":"r","status":"failed","error":{"code":"quota","message":"synthetic"}}});
        assert_eq!(
            events(
                stream
                    .feed(format!("data: {event}\n\n").as_bytes())
                    .unwrap()
            )[0]["response"]["error"]["code"],
            "quota"
        );
        assert!(stream.finish().is_ok());
    }
}
