use crate::error::Result;
use crate::value::Value;

pub const MAX_KEY_LEN: usize = 1024;

pub fn encode_key(_values: &[Value]) -> Vec<u8> {
    todo!("A3: Null=00 Bool=01/02 BigInt=03+翻转符号 big-endian Text=04+转义+00 终止")
}

pub fn decode_key(_bytes: &[u8]) -> Result<Vec<Value>> {
    todo!("A3: 非法标签/未终止文本报 Internal")
}