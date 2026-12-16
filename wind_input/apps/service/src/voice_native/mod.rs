//! 独立听写子进程。授权后流式发送音频，仅在宿主明确停止后交付最终文字。
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod win;

#[cfg(windows)]
const MAX_PCM: usize = 16_000 * 2 * 60;

pub(super) fn run(args: &[String]) -> bool {
    if let [flag] = args {
        use wind_voice_asr::Session;
        let (result, success) = match flag.as_str() {
            "--request-session" => (
                Session::request_session(),
                "Voice session authorized and saved.",
            ),
            "--renew-session" => (Session::renew_session(), "Voice session renewed and saved."),
            "--check-session" => (
                Session::load().and_then(|s| s.verify()),
                "Speech service accepted the configuration.",
            ),
            _ => return false,
        };
        #[cfg(windows)]
        super::attach_parent_console();
        return match result {
            Ok(()) => {
                println!("{success} No audio sent.");
                true
            }
            Err(error) => {
                eprintln!("{error}");
                false
            }
        };
    }
    #[cfg(windows)]
    {
        win::run(args)
    }
    #[cfg(target_os = "linux")]
    {
        args.is_empty() && linux::run().is_some()
    }
}

// 听写子进程与设置程序共用本机目录，凭据不经命令行或热键消息传递。
fn capture_session() -> Result<wind_voice_asr::Session, &'static str> {
    use wind_config::{
        Config,
        voice_cloud::{CloudVoice, Engine},
    };
    use wind_voice_asr::Session;
    const MISSING: &str = "Cloud voice configuration unavailable";
    let cfg = Config::load(Config::data_dir().as_deref()).map_err(|_| MISSING)?;
    if cfg.keys.voice_mode == "cloud" {
        let cloud = CloudVoice::load(&Config::local_dir().ok_or(MISSING)?).map_err(|_| MISSING)?;
        return Session::cloud(
            cloud.endpoint,
            cloud.api_key,
            cloud.model,
            (cloud.engine == Engine::Volc).then_some(cloud.app_id),
        );
    }
    #[cfg(target_os = "linux")]
    if !cfg.keys.voice_native_session.is_empty() {
        return Session::for_capture_at(std::path::Path::new(&cfg.keys.voice_native_session));
    }
    Session::for_capture()
}
