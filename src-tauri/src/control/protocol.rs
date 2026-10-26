// Define the local control envelopes, handshake metadata and bounded frame encoding.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const MAX_FRAME: usize = 1024 * 1024;
pub const MAX_RESPONSE: usize = 16 * 1024 * 1024;
const RESPONSE_CHUNK: usize = 256 * 1024;

/// Response chunks share a request ID and may interleave with other responses.
/// Framing remains bounded; large, explicitly requested originals are not cut off.
pub struct ResponseFrames {
    bytes: Vec<u8>,
    id: Value,
    offset: usize,
}
impl ResponseFrames {
    pub fn new(value: &Value) -> io::Result<Self> {
        let bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
        if bytes.len() > MAX_RESPONSE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Response exceeds content limit",
            ));
        }
        Ok(Self {
            bytes,
            id: value["id"].clone(),
            offset: 0,
        })
    }
    pub fn chunked(&self) -> bool {
        self.bytes.len() > MAX_FRAME
    }
    pub fn next(&mut self) -> Option<Value> {
        if self.offset >= self.bytes.len() {
            return None;
        }
        if !self.chunked() {
            self.offset = self.bytes.len();
            return serde_json::from_slice(&self.bytes).ok();
        }
        let start = self.offset;
        self.offset = (start + RESPONSE_CHUNK).min(self.bytes.len());
        Some(
            serde_json::json!({"jsonrpc":"2.0","id":self.id,"chunk":{"index":start/RESPONSE_CHUNK,"total":self.bytes.len().div_ceil(RESPONSE_CHUNK),"bytes":self.bytes.len(),"encoding":"hex","data":hex::encode(&self.bytes[start..self.offset])}}),
        )
    }
}

#[derive(Default)]
pub struct ResponseDecoder {
    partial: std::collections::HashMap<String, (usize, usize, Vec<u8>)>,
    reserved: usize,
}
impl ResponseDecoder {
    pub fn accept(&mut self, value: Value) -> Result<Option<Value>, String> {
        let key = value["id"].to_string();
        if let Some(chunk) = value.get("chunk") {
            let invalid = || "Invalid chunked response".to_owned();
            let index = chunk["index"].as_u64().ok_or_else(invalid)? as usize;
            let total = chunk["total"].as_u64().ok_or_else(invalid)? as usize;
            let bytes = chunk["bytes"].as_u64().ok_or_else(invalid)? as usize;
            let encoded = chunk["data"].as_str().ok_or_else(invalid)?;
            if bytes <= MAX_FRAME
                || bytes > MAX_RESPONSE
                || total != bytes.div_ceil(RESPONSE_CHUNK)
                || index >= total
                || chunk["encoding"] != "hex"
                || encoded.len() > RESPONSE_CHUNK * 2
            {
                return Err(invalid());
            }
            if index == 0 {
                if self.partial.contains_key(&key) || self.reserved + bytes > MAX_RESPONSE * 2 {
                    return Err("Chunked response capacity reached".into());
                }
                self.reserved += bytes;
                self.partial
                    .insert(key.clone(), (bytes, 0, Vec::with_capacity(bytes)));
            }
            let (expected, next, buffer) = self.partial.get_mut(&key).ok_or_else(invalid)?;
            if *expected != bytes || *next != index {
                return Err(invalid());
            }
            let decoded = hex::decode(encoded).map_err(|_| invalid())?;
            let expected_length = RESPONSE_CHUNK.min(bytes - index * RESPONSE_CHUNK);
            if decoded.len() != expected_length {
                return Err(invalid());
            }
            buffer.extend(decoded);
            *next += 1;
            if index + 1 < total {
                return Ok(None);
            }
            let (size, _, buffer) = self.partial.remove(&key).ok_or_else(invalid)?;
            self.reserved -= size;
            let decoded: Value = serde_json::from_slice(&buffer).map_err(|_| invalid())?;
            if decoded["id"] != value["id"] || decoded["jsonrpc"] != "2.0" {
                return Err(invalid());
            }
            Ok(Some(decoded))
        } else {
            if let Some((bytes, _, _)) = self.partial.remove(&key) {
                self.reserved -= bytes;
                if value.get("error").is_none() {
                    return Err("Incomplete chunked response".into());
                }
            }
            Ok(Some(value))
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub jsonrpc: String,
    pub id: Value,
    pub method: String,
    #[serde(default)]
    pub params: Value,
    pub request_key: Option<String>,
    pub expected_revision: Option<u64>,
}

impl Request {
    pub fn validate(&self) -> Result<(), RpcError> {
        if self.jsonrpc != "2.0"
            || !(self.id.is_string() || self.id.is_i64() || self.id.is_u64())
            || self.method.is_empty()
            || self.method.len() > 128
            || self.method.chars().any(char::is_control)
            || !(self.params.is_null() || self.params.is_object())
            || self.request_key.as_ref().is_some_and(|key| {
                key.is_empty() || key.len() > 128 || key.chars().any(char::is_control)
            })
        {
            return Err(RpcError::new("invalid_request", "Invalid control request"));
        }
        Ok(())
    }
}

#[derive(Debug, Serialize)]
pub struct RpcError {
    pub code: &'static str,
    pub message: &'static str,
}
impl RpcError {
    pub fn new(code: &'static str, message: &'static str) -> Self {
        Self { code, message }
    }
}

/// Clean EOF is allowed between frames. Partial headers/bodies are protocol errors.
pub async fn read<R: AsyncRead + Unpin>(reader: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut header = [0u8; 4];
    if reader.read(&mut header[..1]).await? == 0 {
        return Ok(None);
    }
    reader.read_exact(&mut header[1..]).await?;
    let length = u32::from_be_bytes(header) as usize;
    if length == 0 || length > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid frame length",
        ));
    }
    let mut bytes = vec![0; length];
    reader.read_exact(&mut bytes).await?;
    Ok(Some(bytes))
}

pub async fn write<W: AsyncWrite + Unpin>(writer: &mut W, value: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    if bytes.is_empty() || bytes.len() > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Response exceeds frame limit",
        ));
    }
    writer
        .write_all(&(bytes.len() as u32).to_be_bytes())
        .await?;
    writer.write_all(&bytes).await?;
    writer.flush().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn large_unicode_responses_interleave_without_crossing_request_ids() {
        let original = json!({"jsonrpc":"2.0","id":7,"result":{"body":"原文🙂".repeat(140000)}});
        let mut frames = ResponseFrames::new(&original).unwrap();
        assert!(frames.chunked());
        let mut decoder = ResponseDecoder::default();
        let mut result = None;
        while let Some(frame) = frames.next() {
            assert!(serde_json::to_vec(&frame).unwrap().len() <= MAX_FRAME);
            let value = decoder.accept(frame).unwrap();
            if value.is_some() {
                result = value;
            }
            assert_eq!(
                decoder
                    .accept(json!({"jsonrpc":"2.0","id":8,"result":true}))
                    .unwrap()
                    .unwrap()["id"],
                8
            );
        }
        assert_eq!(result.unwrap(), original);
        assert_eq!(decoder.reserved, 0);
    }
    #[test]
    fn chunk_errors_discard_partial_content_and_bad_order_is_rejected() {
        let original = json!({"jsonrpc":"2.0","id":9,"result":"x".repeat(MAX_FRAME+1)});
        let mut frames = ResponseFrames::new(&original).unwrap();
        let first = frames.next().unwrap();
        let mut decoder = ResponseDecoder::default();
        assert!(decoder.accept(first.clone()).unwrap().is_none());
        let failure = json!({"jsonrpc":"2.0","id":9,"error":{"code":"history_locked"}});
        assert_eq!(decoder.accept(failure.clone()).unwrap(), Some(failure));
        assert_eq!(decoder.reserved, 0);
        assert!(decoder.accept(frames.next().unwrap()).is_err());
        let mut decoder = ResponseDecoder::default();
        decoder.accept(first.clone()).unwrap();
        assert!(decoder.accept(first).is_err());
    }
    #[tokio::test]
    async fn fragmented_frames_and_clean_eof() {
        let (mut tx, mut rx) = tokio::io::duplex(8);
        let worker = tokio::spawn(async move {
            write(&mut tx, &json!({"id":1,"result":"fixture"}))
                .await
                .unwrap();
        });
        let bytes = read(&mut rx).await.unwrap().unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&bytes).unwrap()["result"],
            "fixture"
        );
        worker.await.unwrap();
        assert!(read(&mut rx).await.unwrap().is_none());
    }
    #[tokio::test]
    async fn oversized_and_truncated_frames_are_rejected() {
        for bytes in [
            vec![0, 0, 0, 0],
            ((MAX_FRAME + 1) as u32).to_be_bytes().to_vec(),
            vec![0, 0],
            vec![0, 0, 0, 4, b'{'],
        ] {
            assert!(read(&mut bytes.as_slice()).await.is_err());
        }
    }
    #[test]
    fn clients_cannot_claim_roles_or_send_unbounded_keys() {
        assert!(serde_json::from_value::<Request>(
            json!({"jsonrpc":"2.0","id":1,"method":"status","role":"owner"})
        )
        .is_err());
        for id in [json!(null), json!(false), json!([])] {
            let request: Request =
                serde_json::from_value(json!({"jsonrpc":"2.0","id":id,"method":"status"})).unwrap();
            assert!(request.validate().is_err());
        }
    }
}
