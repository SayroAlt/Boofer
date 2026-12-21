//! The contract's JSON examples are the code's: each ```json <Type> block of
//! docs/boofer-next-contract.md must deserialize into that Rust type (unknown keys refused)
//! and serialize back to the same JSON (same keys, same casing, nulls present).

use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;

use super::error::BooferError;
use super::types::*;

const CONTRACT: &str = include_str!("../../../docs/boofer-next-contract.md");

fn examples() -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut lines = CONTRACT.lines();
    while let Some(line) = lines.next() {
        if let Some(name) = line.trim().strip_prefix("```json ") {
            let body: Vec<&str> = lines.by_ref().take_while(|l| l.trim() != "```").collect();
            out.push((name.trim().to_string(), body.join("\n")));
        }
    }
    out
}

fn round_trip<T: Serialize + DeserializeOwned>(name: &str, json: &str) {
    let original: Value = serde_json::from_str(json).unwrap_or_else(|e| panic!("{name}: the example is not JSON: {e}"));
    let typed: T = serde_json::from_value(original.clone()).unwrap_or_else(|e| panic!("{name}: does not match the Rust type: {e}"));
    let back = serde_json::to_value(&typed).unwrap();
    assert_eq!(back, original, "{name}: serializing gives other JSON");
}

#[test]
fn every_contract_example_matches_the_code() {
    let all = examples();
    assert!(all.len() >= 20, "found {} examples", all.len());
    for (name, json) in &all {
        match name.as_str() {
            "ContractInfo" => round_trip::<ContractInfo>(name, json),
            "ConnectorInfo" => round_trip::<ConnectorInfo>(name, json),
            "ModelInfo" => round_trip::<ModelInfo>(name, json),
            "EnhanceRequest" => round_trip::<EnhanceRequest>(name, json),
            "EnhanceResult" => round_trip::<EnhanceResult>(name, json),
            "EnhanceProviderInfo" => round_trip::<EnhanceProviderInfo>(name, json),
            "AgentActivity" => round_trip::<AgentActivity>(name, json),
            "RunSpec" => round_trip::<RunSpec>(name, json),
            "Run" => round_trip::<Run>(name, json),
            "Mission" => round_trip::<Mission>(name, json),
            "BusMessage" => round_trip::<BusMessage>(name, json),
            "LimitWarning" => round_trip::<LimitWarning>(name, json),
            "Conversation" => round_trip::<Conversation>(name, json),
            "Message" => round_trip::<Message>(name, json),
            "MessageDelta" => round_trip::<MessageDelta>(name, json),
            "ImportCandidate" => round_trip::<ImportCandidate>(name, json),
            "ExportResult" => round_trip::<ExportResult>(name, json),
            "SearchHit" => round_trip::<SearchHit>(name, json),
            "Approval" => round_trip::<Approval>(name, json),
            "NextConfig" => round_trip::<NextConfig>(name, json),
            "BooferError" => round_trip::<BooferError>(name, json),
            other => panic!("the contract has an example of {other}, which no test checks"),
        }
    }
}

#[test]
fn the_documented_defaults_are_the_codes() {
    let doc = examples().into_iter().find(|(n, _)| n == "NextConfig").unwrap().1;
    assert_eq!(serde_json::from_str::<Value>(&doc).unwrap(), serde_json::to_value(NextConfig::default()).unwrap());
    assert!(CONTRACT.contains(&format!("(v{})", super::CONTRACT_VERSION)));
}

#[test]
fn every_documented_command_is_registered() {
    let lib = include_str!("../lib.rs");
    let mut documented = Vec::new();
    for line in CONTRACT.lines() {
        if let Some(rest) = line.strip_prefix("| `") {
            if let Some(name) = rest.split('`').next().filter(|n| n.chars().all(|c| c.is_ascii_lowercase() || c == '_') && n.contains('_')) {
                documented.push(name.to_string());
            }
        }
    }
    documented.push("next_contract_info".into());
    assert!(documented.len() >= 35, "{documented:?}");
    for name in documented {
        assert!(lib.contains(&format!("next::commands::{name},")), "{name} is documented but not registered in lib.rs");
    }
}
