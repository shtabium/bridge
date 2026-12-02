//! The Desktop persists Responses items, never another provider's continuation
//! protocol. Private fields are kept by the privileged gateway, outside history.
#![allow(clippy::result_unit_err)] // The private streaming parser exposes only a binary failure signal.
use serde_json::Value;
use sha2::{Digest, Sha256};

pub fn origin(provider: &str, endpoint: &str, model: &str, credential: &[u8]) -> String {
    // Length-delimited identity also isolates key rotation and different accounts.
    let mut hash = Sha256::new();
    for part in [
        provider.as_bytes(),
        endpoint.as_bytes(),
        model.as_bytes(),
        credential,
    ] {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    format!("{:x}", hash.finalize())
}

/// Returns only provider-private fields, retaining portable text, tool identities,
/// arguments and results verbatim. Never recurse into user content/tool arguments.
pub fn canonical_item(item: &mut Value) -> Option<Value> {
    let object = item.as_object_mut()?;
    let mut private = serde_json::Map::new();
    let web_search = object
        .get("type")
        .is_some_and(|value| value == "web_search_call");
    for field in ["encrypted_content", "encrypted_function_args", "content"] {
        if (field != "content" || object.get("type").is_some_and(|v| v == "reasoning"))
            && let Some(value) = object.remove(field)
        {
            private.insert(field.into(), value);
        }
    }
    // DeepSeek uses these extensions to restore the original search/fetch
    // operation. Codex keeps the public action but does not round-trip them.
    if web_search {
        for field in ["kind", "page", "signature"] {
            if let Some(value) = object.remove(field) {
                private.insert(field.into(), value);
            }
        }
    }
    (!private.is_empty()).then_some(Value::Object(private))
}

/// Sanitize legacy/foreign opaque items before shaping, then hydrate private data
/// only from the authenticated destination's sidecar. This never edits the source.
pub fn prepare_input(
    input: &mut Value,
    mut lookup: impl FnMut(&str) -> Result<Option<Value>, ()>,
) -> Result<(), ()> {
    if let Some(items) = input["input"].as_array_mut() {
        for item in items {
            canonical_item(item);
            if let Some(id) = item["id"].as_str().map(str::to_owned)
                && let Some(Value::Object(fields)) = lookup(&id)?
            {
                for (key, value) in fields {
                    if matches!(
                        key.as_str(),
                        "encrypted_content" | "encrypted_function_args" | "content"
                    ) || (item["type"] == "web_search_call"
                        && matches!(key.as_str(), "kind" | "page" | "signature"))
                    {
                        item[key] = value;
                    }
                }
            }
        }
    }
    // Desktop supplies full stateless history. Never silently remove a remote
    // continuation ID if it could be the only copy of earlier conversation.
    if input
        .get("previous_response_id")
        .is_some_and(|v| !v.is_null())
    {
        return Err(());
    }
    Ok(())
}

/// Incremental bounded Responses framing, used after protocol translation and
/// for Responses providers too. The callback commits sidecar fields before the
/// corresponding canonical item can reach Desktop's persistent history.
pub struct CanonicalStream {
    buffer: Vec<u8>,
    limit: usize,
    sse: bool,
}
impl CanonicalStream {
    pub fn new(limit: usize, sse: bool) -> Self {
        Self {
            buffer: Vec::new(),
            limit,
            sse,
        }
    }
    fn event(
        value: &mut Value,
        save: &mut impl FnMut(&str, &Value) -> Result<(), ()>,
    ) -> Result<(), ()> {
        let mut item = |value: &mut Value| -> Result<(), ()> {
            let id = value["id"].as_str().map(str::to_owned);
            if let Some(private) = canonical_item(value) {
                let id = id.ok_or(())?;
                save(&id, &private)?;
            }
            Ok(())
        };
        if let Some(value) = value.get_mut("item") {
            item(value)?;
        }
        let response = if value.get("response").is_some() {
            &mut value["response"]
        } else {
            value
        };
        if let Some(output) = response["output"].as_array_mut() {
            for value in output {
                item(value)?;
            }
        }
        Ok(())
    }
    pub fn feed(
        &mut self,
        bytes: &[u8],
        mut save: impl FnMut(&str, &Value) -> Result<(), ()>,
    ) -> Result<Vec<Vec<u8>>, ()> {
        let mut out = Vec::new();
        // A transport chunk may contain many small events; bound each event,
        // not the aggregate number of events delivered by one network read.
        for byte in bytes {
            self.buffer.push(*byte);
            if self.buffer.len() > self.limit {
                return Err(());
            }
            if self.sse && (self.buffer.ends_with(b"\n\n") || self.buffer.ends_with(b"\r\n\r\n")) {
                let frame = std::str::from_utf8(&self.buffer).map_err(|_| ())?;
                let data = frame
                    .lines()
                    .filter_map(|l| l.strip_prefix("data:").map(str::trim_start))
                    .collect::<Vec<_>>()
                    .join("\n");
                if data.is_empty() || data == "[DONE]" {
                    out.push(std::mem::take(&mut self.buffer));
                    continue;
                }
                let mut event: Value = serde_json::from_str(&data).map_err(|_| ())?;
                // These deltas are provider-private too. Final item carries the
                // complete value and is persisted by the callback above.
                let private_delta = event["type"]
                    .as_str()
                    .is_some_and(|t| t.contains("encrypted_content"));
                if !private_delta {
                    Self::event(&mut event, &mut save)?;
                    let mut frame = String::new();
                    for line in self.buffer.split(|b| *b == b'\n') {
                        let line = std::str::from_utf8(line)
                            .map_err(|_| ())?
                            .trim_end_matches('\r');
                        if !line.is_empty() && !line.starts_with("data:") {
                            frame.push_str(line);
                            frame.push('\n');
                        }
                    }
                    frame.push_str("data: ");
                    frame.push_str(&event.to_string());
                    frame.push_str("\n\n");
                    out.push(frame.into_bytes());
                }
                self.buffer.clear();
            }
        }
        Ok(out)
    }
    pub fn finish(
        &mut self,
        mut save: impl FnMut(&str, &Value) -> Result<(), ()>,
    ) -> Result<Vec<Vec<u8>>, ()> {
        if self.buffer.is_empty() {
            return Ok(Vec::new());
        }
        if self.sse {
            return Err(());
        }
        let mut value: Value = serde_json::from_slice(&self.buffer).map_err(|_| ())?;
        Self::event(&mut value, &mut save)?;
        self.buffer.clear();
        Ok(vec![serde_json::to_vec(&value).map_err(|_| ())?])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;

    #[test]
    fn split_stream_keeps_canonical_history_and_rehydrates_only_own_private_fields() {
        let private = "bridge-anthropic:{\"type\":\"thinking\",\"thinking\":\"reason\",\"signature\":\"signed\"}";
        let item = json!({"type":"reasoning","id":"rs_1","summary":[{"type":"summary_text","text":"reason"}],"encrypted_content":private});
        let call = json!({"type":"function_call","id":"fc_1","call_id":"call_1","name":"exec","arguments":"{\"code\":\"read\"}"});
        let event = json!({"type":"response.completed","response":{"id":"response_1","status":"completed","output":[item,call],"usage":{"input_tokens":12,"output_tokens":3,"total_tokens":15}}});
        let raw = format!("event: response.completed\r\ndata: {event}\r\n\r\n");
        let mut sidecar = HashMap::new();
        let mut stream = CanonicalStream::new(4096, true);
        let mut frames = Vec::new();
        for bytes in raw.as_bytes().chunks(7) {
            frames.extend(
                stream
                    .feed(bytes, |id, value| {
                        sidecar.insert(id.to_owned(), value.clone());
                        Ok(())
                    })
                    .unwrap(),
            );
        }
        assert!(stream.finish(|_, _| Ok(())).unwrap().is_empty());
        let wire = String::from_utf8(frames.concat()).unwrap();
        assert!(!wire.contains("encrypted_content"));
        assert!(!wire.contains("signed"));
        let canonical: Value =
            serde_json::from_str(wire.lines().find_map(|l| l.strip_prefix("data: ")).unwrap())
                .unwrap();
        assert_eq!(canonical["response"]["output"][1], call);
        assert_eq!(canonical["response"]["usage"], event["response"]["usage"]);
        let mut input = json!({"input":canonical["response"]["output"]});
        prepare_input(&mut input, |_| Ok(None)).unwrap();
        // Cross-provider portable history must not poison another protocol.
        assert!(crate::byok_request::chat("other", &input, true).is_ok());
        assert!(crate::byok_request::gemini("other", &input, true).is_ok());
        let foreign = crate::byok_request::anthropic("other", &input, true).unwrap();
        assert!(!foreign.to_string().contains("signed"));
        prepare_input(&mut input, |id| Ok(sidecar.get(id).cloned())).unwrap();
        let own = crate::byok_request::anthropic("own", &input, true).unwrap();
        assert_eq!(own["messages"][0]["content"][0]["signature"], "signed");
        assert_ne!(
            origin("p", "url", "m", b"key1"),
            origin("p", "url", "m", b"key2")
        );
        assert_ne!(
            origin("p", "url", "m", b"key1"),
            origin("p", "other", "m", b"key1")
        );
    }
    #[test]
    fn gemini_signed_tool_history_is_portable_and_recovers_its_original_signature() {
        let signed = json!({"functionCall":{"id":"call-signed","name":"exec","args":{"code":"read"}},"thoughtSignature":"gemini-private-signature"});
        let reasoning = json!({"type":"reasoning","id":"rs_signed","summary":[],"encrypted_content":format!("bridge-gemini:{signed}")});
        let call = json!({"type":"function_call","id":"fc_signed","call_id":"call-signed","name":"exec","arguments":"{\"code\":\"read\"}"});
        let event = json!({"type":"response.completed","response":{"output":[reasoning,call]}});
        let mut cache = HashMap::new();
        let mut stream = CanonicalStream::new(4096, true);
        let wire = stream
            .feed(format!("data: {event}\n\n").as_bytes(), |id, value| {
                cache.insert(id.to_owned(), value.clone());
                Ok(())
            })
            .unwrap();
        let canonical: Value = serde_json::from_str(
            String::from_utf8(wire.concat())
                .unwrap()
                .lines()
                .next()
                .unwrap()
                .strip_prefix("data: ")
                .unwrap(),
        )
        .unwrap();
        let mut input = json!({"input":canonical["response"]["output"]});
        let foreign = crate::byok_request::chat("other", &input, true).unwrap();
        assert!(!foreign.to_string().contains("gemini-private-signature"));
        prepare_input(&mut input, |id| Ok(cache.get(id).cloned())).unwrap();
        let own = crate::byok_request::gemini("own", &input, true).unwrap();
        assert_eq!(
            own["contents"][0]["parts"][0]["thoughtSignature"],
            "gemini-private-signature"
        );
        assert_eq!(
            own["contents"].as_array().unwrap().len(),
            1,
            "signed call must not be duplicated"
        );
    }
    #[test]
    fn sidecar_failure_prevents_opaque_history_leak_and_rejects_truncation() {
        let raw = b"data: {\"type\":\"response.output_item.done\",\"item\":{\"type\":\"reasoning\",\"id\":\"r\",\"summary\":[],\"encrypted_content\":\"opaque\"}}\n\n";
        let mut stream = CanonicalStream::new(1024, true);
        assert!(stream.feed(raw, |_, _| Err(())).is_err());
        let mut stream = CanonicalStream::new(1024, true);
        assert!(stream.feed(b"data: {", |_, _| Ok(())).unwrap().is_empty());
        assert!(stream.finish(|_, _| Ok(())).is_err());
    }
}
