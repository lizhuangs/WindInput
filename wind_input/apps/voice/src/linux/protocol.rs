use super::account::Account;
use anyhow::{Result, ensure};
use prost::Message;
use serde_json::{Value, json};

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;

#[derive(Message)]
pub struct Request {
    #[prost(string, tag = "2")]
    token: String,
    #[prost(string, tag = "3")]
    service: String,
    #[prost(string, tag = "5")]
    action: String,
    #[prost(string, tag = "6")]
    metadata: String,
    #[prost(bytes, tag = "7")]
    audio: Vec<u8>,
    #[prost(string, tag = "8")]
    id: String,
    #[prost(uint32, tag = "9")]
    state: u32,
}

#[derive(Message)]
pub struct Reply {
    #[prost(string, tag = "4")]
    pub event: String,
    #[prost(uint64, tag = "5")]
    pub status: u64,
    #[prost(string, tag = "6")]
    pub reason: String,
    #[prost(bytes, tag = "7")]
    pub data: Vec<u8>,
}

impl Request {
    pub fn control(id: &str, account: &Account, action: &str) -> Self {
        let mut request = Self {
            token: account.token.clone(),
            service: "ASR".into(),
            action: action.into(),
            id: id.into(),
            ..Self::default()
        };
        if action == "StartSession" {
            request.metadata = json!({
                "audio_info":{"channel":1, "format":"speech_opus", "sample_rate":16000},
                "enable_punctuation":true, "enable_speech_rejection":false,
                "extra":{"app_name":"com.android.chrome", "cell_compress_rate":8,
                    "did":account.device_id, "enable_asr_threepass":true,
                    "enable_asr_twopass":true, "input_mode":"tool"}
            })
            .to_string();
        }
        request
    }

    pub fn audio(id: &str, audio: &[u8], timestamp: u64, index: usize, last: bool) -> Self {
        Self {
            service: "ASR".into(),
            action: "TaskRequest".into(),
            id: id.into(),
            metadata: json!({"extra":{}, "timestamp_ms":timestamp}).to_string(),
            audio: audio.to_vec(),
            state: if index == 0 {
                1
            } else if last {
                9
            } else {
                3
            },
            ..Self::default()
        }
    }
}

#[derive(Default)]
struct Segment {
    prefix: String,
    draft: String,
    start: Option<f64>,
    end: Option<f64>,
    confirmed: bool,
    reviewed: bool,
}

fn append(output: &mut String, text: &str) {
    if output.ends_with(|c: char| c.is_ascii_alphanumeric())
        && text.starts_with(|c: char| c.is_ascii_alphanumeric())
    {
        output.push(' ');
    }
    output.push_str(text);
}

impl Segment {
    fn update(&mut self, part: &Value, text: &str, confirmed: bool, reviewed: bool) {
        if (self.reviewed && !reviewed) || (self.confirmed && !confirmed) {
            return;
        }
        let start = part["start_time"].as_f64();
        // 长句切窗会复用段号，前窗只有临时稿。起点须移到旧窗口末尾附近，
        // 容忍边界回调一秒；同一窗口的改字、缩句仍直接替换。
        if let (Some(first), Some(last), Some(next)) = (self.start, self.end, start)
            && next > first + 1.0
            && next >= last - 1.0
            && !text.starts_with(&self.draft)
        {
            append(&mut self.prefix, &self.draft);
        }
        self.start = start;
        self.end = part["end_time"].as_f64();
        self.draft = text.to_owned();
        self.confirmed = confirmed;
        self.reviewed = reviewed;
    }
}

#[derive(Default)]
pub struct Transcript {
    pub received: bool,
    pub text: String,
    pub preview: String,
    segments: std::collections::BTreeMap<u64, Segment>,
}

impl Transcript {
    pub fn update(&mut self, data: &[u8]) -> Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        let response: Value = serde_json::from_slice(data)?;
        let Some(results) = response["results"].as_array() else {
            return Ok(());
        };
        for part in results {
            let Some(text) = part["text"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            ensure!(!text.chars().any(char::is_control));
            self.received = true;
            let reviewed = part["extra"]["nonstream_result"] == true;
            let confirmed =
                reviewed || (part["is_interim"] == false && part["is_vad_finished"] == true);
            if let Some(index) = part["index"].as_u64() {
                self.segments
                    .entry(index)
                    .or_default()
                    .update(part, text, confirmed, reviewed);
            } else if confirmed {
                // 无段号的旧格式兼容累计整句与增量确认。
                if text.starts_with(&self.text) {
                    self.text = text.to_owned();
                } else if !self.text.ends_with(text) {
                    append(&mut self.text, text);
                }
            }
        }
        if self.segments.is_empty() {
            self.preview.clone_from(&self.text);
        } else {
            self.preview.clear();
            for segment in self.segments.values() {
                append(&mut self.preview, &segment.prefix);
                append(&mut self.preview, &segment.draft);
            }
            if self.segments.values().all(|s| s.confirmed) {
                self.text.clone_from(&self.preview);
            } else {
                self.text.clear();
            }
        }
        ensure!(self.preview.len() <= 65536);
        Ok(())
    }
}
