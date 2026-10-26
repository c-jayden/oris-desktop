// Store derived reading points with references back to their supporting source facts.
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Reading {
    pub version: String,
    pub key: String,
    pub language: String,
    pub state: String,
    pub token: Option<String>,
    pub started_at: Option<i64>,
    pub error: Option<String>,
    pub points: Vec<ReadingPoint>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadingPoint {
    pub topic: String,
    pub summary: String,
    pub evidence: Vec<usize>,
}
pub const VERSION: &str = "reading-v1";
