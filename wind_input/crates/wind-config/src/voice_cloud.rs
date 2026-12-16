//! 云听写凭据只在本机保存，不进入 Config、RPC、配置同步或诊断日志。
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;

pub const FILE: &str = "voice-cloud.json";
pub const VOLC_URL: &str = "wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async";
pub const ALI_URL: &str = "wss://dashscope.aliyuncs.com/api-ws/v1/inference";
pub const VOLC_RESOURCE: &str = "volc.seedasr.sauc.duration";
pub const ALI_MODEL: &str = "fun-asr-realtime";

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    Volc,
    Aliyun,
}

#[derive(Serialize, Deserialize)]
pub struct CloudVoice {
    pub engine: Engine,
    pub endpoint: String,
    pub api_key: String,
    #[serde(default)]
    pub app_id: String,
    pub model: String,
}

impl CloudVoice {
    pub fn load(dir: &Path) -> std::io::Result<Self> {
        use std::io::ErrorKind;
        let path = dir.join(FILE);
        let meta = path.symlink_metadata()?;
        if !meta.is_file() || meta.len() > 16384 {
            return Err(ErrorKind::InvalidData.into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o077 != 0 {
                return Err(ErrorKind::PermissionDenied.into());
            }
        }
        let mut data = Vec::new();
        std::fs::File::open(path)?
            .take(16385)
            .read_to_end(&mut data)?;
        serde_json::from_slice(&data).map_err(|_| ErrorKind::InvalidData.into())
    }
}
