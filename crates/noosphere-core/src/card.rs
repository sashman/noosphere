//! What an A2A Agent Card signature covers (DESIGN.md, Pattern 6).
//!
//! A2A 1.0 signs a card as a detached JWS over the card in JSON
//! Canonicalization Scheme form (RFC 8785), with the `signatures` field
//! taken out and default values left out. The node signs a participant's
//! card with its own key, the one other nodes already hold in their trust
//! lists, so a peer that trusts the node can check who it is talking to.

use serde_json::Value;

/// The A2A extension Noosphere declares on a participant's card. Its
/// `params` name the participant (`person/node/id`) and the key of the node
/// that signs for it.
///
/// The URI is an identifier, compared exactly between nodes, so it stays as
/// first published although the page moved: the extension is described in
/// `docs/guides/connect/a2a.md`.
pub const A2A_EXTENSION: &str =
    "https://github.com/sashman/noosphere/blob/main/docs/a2a.md#extension-v1";

/// Leaves out empty strings, arrays and objects, at any depth, as A2A
/// clients do before checking a signature: a field set to its default reads
/// the same as one left out. `None` when nothing is left.
pub fn clean(v: &Value) -> Option<Value> {
    match v {
        Value::Object(map) => {
            let out: serde_json::Map<String, Value> = map
                .iter()
                .filter_map(|(k, v)| clean(v).map(|v| (k.clone(), v)))
                .collect();
            (!out.is_empty()).then_some(Value::Object(out))
        }
        Value::Array(items) => {
            let out: Vec<Value> = items.iter().filter_map(clean).collect();
            (!out.is_empty()).then_some(Value::Array(out))
        }
        Value::String(s) if s.is_empty() => None,
        Value::Null => None,
        other => Some(other.clone()),
    }
}

/// `v` in RFC 8785 form: object keys sorted by their UTF-16 code units, no
/// white space, strings with the shortest escapes. Numbers are written as
/// JSON numbers; a whole number stays whole. Cards carry no fractions.
pub fn canonical(v: &Value) -> String {
    let mut out = String::new();
    write(v, &mut out);
    out
}

fn write(v: &Value, out: &mut String) {
    match v {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            out.push('{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                string(k, out);
                out.push(':');
                write(&map[k], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write(item, out);
            }
            out.push(']');
        }
        Value::String(s) => string(s, out),
        Value::Number(n) => match (n.as_i64(), n.as_u64(), n.as_f64()) {
            (Some(i), _, _) => out.push_str(&i.to_string()),
            (_, Some(u), _) => out.push_str(&u.to_string()),
            (_, _, Some(f)) if f.fract() == 0.0 && f.abs() < 1e21 => {
                out.push_str(&format!("{f:.0}"))
            }
            _ => out.push_str(&n.to_string()),
        },
        other => out.push_str(&other.to_string()),
    }
}

fn string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// The bytes a card's signature covers: the card without `signatures`,
/// cleaned and in canonical form.
pub fn payload(card: &Value) -> String {
    let mut card = card.clone();
    if let Value::Object(map) = &mut card {
        map.remove("signatures");
    }
    clean(&card).map(|c| canonical(&c)).unwrap_or_default()
}

/// The Noosphere extension's `params` on a card, if it declares it.
pub fn extension_params(card: &Value) -> Option<&Value> {
    card["capabilities"]["extensions"]
        .as_array()?
        .iter()
        .find(|e| e["uri"] == A2A_EXTENSION)
        .map(|e| &e["params"])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn canonical_sorts_and_escapes() {
        let v = json!({"b": [1, "x\ny"], "a": {"d": true, "c": null}, "é": "\u{1}"});
        assert_eq!(
            canonical(&v),
            r#"{"a":{"c":null,"d":true},"b":[1,"x\ny"],"é":"\u0001"}"#
        );
        assert_eq!(canonical(&json!(3.0)), "3");
    }

    #[test]
    fn keys_sort_by_utf16() {
        // U+1F600 is a surrogate pair from D83D, so in UTF-16 it sorts
        // before U+E000, though its UTF-8 bytes sort after.
        let v = json!({"\u{E000}": 2, "\u{1F600}": 1});
        assert_eq!(canonical(&v), "{\"\u{1F600}\":1,\"\u{E000}\":2}");
    }

    #[test]
    fn payload_leaves_out_signatures_and_empty_values() {
        let card = json!({
            "name": "a",
            "skills": [],
            "capabilities": {"extensions": [{"uri": "u", "params": {}}]},
            "signatures": [{"protected": "x", "signature": "y"}],
            "description": ""
        });
        assert_eq!(
            payload(&card),
            r#"{"capabilities":{"extensions":[{"uri":"u"}]},"name":"a"}"#
        );
    }
}
