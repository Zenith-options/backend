use serde::{Deserialize, Serialize};

/// Cursor used to paginate list endpoints.
///
/// `total` is optional for backward compatibility: cursors issued before
/// totals were embedded in the cursor will decode with `total: None` and
/// callers should fall back to running the count query.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListCursor {
    pub offset: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
}

impl ListCursor {
    pub fn new(offset: i64, total: Option<i64>) -> Self {
        Self { offset, total }
    }

    /// Returns the total carried by this cursor, if any.
    pub fn total(&self) -> Option<i64> {
        self.total
    }
}

/// Encode a cursor into an opaque string.
pub fn encode_cursor(cursor: &ListCursor) -> String {
    let json = serde_json::to_vec(cursor).expect("cursor serialization cannot fail");
    base64_encode(&json)
}

/// Decode a cursor from an opaque string.
///
/// Old cursors that lack a `total` field decode successfully with
/// `total: None`, allowing callers to fall back to the count query.
pub fn decode_cursor(raw: &str) -> Option<ListCursor> {
    let bytes = base64_decode(raw)?;
    serde_json::from_slice(&bytes).ok()
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((input.len() + 2) / 3 * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        }
    }
    out
}

fn base64_decode(input: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'-' => Some(62),
            b'_' => Some(63),
            _ => None,
        }
    }
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    let mut i = 0;
    while i < bytes.len() {
        let c0 = val(bytes[i])?;
        let c1 = val(*bytes.get(i + 1)?)?;
        let c2 = bytes.get(i + 2).and_then(|&b| val(b));
        let c3 = bytes.get(i + 3).and_then(|&b| val(b));
        let n = (c0 << 18) | (c1 << 12) | (c2.unwrap_or(0) << 6) | c3.unwrap_or(0);
        out.push(((n >> 16) & 0xff) as u8);
        if c2.is_some() {
            out.push(((n >> 8) & 0xff) as u8);
        }
        if c3.is_some() {
            out.push((n & 0xff) as u8);
        }
        i += 4;
    }
    Some(out)
}
