#pragma once

#include <cstdint>
#include <string_view>

namespace voice {
using Tick = std::uint64_t;
enum class Phase { Ready, Recording, Waiting, Review, Complete, Failed };

inline bool valid_text(std::wstring_view text) {
    for (wchar_t c : text) {
        if (c < 32 || c == 127) return false;
    }
    return !text.empty();
}

// 一次右 Alt 按住说话。停录和文本交付可能乱序发生。
class Session {
public:
    Phase phase = Phase::Ready;

    void changed(Tick now) {
        last_edit_ = now;
        if (phase == Phase::Review) {
            phase = Phase::Waiting;
        }
    }

    void sample(Tick now, bool capturing, bool composing, bool has_text, bool released) {
        if (phase == Phase::Complete || phase == Phase::Failed) {
            return;
        }
        if (capturing) {
            if (phase == Phase::Ready) {
                // 不接收其他应用已经启动的录音。
                phase = released || (preexisting_ && has_text) ? Phase::Failed : Phase::Recording;
            }
            if (phase == Phase::Waiting || phase == Phase::Review) {
                phase = Phase::Failed;
            }
            if (released) {
                if (!release_seen_) {
                    released_ = now;
                    release_seen_ = true;
                } else if (now - released_ >= 10000) {
                    phase = Phase::Failed;
                }
            }
            return;
        }
        if (phase == Phase::Ready) {
            // 按键后文字可能早于采音状态到达，只记住按键前已有且未清空的内容。
            if (released || !has_text) preexisting_ = has_text;
            return;
        }
        if (phase == Phase::Recording) {
            phase = Phase::Waiting;
            stopped_ = now;
        }
        if (phase != Phase::Waiting && phase != Phase::Review) {
            return;
        }
        // 首次结果有截止时间。进入核对后，用户可以在窗口总时限内继续修改。
        if (!reviewed_ && now - stopped_ >= 15000) {
            phase = Phase::Failed;
        } else if (!composing && has_text && released && now - stopped_ >= settle_ms
                   && now - last_edit_ >= settle_ms) {
            if (phase == Phase::Waiting) {
                review_ = now;
                reviewed_ = true;
                phase = Phase::Review;
            }
        } else {
            phase = Phase::Waiting;
        }
    }

    bool auto_ready(Tick now) const {
        return phase == Phase::Review && now - review_ >= settle_ms;
    }

    bool confirm(bool repeated = false) {
        if (phase != Phase::Review || repeated) {
            return false;
        }
        phase = Phase::Complete;
        return true;
    }

private:
    static constexpr Tick settle_ms = 800;
    Tick stopped_ = 0;
    Tick last_edit_ = 0;
    Tick review_ = 0;
    Tick released_ = 0;
    bool release_seen_ = false;
    bool reviewed_ = false;
    bool preexisting_ = false;
};
} // namespace voice
