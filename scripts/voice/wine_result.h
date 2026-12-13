// 仅供独占 Wine 前缀和私有 Xvfb。桌面、剪贴板与进程组的隔离由 wind_input_voice_bridge 建立。
#pragma once

#include <cwchar>
#include <string>

class WineResult {
public:
    bool begin() {
        baseline_ = GetClipboardSequenceNumber();
        return !IsClipboardFormatAvailable(CF_UNICODETEXT);
    }

    // 每轮只接受按下后发生变化、松开后可读的第一份纯文本。已有内容则拒绝启动。
    bool poll(HWND window) {
        if (GetAsyncKeyState(VK_RMENU) & 0x8000) {
            pressed_ = true;
            baseline_ = GetClipboardSequenceNumber();
            return false;
        }
        if (!pressed_ || GetClipboardSequenceNumber() == baseline_
            || !IsClipboardFormatAvailable(CF_UNICODETEXT) || !OpenClipboard(window)) {
            return false;
        }
        HANDLE data = GetClipboardData(CF_UNICODETEXT);
        const auto bytes = data ? GlobalSize(data) : 0;
        const auto* text = static_cast<const wchar_t*>(data ? GlobalLock(data) : nullptr);
        std::string utf8;
        if (text && bytes <= 131074) {
            const size_t n = wcsnlen(text, bytes / sizeof(wchar_t));
            if (n && n < bytes / sizeof(wchar_t)) {
                utf8.resize(65536);
                const int count = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, text, int(n),
                                                      utf8.data(), int(utf8.size()), nullptr, nullptr);
                utf8.resize(count);
            }
        }
        if (text) GlobalUnlock(data);
        CloseClipboard();
        if (utf8.empty() || utf8.find_first_of("\r\n") != std::string::npos) return false;
        std::fputs("final ", stdout);
        std::fwrite(utf8.data(), 1, utf8.size(), stdout);
        std::fflush(stdout);
        SecureZeroMemory(utf8.data(), utf8.size());
        return true;
    }

    static bool isVoicePopup() {
        wchar_t name[64]{};
        return GetClassNameW(GetForegroundWindow(), name, 64) > 0
            && std::wcscmp(name, L"OimeDirectUIWindow") == 0;
    }

private:
    DWORD baseline_ = 0;
    bool pressed_ = false;
};
