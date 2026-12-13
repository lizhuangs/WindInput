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
pub struct Transcript {
    pub received: bool,
    pub text: String,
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
            self.received = true;
            if part["extra"]["nonstream_result"] != true
                && !(part["is_interim"] == false && part["is_vad_finished"] == true)
            {
                continue;
            }
            ensure!(!text.chars().any(char::is_control));
            if text.starts_with(&self.text) {
                self.text = text.to_owned();
            } else if !self.text.ends_with(text) {
                if self.text.ends_with(|c: char| c.is_ascii_alphanumeric())
                    && text.starts_with(|c: char| c.is_ascii_alphanumeric())
                {
                    self.text.push(' ');
                }
                self.text.push_str(text);
            }
            ensure!(self.text.len() <= 65536);
        }
        Ok(())
    }
}
