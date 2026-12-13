#[cfg(target_os = "linux")]
mod linux;

fn main() -> std::process::ExitCode {
    #[cfg(target_os = "linux")]
    match linux::run() {
        Ok(()) => return std::process::ExitCode::SUCCESS,
        Err(error) => eprintln!("Voice bridge failed: {error}"),
    }
    #[cfg(not(target_os = "linux"))]
    eprintln!("Wine voice bridge requires Linux");
    std::process::ExitCode::FAILURE
}
