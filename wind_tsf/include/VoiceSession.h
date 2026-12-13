#pragma once

#include "VoiceChannel.h"
#include <msctf.h>
#include <atomic>
#include <functional>
#include <memory>
#include <mutex>

namespace wind::voice {
class Edit;
using Eligible = std::function<bool(ITfContext*, TfEditCookie)>;

// 仅 launch 从 AsyncReader 调用。文档、上下文和光标只在 TSF 线程访问。
class Session {
public:
    static constexpr UINT startMessage = WM_USER + 110;
    static constexpr UINT_PTR timer = 0xC404;
    void attach(HWND window);
    void detach();
    void launch(const std::wstring& path, DWORD nativeKey = 0);
    void start(ITfThreadMgr* manager, TfClientId client, Eligible eligible,
               DWORD insertFlags = 0);
    void poll();
    void cancel();
    void focus(ITfDocumentMgr* document);
    void threadBlur();

private:
    HWND window_ = nullptr;
    std::mutex lock_;
    std::unique_ptr<Channel> pending_;
    std::atomic<unsigned> generation_{0};
    unsigned pendingGeneration_ = 0;
    Edit* edit_ = nullptr;
    bool busy_ = false;
    std::atomic<bool> stopRequested_{false};
};
} // namespace wind::voice
