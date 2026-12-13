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
                "Speech task and session accepted.",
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
