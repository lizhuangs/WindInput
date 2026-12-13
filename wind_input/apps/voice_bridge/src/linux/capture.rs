use super::display::Desktop;
use super::process::{Process, listening, quiet, stop};
use anyhow::{Result, bail, ensure};
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

pub(super) const CAPTURE_READY: &str = ".wind-voice-capture-ready-v1";

fn deadline(seconds: u64) -> Instant {
    Instant::now() + Duration::from_secs(seconds)
}

fn active(raw: &[u8]) -> Result<bool> {
    let streams: Vec<serde_json::Value> = serde_json::from_slice(raw)?;
    Ok(streams
        .iter()
        .any(|s| s["properties"]["application.name"] == "ImeService.exe" && s["corked"] != true))
}

fn recording() -> Result<bool> {
    let until = deadline(2);
    let mut cmd = Process::piped(quiet("pactl").args(["-f", "json", "list", "source-outputs"]))?;
    let raw = cmd.read(until, 4 * 1024 * 1024, false, true)?;
    ensure!(cmd.wait(until)?.success(), "Audio query failed");
    active(&raw)
}

fn service(desktop: &Desktop, wine: &Path, app: &Path) -> Result<Process> {
    for _ in 0..2 {
        listening(0)?;
        let status = Process::status(
            desktop.command(wine).args([
                "reg",
                "query",
                r"HKCU\Software\Wine\Explorer",
                "/v",
                "Desktop",
            ]),
            10,
        )?;
        if status.success() {
            listening(0)?;
            let mut child =
                Process::spawn(desktop.command(wine).arg("ImeService.exe").current_dir(app))?;
            listening(500)?;
            if child.0.try_wait()?.is_none() {
                return Ok(child);
            }
        }
    }
    bail!("Wine service unavailable")
}

fn host(desktop: &Desktop, wine: &Path, app: &Path, service: &mut Process) -> Result<Process> {
    let until = deadline(26);
    for _ in 0..2 {
        listening(300)?;
        service.alive()?;
        let mut host = Process::piped(
            desktop
                .command(wine)
                .args(["C:/wine_host.exe", "--private-capture"])
                .current_dir(app),
        )?;
        let line = host.read(until, 64, true, true)?;
        if matches!(
            line.as_slice(),
            b"host_focus=ready\r\n" | b"host_focus=ready\n"
        ) {
            return Ok(host);
        }
        // 仅在首次按键之前重试明确的初始化错误。
        if !line.is_empty() || !matches!(host.wait(deadline(1))?.code(), Some(2..=6 | 8)) {
            break;
        }
    }
    bail!("Wine host unavailable")
}

fn listen(marker: &Path, warm: bool, mut alive: impl FnMut() -> Result<()>) -> Result<()> {
    let until = deadline(8);
    while !recording()? {
        if Instant::now() >= until {
            // 只让下一次手动触发退回首次启动流程，不自动重录。
            if warm {
                let _ = std::fs::remove_file(marker);
            }
            bail!("Recording unavailable");
        }
        alive()?;
        listening(80)?;
    }
    alive()?;
    listening(0)?;
    if !warm {
        let _ = std::fs::File::create_new(marker);
    }
    let mut out = std::io::stdout().lock();
    out.write_all(b"ready\n")?;
    out.flush()?;
    let until = deadline(65);
    while !stop(250)? {
        ensure!(Instant::now() < until, "Recording timed out");
        alive()?;
    }
    Ok(())
}

fn validate(reply: &[u8]) -> Result<()> {
    let text = reply
        .strip_prefix(b"final ")
        .ok_or_else(|| anyhow::anyhow!("Missing final text"))?;
    ensure!(
        text.len() <= 65536
            && !text.iter().any(u8::is_ascii_control)
            && !std::str::from_utf8(text)?.trim().is_empty(),
        "Invalid final text"
    );
    Ok(())
}

fn finish(mut host: Process, mut alive: impl FnMut() -> Result<()>) -> Result<Vec<u8>> {
    let until = deadline(16);
    let reply = host.read(until, 65542, false, true)?;
    ensure!(host.wait(until)?.success(), "Host failed");
    validate(&reply)?;
    // 最终文本和采音结束信号可能以任意顺序到达，缺一不可。
    loop {
        alive()?;
        listening(0)?;
        let busy = recording()?;
        ensure!(Instant::now() < until, "Microphone still in use");
        if !busy {
            alive()?;
            listening(0)?;
            return Ok(reply);
        }
        listening(50)?;
    }
}

pub(super) fn run(prefix: &Path, app: &Path, wine: &Path, mut desktop: Desktop) -> Result<()> {
    ensure!(!recording()?, "Recorder busy");
    let marker = prefix.join(CAPTURE_READY);
    let warm = marker.is_file();
    let mut service = service(&desktop, wine, app)?;
    let mut host = host(&desktop, wine, app, &mut service)?;
    // 新前缀的客户端初始化可能晚于 TSF 焦点就绪，首次成功采音后才省去等待。
    listening(if warm { 0 } else { 1500 })?;
    desktop.focus()?;
    if !warm {
        listening(350)?;
    }
    ensure!(!recording()?, "Recorder busy");
    let code = desktop.right_alt()?;
    desktop.server.alive()?;
    host.alive()?;
    service.alive()?;
    listening(0)?;
    desktop.key(code, true)?;
    let result = listen(&marker, warm, || {
        desktop.server.alive()?;
        service.alive()?;
        host.alive()
    });
    desktop.key(code, false)?;
    result?;
    let reply = finish(host, || {
        desktop.server.alive()?;
        service.alive()
    })?;
    std::io::stdout().write_all(&reply)?;
    Ok(())
}

#[cfg(test)]
#[path = "capture_tests.rs"]
mod tests;
