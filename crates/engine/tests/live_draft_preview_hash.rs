//! Live Draft v1: `preview_hash` reproduces pi-core's golden vectors byte for byte
//! (`data/preview-hash-vectors.json`, a copy of pi-core's
//! `docs/superpowers/specs/command-contract-v1/preview-hash-vectors.json`).
#![allow(clippy::unwrap_used)]

use cadcraft_engine::live_draft::{canonical, preview_hash};
use serde_json::Value;

fn strings(case: &Value, key: &str) -> Vec<String> {
    case[key].as_array().unwrap().iter().map(|id| id.as_str().unwrap().to_owned()).collect()
}

#[test]
fn preview_hash_matches_every_golden_vector() {
    let vectors: Value = serde_json::from_str(include_str!("data/preview-hash-vectors.json")).unwrap();
    assert_eq!(vectors["version"], 1);
    let cases = vectors["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 4);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let text = |key: &str| case[key].as_str().unwrap().to_owned();
        let (model, base, revision) = (text("model"), text("base"), text("revision"));
        let (added, changed, removed) = (strings(case, "added"), strings(case, "changed"), strings(case, "removed"));
        assert_eq!(canonical(&model, &base, &revision, &added, &changed, &removed), text("canonical"), "{name}: canonical JSON");
        assert_eq!(preview_hash(&model, &base, &revision, &added, &changed, &removed), text("preview_hash"), "{name}: hash");
    }
}
