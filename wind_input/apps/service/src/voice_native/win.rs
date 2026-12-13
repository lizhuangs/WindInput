//! 与 wind_tsf/include/VoiceChannel.h 的 Packet 共享布局。仅 TSF 有权提交文本。
use super::MAX_PCM;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::{Duration, Instant};
use std::{ptr, thread};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::MM_WIM_DATA;
use windows::Win32::System::Memory::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const PENDING: i32 = 0;
const BOUND: i32 = 1;
const CONFIRMED: i32 = 2;
const RECORDING: i32 = 5;
const STOPPING: i32 = 6;

#[repr(C)]
struct Packet {
    state: AtomicI32,
    root: u32,
    focus: u32,
    pid: u32,
    tid: u32,
    length: u32,
    text: [u16; 65536],
}
const _: () = assert!(size_of::<Packet>() == 24 + 65536 * 2);

pub(super) fn run(args: &[String]) -> bool {
    let [flag, handle] = args else { return false };
    let Ok(raw) = handle.parse::<u32>() else {
        return false;
    };
    if flag != "--tsf-map" || raw == 0 || raw == u32::MAX {
        return false;
    }
    // SAFETY: 父进程只传递当前会话的可写映射。先校验映射长度，再读取固定字段。
    unsafe {
        let map = HANDLE(raw as usize as _);
        let view = MapViewOfFile(map, FILE_MAP_WRITE, 0, 0, size_of::<Packet>());
        if view.Value.is_null() {
            return false;
        }
        let _ = CloseHandle(map);
        let result = session(view.Value.cast());
        let _ = UnmapViewOfFile(view);
        result
    }
}

fn session(packet: *mut Packet) -> bool {
    // SAFETY: 只借用跨进程原子字段。其余字段在映射存活期间按协议读写。
    let state = unsafe { &(*packet).state };
    let start = Instant::now();
    while state.load(Ordering::Acquire) == PENDING && start.elapsed() < Duration::from_secs(4) {
        thread::sleep(Duration::from_millis(10));
    }
    let foreground = || unsafe {
        let mut owner = 0;
        let window = GetForegroundWindow();
        GetWindowThreadProcessId(window, Some(&mut owner)) != 0
            && owner == (*packet).pid
            && window.0 as usize as u32 == (*packet).root
    };
    if state.load(Ordering::Acquire) != BOUND || !foreground() {
        return false;
    }
    let Some(status) = Status::new() else {
        return false;
    };
    let authorization = thread::spawn(wind_voice_asr::Session::for_capture);
    let mut shown = false;
    while !authorization.is_finished() {
        if state.load(Ordering::Acquire) != BOUND || !foreground() {
            return false;
        }
        if !shown && start.elapsed() > Duration::from_millis(300) {
            status.show("正在检查豆包设备授权…");
            shown = true;
        }
        status.tick();
    }
    let session = match authorization
        .join()
        .unwrap_or(Err("Voice authorization failed"))
    {
        Ok(session) => session,
        Err(wind_voice_asr::EXPIRED) => return status.error("豆包设备会话已过期，请更新授权"),
        Err(_) => return status.error("豆包设备授权不可用，请检查会话文件和续期设置"),
    };
    if state.load(Ordering::Acquire) != BOUND || !foreground() {
        return false;
    }
    status.show("正在启动麦克风…");
    let Some(mut mic) = Microphone::start() else {
        return status.error("无法启动麦克风，请检查录音设备和权限");
    };
    let opening = Instant::now();
    while !mic.ready() {
        if state.load(Ordering::Acquire) != BOUND || !foreground() {
            return false;
        }
        if opening.elapsed() > Duration::from_secs(5) {
            drop(mic);
            return status.error("麦克风未返回音频，请检查录音设备");
        }
        status.tick();
    }
    if state
        .compare_exchange(BOUND, RECORDING, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return false;
    }
    let Ok(mut request) = session.start_stream() else {
        drop(mic);
        return status.error("无法启动语音识别，请检查设备授权");
    };
    status.show("正在联网听写 · 再按快捷键结束 · Esc 取消");
    let started = Instant::now();
    while state.load(Ordering::Acquire) == RECORDING && foreground() {
        if started.elapsed() >= Duration::from_secs(60) {
            drop(mic);
            drop(request);
            return status.error("听写超过 60 秒，已取消上屏");
        }
        if request.is_finished() {
            drop(mic);
            return status.recognition_error(request.finish().err().unwrap_or_default());
        }
        if mic.drain(|bytes| request.push(bytes).ok()).is_none() {
            drop(request);
            drop(mic);
            return status.error("听写连接中断，请检查网络和设备授权");
        }
        status.tick();
    }
    if state.load(Ordering::Acquire) != STOPPING || !foreground() {
        return false;
    }
    if mic.finish(|bytes| request.push(bytes).ok()).is_none() || request.stop().is_err() {
        drop(request);
        return status.error("听写收尾失败，请检查录音设备和网络");
    }
    if state.load(Ordering::Acquire) != STOPPING || !foreground() {
        return false;
    }
    status.show("豆包语音识别中…");
    let started = Instant::now();
    while !request.is_finished() {
        if state.load(Ordering::Acquire) != STOPPING
            || !foreground()
            || started.elapsed() > Duration::from_secs(30)
        {
            return false;
        }
        status.tick();
    }
    let result = match request.finish() {
        Ok(result) => result,
        Err(error) => return status.recognition_error(error),
    };
    if !foreground() || state.load(Ordering::Acquire) != STOPPING {
        return false;
    }
    let text: Vec<_> = result.encode_utf16().collect();
    if text.is_empty() || text.len() >= 65536 || result.chars().any(char::is_control) {
        return false;
    }
    // SAFETY: 写入有上界，父进程仅在子进程成功退出并确认状态后消费。
    unsafe {
        ptr::copy_nonoverlapping(
            text.as_ptr(),
            ptr::addr_of_mut!((*packet).text).cast(),
            text.len(),
        );
        (*packet).length = text.len() as u32;
    }
    state
        .compare_exchange(STOPPING, CONFIRMED, Ordering::Release, Ordering::Relaxed)
        .is_ok()
}

// waveIn 持有头和音频区地址直到 reset，二者不能随外层对象移动。
struct Microphone {
    device: HWAVEIN,
    headers: Vec<WAVEHDR>,
    _pcm: Vec<u8>,
    done: Box<[AtomicBool]>,
    next: usize,
}

// SAFETY: 每个头和完成标志在 waveInClose 前地址固定，回调只发布归还状态。
unsafe extern "system" fn recorded(_: HWAVEIN, message: u32, _: usize, param: usize, _: usize) {
    if message == MM_WIM_DATA && param != 0 {
        unsafe {
            let flag = (*(param as *const WAVEHDR)).dwUser as *const AtomicBool;
            (*flag).store(true, Ordering::Release);
        }
    }
}

impl Microphone {
    fn start() -> Option<Self> {
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: 16000,
            wBitsPerSample: 16,
            nBlockAlign: 2,
            nAvgBytesPerSec: 32000,
            cbSize: 0,
        };
        let mut device = HWAVEIN::default();
        let mut pcm = vec![0; MAX_PCM];
        // 用短缓冲区确保停录能取回已采集的帧，避免驱动等待整段录音填满。
        let done: Box<[_]> = (0..MAX_PCM / 3200)
            .map(|_| AtomicBool::new(false))
            .collect();
        let headers = pcm
            .chunks_mut(3200)
            .zip(&done)
            .map(|(chunk, flag)| WAVEHDR {
                lpData: windows::core::PSTR(chunk.as_mut_ptr()),
                dwBufferLength: chunk.len() as u32,
                dwUser: ptr::from_ref(flag) as usize,
                ..Default::default()
            })
            .collect();
        // SAFETY: 每个成功打开的设备由 Drop 复位并释放缓冲区。
        unsafe {
            if waveInOpen(
                Some(&mut device),
                WAVE_MAPPER,
                &format,
                recorded as *const () as usize,
                0,
                CALLBACK_FUNCTION,
            ) != 0
            {
                return None;
            }
            let mut mic = Self {
                device,
                headers,
                _pcm: pcm,
                done,
                next: 0,
            };
            let size = size_of::<WAVEHDR>() as u32;
            for header in &mut mic.headers {
                if waveInPrepareHeader(device, header, size) != 0
                    || waveInAddBuffer(device, header, size) != 0
                {
                    return None;
                }
            }
            if waveInStart(device) != 0 {
                return None;
            }
            Some(mic)
        }
    }

    fn ready(&self) -> bool {
        self.done[0].load(Ordering::Acquire)
    }

    fn drain(&mut self, mut push: impl FnMut(&[u8]) -> Option<()>) -> Option<()> {
        while self.next < self.headers.len() && self.done[self.next].load(Ordering::Acquire) {
            let header = &self.headers[self.next];
            let n = header.dwBytesRecorded as usize;
            if n > header.dwBufferLength as usize || !n.is_multiple_of(2) {
                return None;
            }
            if n != 0 {
                // SAFETY: WIM_DATA 已归还此块，其他仍在队列中的区间不参与借用。
                push(unsafe { std::slice::from_raw_parts(header.lpData.0, n) })?;
            }
            self.next += 1;
        }
        Some(())
    }

    fn finish(mut self, push: impl FnMut(&[u8]) -> Option<()>) -> Option<()> {
        // SAFETY: 先停录并复位，最后一次只消费尚未交付的尾部。
        unsafe {
            if waveInStop(self.device) != 0 || waveInReset(self.device) != 0 {
                return None;
            }
        }
        self.drain(push)
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        if self.device.0.is_null() {
            return;
        }
        // SAFETY: 设备由当前子进程独占，先归还缓冲区再释放。
        unsafe {
            waveInReset(self.device);
            for header in &mut self.headers {
                waveInUnprepareHeader(self.device, header, size_of::<WAVEHDR>() as u32);
            }
            waveInClose(self.device);
        }
    }
}

struct Status(HWND);

impl Status {
    fn new() -> Option<Self> {
        // 提示条不接收输入，也不改变原输入框的焦点。
        unsafe {
            let x = (GetSystemMetrics(SM_CXSCREEN) - 400) / 2;
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT,
                w!("STATIC"),
                None,
                WS_POPUP | WS_BORDER | WINDOW_STYLE(0x201),
                x,
                50,
                400,
                38,
                None,
                None,
                None,
                None,
            )
            .ok()
            .map(Self)
        }
    }

    fn show(&self, message: &str) {
        let wide: Vec<_> = message.encode_utf16().chain([0]).collect();
        unsafe {
            let _ = SetWindowTextW(self.0, PCWSTR(wide.as_ptr()));
            let _ = ShowWindow(self.0, SW_SHOWNOACTIVATE);
        }
    }

    fn tick(&self) {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
        }
        thread::sleep(Duration::from_millis(20));
    }

    fn recognition_error(&self, error: &str) -> bool {
        self.error(match error {
            wind_voice_asr::EXPIRED => "豆包设备会话已过期，请更新授权",
            wind_voice_asr::REJECTED => "豆包拒绝了听写请求，请检查设备授权",
            _ => "识别失败，请检查网络和豆包设备会话",
        })
    }

    fn error(&self, message: &str) -> bool {
        self.show(message);
        for _ in 0..100 {
            self.tick();
        }
        false
    }
}

impl Drop for Status {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

#[cfg(test)]
#[path = "win_tests.rs"]
mod tests;
