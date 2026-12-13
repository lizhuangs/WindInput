use anyhow::{Context, Result, ensure};
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

pub const AGENT: &str = concat!(
    "com.bytedance.android.doubaoime/100102018 ",
    "(Linux; U; Android 16; en_US; Pixel 7 Pro; Build/BP2A.250605.031.A2; ",
    "Cronet/TTNetVersion:94cf429a 2025-11-17 QuicVersion:1f89f732 2025-05-08)"
);
pub const AID: u32 = 401734;

#[derive(Serialize, Deserialize)]
pub struct Account {
    pub device_id: String,
    pub token: String,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn directory() -> Result<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/state")))
        .context("No state directory")?;
    let dir = base.join("WindInput/voice");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    Ok(dir)
}

pub fn acquire(dir: &Path) -> Result<File> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(dir.join("session.lock"))?;
    lock.try_lock()?;
    Ok(lock)
}

pub fn load(dir: &Path) -> Result<Account> {
    let path = dir.join("account.json");
    if path.try_exists()? {
        let account: Account = serde_json::from_reader(File::open(path)?)?;
        ensure!(!account.token.is_empty() && account.device_id.parse::<u64>()? > 0);
        return Ok(account);
    }
    let account = register()?;
    let tmp = dir.join("account.tmp");
    if tmp.try_exists()? {
        fs::remove_file(&tmp)?;
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    file.write_all(&serde_json::to_vec(&account)?)?;
    file.sync_all()?;
    fs::rename(tmp, path)?;
    Ok(account)
}

fn request(url: &str, params: &Value) -> ureq::Request {
    let mut req = ureq::post(url)
        .timeout(Duration::from_secs(10))
        .set("User-Agent", AGENT);
    for (key, value) in params.as_object().expect("query object") {
        req = req.query(
            key,
            &match value {
                Value::String(s) => s.clone(),
                _ => value.to_string(),
            },
        );
    }
    req
}

fn register() -> Result<Account> {
    let cdid = Uuid::new_v4().to_string();
    let common = json!({
        "device_platform":"android", "os":"android", "ssmix":"a", "cdid":cdid,
        "channel":"official", "aid":AID, "app_name":"oime", "version_code":100102018,
        "version_name":"1.1.2", "_rticket":now()
    });
    let mut query = common.clone();
    let device = json!({
        "manifest_version_code":100102018, "update_version_code":100102018,
        "resolution":"1080*2400", "dpi":"420", "device_type":"Pixel 7 Pro",
        "device_brand":"google", "language":"zh", "os_api":"34", "os_version":"16"
    });
    query
        .as_object_mut()
        .unwrap()
        .extend(device.as_object().unwrap().clone());
    let mut header = query.clone();
    header.as_object_mut().unwrap().remove("_rticket");
    header.as_object_mut().unwrap().remove("ssmix");
    let detail = json!({
        "device_id":0, "install_id":0, "package":"com.bytedance.android.doubaoime",
        "device_model":"Pixel 7 Pro", "timezone":8, "access":"wifi",
        "rom":"UP1A.231005.007", "rom_version":"UP1A.231005.007",
        "openudid": &Uuid::new_v4().simple().to_string()[..16], "clientudid":Uuid::new_v4().to_string(),
        "region":"CN", "tz_name":"Asia/Shanghai", "tz_offset":28800,
        "sim_region":"cn", "carrier_region":"cn", "cpu_abi":"arm64-v8a",
        "build_serial":"unknown", "not_request_sender":0, "sig_hash":"",
        "google_aid":"", "mc":"", "serial_number":""
    });
    header
        .as_object_mut()
        .unwrap()
        .extend(detail.as_object().unwrap().clone());
    query["ac"] = json!("wifi");
    let registered: Value = request("https://log.snssdk.com/service/2/device_register/", &query)
        .send_json(json!({"magic_tag":"ss_app_log", "header":header, "_gen_time":now()}))?
        .into_json()?;
    let device_id = registered["device_id_str"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| registered["device_id"].as_u64().map(|id| id.to_string()))
        .context("Device registration failed")?;
    ensure!(device_id.parse::<u64>()? > 0);
    let mut params = common;
    params["device_id"] = json!(device_id);
    params["_rticket"] = json!(now());
    let body = "body=null";
    let settings: Value = request("https://is.snssdk.com/service/settings/v3/", &params)
        .set("Content-Type", "application/x-www-form-urlencoded")
        .set("x-ss-stub", &format!("{:X}", Md5::digest(body)))
        .send_string(body)?
        .into_json()?;
    let token = settings
        .pointer("/data/settings/asr_config/app_key")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .context("ASR unavailable")?;
    Ok(Account {
        device_id,
        token: token.to_owned(),
    })
}
