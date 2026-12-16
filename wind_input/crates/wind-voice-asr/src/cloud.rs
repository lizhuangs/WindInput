//! 火山引擎与阿里云实时语音识别。每次听写只向显式选择的服务发送音频。
use super::*;
use std::collections::BTreeMap;
use tungstenite::http::HeaderValue;

#[path = "cloud_volc.rs"]
mod volc;

pub(super) fn handshake(session: &Session) -> Result<Request, &'static str> {
    let header = |s: &str| {
        let mut value = HeaderValue::from_str(s).map_err(|_| SESSION)?;
        value.set_sensitive(true);
        Ok::<_, &'static str>(value)
    };
    match &session.provider {
        Provider::Volc {
            endpoint,
            app_id,
            resource,
        } => {
            let mut req = endpoint
                .as_str()
                .into_client_request()
                .map_err(|_| NETWORK)?;
            let headers = req.headers_mut();
            if app_id.is_empty() {
                headers.insert("X-Api-Key", header(&session.token)?);
            } else {
                headers.insert("X-Api-App-Key", header(app_id)?);
                headers.insert("X-Api-Access-Key", header(&session.token)?);
            }
            headers.insert("X-Api-Connect-Id", header(&Uuid::new_v4().to_string())?);
            headers.insert("X-Api-Resource-Id", header(resource)?);
            Ok(req)
        }
        Provider::Aliyun { endpoint, .. } => {
            let mut req = endpoint
                .as_str()
                .into_client_request()
                .map_err(|_| NETWORK)?;
            req.headers_mut().insert(
                "Authorization",
                header(&format!("Bearer {}", session.token))?,
            );
            Ok(req)
        }
        Provider::Doubao => Err(SESSION),
    }
}

fn task(id: &str, start: bool, model: &str) -> Message {
    let mut payload = json!({"input":{}});
    if start {
        payload = json!({
            "task_group":"audio","task":"asr","function":"recognition",
            "model":model,"input":{},
            "parameters":{"format":"pcm","sample_rate":16000}
        });
    }
    Message::text(
        json!({
            "header":{"action":if start {"run-task"} else {"finish-task"},
                      "task_id":id,"streaming":"duplex"},
            "payload":payload
        })
        .to_string(),
    )
}

#[derive(Default)]
struct Results {
    sentences: BTreeMap<u64, String>,
    size: usize,
}

impl Results {
    // 火山返回整段快照。FunASR 按句更新，重复的确认包覆盖同一句。
    fn update(
        &mut self,
        msg: Message,
        id: &str,
        volc: bool,
        starting: bool,
    ) -> Result<bool, &'static str> {
        let (key, text, done) = if volc {
            let Message::Binary(data) = msg else {
                return Err(INVALID);
            };
            let (done, body) = volc::response(&data)?;
            if !done {
                return Ok(false);
            }
            let result = &body["result"];
            let text = result["text"]
                .as_str()
                .or_else(|| result[0]["text"].as_str());
            (0, text.ok_or(INVALID)?.to_owned(), true)
        } else {
            let Message::Text(data) = msg else {
                return Err(INVALID);
            };
            let body: Value = serde_json::from_str(&data).map_err(|_| INVALID)?;
            let header = &body["header"];
            if header["task_id"] != id {
                return Err(INVALID);
            }
            match header["event"].as_str() {
                Some("task-failed") => return Err(REJECTED),
                Some("task-started") if starting => return Ok(false),
                Some("task-finished") if !starting => return Ok(true),
                Some("result-generated") if !starting => {}
                _ => return Err(INVALID),
            }
            let sentence = &body["payload"]["output"]["sentence"];
            if sentence["heartbeat"] == true || sentence["sentence_end"] != true {
                return Ok(false);
            }
            let key = sentence["sentence_id"]
                .as_u64()
                .or_else(|| sentence["begin_time"].as_u64())
                .ok_or(INVALID)?;
            (
                key,
                sentence["text"].as_str().ok_or(INVALID)?.to_owned(),
                false,
            )
        };
        self.size += text.len();
        if let Some(previous) = self.sentences.insert(key, text) {
            self.size -= previous.len();
        }
        if self.size > 65536 || self.sentences.len() > 4096 {
            return Err(INVALID);
        }
        Ok(done)
    }
}

pub(super) fn exchange<S: Read + Write>(
    socket: &mut WebSocket<S>,
    session: &Session,
    source: Source<'_>,
    id: &str,
    timing: &Timing,
) -> Result<String, &'static str> {
    let model = match &session.provider {
        Provider::Volc { .. } => "",
        Provider::Aliyun { model, .. } => model.as_str(),
        Provider::Doubao => return Err(SESSION),
    };
    let volc = model.is_empty();
    let mut results = Results::default();
    let send = |socket: &mut WebSocket<S>, msg| {
        source.check()?;
        session.check_expiry()?;
        socket.send(msg).map_err(|_| NETWORK)
    };
    send(
        socket,
        if volc {
            volc::start()?
        } else {
            task(id, true, model)
        },
    )?;
    let ack = read_message(socket, false)?.ok_or(INVALID)?;
    if results.update(ack, id, volc, true)? {
        return Err(INVALID);
    }
    if matches!(source, Source::Verify) {
        if !volc {
            send(socket, task(id, false, model))?;
        }
        return Ok(String::new());
    }
    let live = matches!(source, Source::Live(..));
    timing
        .deadline
        .set(Instant::now() + Duration::from_secs(65));
    timing.polling.set(live);
    let mut frames = 0;
    loop {
        source.check()?;
        let mut pcm = Vec::with_capacity(5 * FRAME_BYTES);
        let mut last = false;
        for _ in 0..5 {
            let frame = source.next(frames)?;
            frames += 1;
            pcm.extend(frame.pcm);
            last = frame.last;
            if last {
                break;
            }
        }
        if volc {
            let seq = (frames - 1) / 5 + 2;
            let seq = seq as i32;
            send(socket, volc::packet(if last { -seq } else { seq }, &pcm)?)?;
        } else {
            send(socket, Message::binary(pcm))?;
        }
        if last {
            break;
        }
        if live
            && let Some(msg) = read_message(socket, true)?
            && results.update(msg, id, volc, false)?
        {
            return Err(INVALID);
        }
    }
    timing.polling.set(false);
    timing
        .deadline
        .set(Instant::now() + Duration::from_secs(16));
    if !volc {
        send(socket, task(id, false, model))?;
    }
    for _ in 0..frames * 2 + 32 {
        source.check()?;
        let msg = read_message(socket, false)?.ok_or(INVALID)?;
        if results.update(msg, id, volc, false)? {
            let text = results.sentences.into_values().collect::<String>();
            return (!text.trim().is_empty() && !text.chars().any(char::is_control))
                .then_some(text)
                .ok_or(INVALID);
        }
    }
    Err(INVALID)
}

impl Session {
    /// 只接受 TLS 地址。授权头只随首次握手发送，不跟随重定向。
    pub fn cloud(
        endpoint: String,
        api_key: String,
        model: String,
        volc_app_id: Option<String>,
    ) -> Result<Self, &'static str> {
        let valid =
            |s: &str| !s.is_empty() && s.len() <= 4096 && s.bytes().all(|b| b.is_ascii_graphic());
        let uri = endpoint
            .parse::<tungstenite::http::Uri>()
            .map_err(|_| SESSION)?;
        if uri.scheme_str() != Some("wss")
            || uri.host().is_none_or(str::is_empty)
            || uri.authority().is_some_and(|a| a.as_str().contains('@'))
            || endpoint.contains('#')
            || endpoint.len() > 2048
            || !valid(&api_key)
            || !valid(&model)
            || model.len() > 256
        {
            return Err(SESSION);
        }
        let provider = if let Some(app_id) = volc_app_id {
            if !app_id.is_empty() && !valid(&app_id) {
                return Err(SESSION);
            }
            Provider::Volc {
                endpoint,
                app_id,
                resource: model,
            }
        } else {
            Provider::Aliyun { endpoint, model }
        };
        Ok(Self {
            provider,
            aid: String::new(),
            device: String::new(),
            token: api_key,
            expires_at: None,
        })
    }
}
