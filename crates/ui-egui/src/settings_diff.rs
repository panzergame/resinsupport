//! What a settings card changed, as the parameters of the command that applies it.

use serde::Serialize;
use serde_json::{Map, Value};

/// The fields that differ from `before` to `after`, `{ group: { key: value } }` over `groups`;
/// None when nothing does.
pub(crate) fn changed_fields<T: Serialize + PartialEq>(before: &T, after: &T, groups: &[&str]) -> Option<Value> {
    // Every frame a card is open, and nearly always so.
    if before == after {
        return None;
    }
    let (Ok(a), Ok(b)) = (serde_json::to_value(before), serde_json::to_value(after)) else { return None };
    let mut out = Map::new();
    for &group in groups {
        let (Some(ga), Some(gb)) = (a.get(group).and_then(Value::as_object), b.get(group).and_then(Value::as_object)) else { continue };
        let changed: Map<String, Value> = gb.iter().filter(|(k, v)| ga.get(*k) != Some(*v)).map(|(k, v)| (k.clone(), v.clone())).collect();
        if !changed.is_empty() {
            out.insert(group.into(), Value::Object(changed));
        }
    }
    (!out.is_empty()).then_some(Value::Object(out))
}
