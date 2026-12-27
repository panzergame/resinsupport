//! Merging a `*.configure` command's parameters, `{ group: { key: value } }`, into settings: what
//! the print configuration and the support settings share.

use std::borrow::Cow;

use serde_json::{Map, Value};

use crate::{EngineError, Result};

/// Why one field was not set.
pub(crate) enum FieldError {
    /// No such field: a typo in parameters, a field from another version in stored settings.
    Unknown,
    Bad(String),
}

/// A command's parameters as an object, empty when there are none.
pub(crate) fn params_object(p: &Value) -> Result<Cow<'_, Map<String, Value>>> {
    match p {
        Value::Null => Ok(Cow::Owned(Map::new())),
        Value::Object(o) => Ok(Cow::Borrowed(o)),
        _ => Err(EngineError::BadParams("parameters must be an object".into())),
    }
}

/// Hand every field `o` gives in `groups` to `set` as (group, key, value), stopping at the first
/// it refuses. Other keys of `o` are the caller's to check.
pub(crate) fn merge_groups(
    o: &Map<String, Value>,
    groups: &[&str],
    mut set: impl FnMut(&str, &str, &Value) -> std::result::Result<(), FieldError>,
) -> Result<()> {
    for group in groups {
        match o.get(*group) {
            None | Some(Value::Null) => {}
            Some(Value::Object(fields)) => {
                for (key, v) in fields {
                    set(group, key, v).map_err(|e| match e {
                        FieldError::Unknown => EngineError::BadParams(format!("unknown setting `{group}.{key}`")),
                        FieldError::Bad(why) => EngineError::BadParams(why),
                    })?;
                }
            }
            Some(_) => return Err(EngineError::BadParams(format!("`{group}` must be an object of settings"))),
        }
    }
    Ok(())
}
