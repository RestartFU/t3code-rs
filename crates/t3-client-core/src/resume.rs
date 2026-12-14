use serde_json::Value;

fn item_sequence(item: &Value) -> Option<(u64, bool)> {
    if let Some(sequence) = item
        .pointer("/snapshot/snapshotSequence")
        .and_then(Value::as_u64)
    {
        return Some((sequence, true));
    }
    if item.get("kind").and_then(Value::as_str) == Some("snapshot") {
        return item
            .get("snapshotSequence")
            .and_then(Value::as_u64)
            .map(|sequence| (sequence, true));
    }
    item.get("sequence")
        .or_else(|| item.get("throughSequence"))
        .and_then(Value::as_u64)
        .map(|sequence| (sequence, false))
}

pub fn advance(current: Option<u64>, items: &[Value]) -> Option<u64> {
    items
        .iter()
        .fold(current, |current, item| match item_sequence(item) {
            Some((sequence, true)) => Some(sequence),
            Some((sequence, false)) => Some(current.map_or(sequence, |at| at.max(sequence))),
            None => current,
        })
}

#[cfg(test)]
mod tests {
    use super::advance;
    use serde_json::json;

    #[test]
    fn snapshots_reset_and_events_raise_the_sequence() {
        let shell = [
            json!({ "kind": "snapshot", "snapshot": { "snapshotSequence": 7 } }),
            json!({ "kind": "thread.updated", "sequence": 9 }),
            json!({ "kind": "synchronized", "throughSequence": 8 }),
        ];
        assert_eq!(advance(Some(40), &shell), Some(9));
        let thread = [
            json!({ "kind": "snapshot", "snapshotSequence": 3 }),
            json!({ "kind": "synchronized" }),
        ];
        assert_eq!(advance(None, &thread), Some(3));
        assert_eq!(
            advance(Some(5), &[json!({ "kind": "cursor", "sequence": 4 })]),
            Some(5)
        );
    }
}
