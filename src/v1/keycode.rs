use crate::error::{DbError, Result};
use crate::value::Value;

pub const MAX_KEY_LEN: usize = 1024;

const TAG_NULL: u8 = 0x00;
const TAG_FALSE: u8 = 0x01;
const TAG_TRUE: u8 = 0x02;
const TAG_BIGINT: u8 = 0x03;
const TAG_TEXT: u8 = 0x04;

const BIGINT_FLIP: u64 = 0x8000_0000_0000_0000;

/// Encode a composite key as order-preserving, prefix-independent bytes.
///
/// Every value is encoded with a self-delimiting representation, so byte-wise
/// lexicographic order of the concatenation equals the lexicographic order of
/// the value sequence (`storage-format.md` §6).
pub fn encode_key(values: &[Value]) -> Vec<u8> {
    let mut out = Vec::new();
    for value in values {
        encode_value(value, &mut out);
    }
    out
}

fn encode_value(value: &Value, out: &mut Vec<u8>) {
    match value {
        Value::Null => out.push(TAG_NULL),
        Value::Boolean(false) => out.push(TAG_FALSE),
        Value::Boolean(true) => out.push(TAG_TRUE),
        Value::BigInt(v) => {
            out.push(TAG_BIGINT);
            let flipped = (*v as u64) ^ BIGINT_FLIP;
            out.extend_from_slice(&flipped.to_be_bytes());
        }
        Value::Text(s) => {
            out.push(TAG_TEXT);
            for byte in s.as_bytes() {
                if *byte == 0x00 {
                    out.push(0x00);
                    out.push(0xFF);
                } else {
                    out.push(*byte);
                }
            }
            out.push(0x00);
        }
    }
}

/// Decode a composite key previously produced by [`encode_key`].
///
/// Illegal tag bytes, truncated integers and unterminated text are invariant
/// violations of the in-memory path and return `DbError::Internal` (page-level
/// corruption is reported separately as `PageCorrupted` by the pager).
pub fn decode_key(bytes: &[u8]) -> Result<Vec<Value>> {
    let mut values = Vec::new();
    let mut pos = 0usize;
    while pos < bytes.len() {
        let tag = bytes[pos];
        pos += 1;
        match tag {
            TAG_NULL => values.push(Value::Null),
            TAG_FALSE => values.push(Value::Boolean(false)),
            TAG_TRUE => values.push(Value::Boolean(true)),
            TAG_BIGINT => {
                if bytes.len() - pos < 8 {
                    return Err(DbError::Internal(
                        "truncated BIGINT in encoded key".to_string(),
                    ));
                }
                let mut raw = [0u8; 8];
                raw.copy_from_slice(&bytes[pos..pos + 8]);
                pos += 8;
                let flipped = u64::from_be_bytes(raw);
                values.push(Value::BigInt((flipped ^ BIGINT_FLIP) as i64));
            }
            TAG_TEXT => {
                let mut text = Vec::new();
                let terminated = loop {
                    if pos >= bytes.len() {
                        break false;
                    }
                    let byte = bytes[pos];
                    pos += 1;
                    if byte == 0x00 {
                        if pos < bytes.len() && bytes[pos] == 0xFF {
                            // Escaped embedded NUL.
                            text.push(0x00);
                            pos += 1;
                        } else {
                            break true; // terminator
                        }
                    } else {
                        text.push(byte);
                    }
                };
                if !terminated {
                    return Err(DbError::Internal(
                        "unterminated TEXT in encoded key".to_string(),
                    ));
                }
                let text = String::from_utf8(text).map_err(|err| {
                    DbError::Internal(format!("invalid UTF-8 in encoded TEXT: {err}"))
                })?;
                values.push(Value::Text(text));
            }
            other => {
                return Err(DbError::Internal(format!(
                    "illegal key encoding tag {other:#04x}"
                )));
            }
        }
    }
    Ok(values)
}