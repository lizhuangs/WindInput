// 一次听写只使用一个私有连接，停止后才接收最终结果。仅工作线程调用 runVoice。
#pragma once

#include <atomic>
#include <chrono>
#include <functional>
#include <string>

namespace windlinux {

enum class VoiceRequest { Listen, Stop, Cancel };
enum class VoiceMode { Bridge, Native, Community };

struct VoiceTimeouts {
    std::chrono::milliseconds startup{45000};
    std::chrono::milliseconds recording{60000};
    std::chrono::milliseconds finishing{20000};
};

/// 失败、取消和超时均返回空串。回调在工作线程调用，社区听写的预览是完整快照。
std::string runVoice(const std::string& helper, const std::atomic<VoiceRequest>& request,
                     const std::function<void()>& ready, VoiceTimeouts timeouts = {},
                     VoiceMode mode = VoiceMode::Bridge, const std::string& sessionFile = {},
                     const std::function<void(std::string)>& preview = {});

} // namespace windlinux
