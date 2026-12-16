//! 火山双向流式协议。首包为 JSON，后续包为 PCM，最后一包使用负序号。
use super::*;
use flate2::{Compression, read::GzDecoder, write::GzEncoder};

pub(super) fn start() -> Result<Message, &'static str> {
    let config = json!({
        "user":{"uid":"WindInput"},
        "audio":{"format":"pcm","codec":"raw","bits":16,"rate":16000,"channel":1},
        "request":{"model_name":"bigmodel","enable_itn":true,"enable_punc":true,
                   "show_utterances":true}
    });
    packet(1, config.to_string().as_bytes())
}

pub(super) fn packet(sequence: i32, data: &[u8]) -> Result<Message, &'static str> {
    let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
    gzip.write_all(data).map_err(|_| CODEC)?;
    let payload = gzip.finish().map_err(|_| CODEC)?;
    let mut bytes = if sequence == 1 {
        vec![0x11, 0x11, 0x11, 0]
    } else {
        vec![0x11, if sequence < 0 { 0x23 } else { 0x21 }, 0x01, 0]
    };
    bytes.extend(sequence.to_be_bytes());
    bytes.extend((payload.len() as u32).to_be_bytes());
    bytes.extend(payload);
    Ok(Message::binary(bytes))
}

pub(super) fn response(bytes: &[u8]) -> Result<(bool, Value), &'static str> {
    let &[version, flags, encoding, _, ..] = bytes else {
        return Err(INVALID);
    };
    if flags >> 4 == 15 {
        return Err(REJECTED);
    }
    if version >> 4 != 1 || version & 15 == 0 || flags >> 4 != 9 {
        return Err(INVALID);
    }
    let offset = usize::from(version & 15) * 4 + if flags & 1 != 0 { 4 } else { 0 };
    let (size, payload) = bytes
        .get(offset..)
        .and_then(|s| s.split_first_chunk::<4>())
        .ok_or(INVALID)?;
    if u32::from_be_bytes(*size) as usize != payload.len() {
        return Err(INVALID);
    }
    let mut decoded = Vec::new();
    let data = match encoding & 15 {
        0 => payload,
        1 => {
            GzDecoder::new(payload)
                .take(MAX_RESPONSE as u64 + 1)
                .read_to_end(&mut decoded)
                .map_err(|_| INVALID)?;
            if decoded.len() > MAX_RESPONSE {
                return Err(INVALID);
            }
            &decoded
        }
        _ => return Err(INVALID),
    };
    let body: Value = serde_json::from_slice(data).map_err(|_| INVALID)?;
    if body
        .get("code")
        .is_some_and(|code| code != 0 && code != 20000000)
    {
        return Err(REJECTED);
    }
    Ok((flags & 2 != 0, body))
}
