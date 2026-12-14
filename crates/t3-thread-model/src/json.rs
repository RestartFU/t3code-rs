use std::fmt;

use serde_json::{Map, Value};
use t3_shell_model::iso;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodeError(pub String);

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DecodeError {}

pub type Decoded<T> = Result<T, DecodeError>;

pub(crate) fn expected<T>(key: &str, what: &str) -> Decoded<T> {
    Err(DecodeError(format!("{key}: expected {what}")))
}

pub(crate) fn object<'a>(value: &'a Value, key: &str) -> Decoded<&'a Map<String, Value>> {
    value
        .as_object()
        .map_or_else(|| expected(key, "an object"), Ok)
}

pub(crate) fn req_str(value: &Value, key: &str) -> Decoded<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map_or_else(|| expected(key, "a string"), |s| Ok(s.to_owned()))
}

pub(crate) fn req_u64(value: &Value, key: &str) -> Decoded<u64> {
    value
        .get(key)
        .and_then(Value::as_u64)
        .map_or_else(|| expected(key, "a non-negative integer"), Ok)
}

pub(crate) fn req_array<'a>(value: &'a Value, key: &str) -> Decoded<&'a Vec<Value>> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map_or_else(|| expected(key, "an array"), Ok)
}

/// `obj[key]` as a string, treating null and absence alike.
pub fn s<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

pub fn id(value: &Value) -> Option<&str> {
    s(value, "id")
}

pub fn kind(value: &Value) -> &str {
    s(value, "type").unwrap_or("")
}

pub fn status(value: &Value) -> &str {
    s(value, "status").unwrap_or("")
}

pub fn u(value: &Value, key: &str) -> Option<u64> {
    value.get(key).and_then(Value::as_u64)
}

pub fn i(value: &Value, key: &str) -> Option<i64> {
    value.get(key).and_then(Value::as_i64)
}

pub fn is_true(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool) == Some(true)
}

pub fn has(value: &Value, key: &str) -> bool {
    value.get(key).is_some()
}

/// Present and not null.
pub fn present(value: &Value, key: &str) -> bool {
    value.get(key).is_some_and(|v| !v.is_null())
}

pub fn arr<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

pub fn ordinal(value: &Value) -> i64 {
    i(value, "ordinal").unwrap_or(0)
}

pub fn run_id(value: &Value) -> Option<&str> {
    s(value, "runId")
}

pub fn ms(value: &Value, key: &str) -> Option<i64> {
    s(value, key).and_then(iso::parse)
}

/// `DateTime.formatIso` of a wire timestamp; a string that does not parse is kept as sent.
pub fn iso_of(value: &Value, key: &str) -> Option<String> {
    let raw = s(value, key)?;
    Some(iso::parse(raw).map_or_else(|| raw.to_owned(), iso::format))
}

pub fn set(value: &mut Value, key: &str, field: Value) {
    if let Some(obj) = value.as_object_mut() {
        obj.insert(key.to_owned(), field);
    }
}

pub fn remove(value: &mut Value, key: &str) {
    if let Some(obj) = value.as_object_mut() {
        obj.remove(key);
    }
}

pub fn with(value: &Value, key: &str, field: Value) -> Value {
    let mut next = value.clone();
    set(&mut next, key, field);
    next
}

pub fn trimmed(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|s| !s.is_empty())
}

/// Replaces the entity with the same `id`, or appends it.
pub fn upsert(items: &mut Vec<Value>, item: Value) {
    match items
        .iter()
        .position(|candidate| id(candidate) == id(&item))
    {
        Some(index) => items[index] = item,
        None => items.push(item),
    }
}

pub fn date_parse(value: &str) -> Option<i64> {
    iso::parse(value)
}
