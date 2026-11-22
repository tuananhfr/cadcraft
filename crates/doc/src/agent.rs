//! What pi-core's assistant keeps in a drawing: the drawing key that ties its chats to the file,
//! and the named regions it drew in.

use serde::{Deserialize, Serialize};

/// The drawing's AI data, saved with the file (the `CADCRAFT_AGENT` XRECORD).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AgentData {
    /// 32 lowercase hex digits; the same after save, reopen and SAVEAS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<AgentRegion>,
}

/// A named part of the drawing the assistant drew in (a floor, a detail), in drawing units.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentRegion {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    pub origin: [f64; 2],
    pub size: [f64; 2],
}

impl AgentData {
    /// No key and no regions: nothing to save.
    pub fn is_empty(&self) -> bool {
        self.key.is_none() && self.regions.is_empty()
    }
}

/// Exactly 32 lowercase hex digits.
pub fn valid_agent_key(key: &str) -> bool {
    key.len() == 32 && key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}
