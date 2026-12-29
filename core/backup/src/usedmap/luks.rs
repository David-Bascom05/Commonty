// LUKS1 and LUKS2 headers: everything before the data segment (both binary
// headers, the JSON area, the key slots) is kept raw, so the container comes
// back with its UUID and key slots; the content is read through the opened
// mapping and mapped one layer down.

use super::{be16, be32, be64, cstr};
use crate::bytes::ReadAt;
use crate::{corrupt, Result};

#[derive(Debug, Clone)]
pub struct Header {
    pub version: u16,
    pub uuid: String,
    pub label: String,
    pub cipher: String,
    // where the encrypted data starts, in bytes
    pub data_offset: u64,
}

pub fn header(dev: &dyn ReadAt) -> Result<Header> {
    let h = dev.read_vec(0, 4096)?;
    if &h[0..6] != b"LUKS\xba\xbe" {
        return corrupt("LUKS magic");
    }
    let version = be16(&h, 6);
    match version {
        1 => Ok(Header {
            version,
            cipher: format!("{}-{}", cstr(&h[8..40]), cstr(&h[40..72])),
            data_offset: be32(&h, 104) as u64 * 512,
            uuid: cstr(&h[168..208]),
            label: String::new(),
        }),
        2 => {
            let hdr_size = be64(&h, 8);
            if !(4096 * 4..=4 << 20).contains(&hdr_size) {
                return corrupt("LUKS2 header size");
            }
            let json = dev.read_vec(4096, (hdr_size - 4096) as usize)?;
            let end = json.iter().position(|&c| c == 0).unwrap_or(json.len());
            let v: serde_json::Value = serde_json::from_slice(&json[..end]).or_else(|_| corrupt("LUKS2 JSON area"))?;
            let segments = v.get("segments").and_then(|s| s.as_object()).ok_or_else(|| crate::Error::Corrupt("LUKS2 segments".into()))?;
            let mut data_offset = u64::MAX;
            let mut cipher = String::new();
            for s in segments.values() {
                let o = s.get("offset").and_then(|o| o.as_str()).and_then(|o| o.parse::<u64>().ok()).ok_or_else(|| crate::Error::Corrupt("LUKS2 segment offset".into()))?;
                if o < data_offset {
                    data_offset = o;
                    cipher = s.get("encryption").and_then(|e| e.as_str()).unwrap_or_default().to_string();
                }
            }
            if data_offset == u64::MAX || data_offset < hdr_size * 2 {
                return corrupt("LUKS2 data segment overlaps its header");
            }
            Ok(Header { version, uuid: cstr(&h[168..208]), label: cstr(&h[24..72]), cipher, data_offset })
        }
        _ => corrupt("LUKS version"),
    }
}
