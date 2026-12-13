//! 独立听写子进程。只有宿主明确请求结束时才上传录音。
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod win;

const MAX_PCM: usize = 16_000 * 2 * 60;

pub(super) fn run(args: &[String]) -> bool {
    if args == ["--check-session"] {
        #[cfg(windows)]
        super::attach_parent_console();
        return match wind_voice_asr::Session::load().and_then(|session| session.verify()) {
            Ok(()) => {
                println!("Speech task and session accepted. No audio sent.");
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
