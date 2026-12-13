// 仅供合成语音实验。首条结果照常写入管道，延迟关闭以观察后续剪贴板变化。
#pragma once

class WineProbe {
public:
    bool begin() {
        wchar_t source[32]{};
        return GetEnvironmentVariableW(L"PULSE_SOURCE", source, 32) == 9
            && std::wcscmp(source, L"synthetic") == 0 && output_.begin();
    }

    bool poll(HWND window) {
        observe(window);
        if (until_) {
            if (GetTickCount64() < until_) return false;
            record("end", 0);
            return true;
        }
        if (output_.poll(window)) {
            until_ = GetTickCount64() + 3000;
            record("first", 0);
        }
        return false;
    }

private:
    void observe(HWND window) {
        const bool down = (GetAsyncKeyState(VK_RMENU) & 0x8000) != 0;
        if (down != pressed_) {
            pressed_ = down;
            record(down ? "down" : "up", 0);
        }
        const DWORD current = GetClipboardSequenceNumber();
        if (current == sequence_ || !OpenClipboard(window)) return;
        sequence_ = current;
        size_t length = 0;
        if (IsClipboardFormatAvailable(CF_UNICODETEXT)) {
            HANDLE data = GetClipboardData(CF_UNICODETEXT);
            const auto* text = data ? static_cast<const wchar_t*>(GlobalLock(data)) : nullptr;
            if (text) {
                length = wcsnlen(text, GlobalSize(data) / sizeof(wchar_t));
                GlobalUnlock(data);
            }
        }
        CloseClipboard();
        record("change", length);
    }

    void record(const char* event, size_t length) const {
        FILE* file = nullptr;
        if (_wfopen_s(&file, L"C:\\wind-probe.tsv", L"a") != 0) return;
        std::fprintf(file, "%llu\t%s\t%zu\n", GetTickCount64() - start_, event, length);
        std::fclose(file);
    }

    WineResult output_;
    const ULONGLONG start_ = GetTickCount64();
    ULONGLONG until_ = 0;
    DWORD sequence_ = GetClipboardSequenceNumber();
    bool pressed_ = false;
};
