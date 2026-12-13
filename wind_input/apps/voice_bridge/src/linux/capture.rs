use super::display::Desktop;
use super::process::{Process, listening, quiet, start, stop};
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

fn host(
    desktop: &Desktop,
    wine: &Path,
    app: &Path,
    service: &mut Process,
    standby: bool,
) -> Result<(Process, bool)> {
    let until = deadline(26);
    let exe = std::env::var_os("WIND_VOICE_SESSION_HOST")
        .filter(|p| Path::new(p).is_absolute())
        .unwrap_or_else(|| "C:/wine_host.exe".into());
    for _ in 0..2 {
        listening(300)?;
        service.alive()?;
        let mut host = Process::piped(
            desktop
                .command(wine)
                .env("WIND_VOICE_REUSE", if standby { "1" } else { "0" })
                .arg(&exe)
                .arg("--private-capture")
                .current_dir(app),
        )?;
        let line = host.read(until, 64, true, true)?;
        if matches!(
            line.as_slice(),
            b"host_focus=ready\r\n" | b"host_focus=ready\n"
        ) {
            return Ok((host, false));
        }
        if standby
            && matches!(
                line.as_slice(),
                b"host_focus=standby\r\n" | b"host_focus=standby\n"
            )
        {
            return Ok((host, true));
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

fn finish(
    host: &mut Process,
    reuse: bool,
    mut alive: impl FnMut() -> Result<()>,
) -> Result<Vec<u8>> {
    let until = deadline(16);
    let mut reply = host.read(until, 65544, reuse, true)?;
    if reuse {
        ensure!(reply.pop() == Some(b'\n'), "Incomplete final text");
        if reply.last() == Some(&b'\r') {
            reply.pop();
        }
    } else {
        ensure!(host.wait(until)?.success(), "Host failed");
    }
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

fn await_start(reuse: bool, mut alive: impl FnMut() -> Result<()>) -> Result<bool> {
    // 旧宿主总时限为 100 秒，需为采音和收尾保留时间。
    let until = deadline(if reuse { 4 * 60 * 60 } else { 10 });
    let mut out = std::io::stdout().lock();
    out.write_all(b"armed\n")?;
    out.flush()?;
    while Instant::now() < until {
        if start(250)? {
            return Ok(true);
        }
        alive()?;
    }
    Ok(false)
}

pub(super) fn run(
    prefix: &Path,
    app: &Path,
    wine: &Path,
    mut desktop: Desktop,
    standby: bool,
) -> Result<()> {
    ensure!(!recording()?, "Recorder busy");
    let marker = prefix.join(CAPTURE_READY);
    let mut service = service(&desktop, wine, app)?;
    let (mut host, reuse) = host(&desktop, wine, app, &mut service, standby)?;
    loop {
        let Some(mut reply) = capture(
            &marker,
            &mut desktop,
            &mut service,
            &mut host,
            standby,
            reuse,
        )?
        else {
            return Ok(());
        };
        if standby {
            reply.push(b'\n');
        }
        let mut out = std::io::stdout().lock();
        out.write_all(&reply)?;
        out.flush()?;
        if !reuse {
            return Ok(());
        }
        let line = host.read(deadline(5), 64, true, true)?;
        ensure!(
            matches!(
                line.as_slice(),
                b"host_focus=standby\r\n" | b"host_focus=standby\n"
            ),
            "Host not ready"
        );
    }
}

fn capture(
    marker: &Path,
    desktop: &mut Desktop,
    service: &mut Process,
    host: &mut Process,
    standby: bool,
    reuse: bool,
) -> Result<Option<Vec<u8>>> {
    let warm = marker.is_file();
    // 新前缀的客户端初始化可能晚于 TSF 焦点就绪，首次成功采音后才省去等待。
    listening(if warm { 0 } else { 1500 })?;
    desktop.focus()?;
    if !warm {
        listening(350)?;
    }
    ensure!(!recording()?, "Recorder busy");
    if standby {
        if !await_start(reuse, || {
            desktop.server.alive()?;
            host.alive()?;
            service.alive()
        })? {
            return Ok(None);
        }
        ensure!(!recording()?, "Recorder busy");
    }
    let code = desktop.right_alt()?;
    desktop.server.alive()?;
    host.alive()?;
    service.alive()?;
    listening(0)?;
    desktop.key(code, true)?;
    let result = listen(marker, warm, || {
        desktop.server.alive()?;
        service.alive()?;
        host.alive()
    });
    desktop.key(code, false)?;
    result?;
    let reply = finish(host, reuse, || {
        desktop.server.alive()?;
        service.alive()
    })?;
    Ok(Some(reply))
}

#[cfg(test)]
#[path = "capture_tests.rs"]
mod tests;
