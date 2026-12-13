// 听写期间只在主线程持有输入框和面板。工作线程只收发当前宿主的控制信号与最终文本。
#include "WindEngine.h"
#include "KeyMap.h"

#include <fcitx-utils/capabilityflags.h>
#include <fcitx-utils/utf8.h>
#include <fcitx/inputpanel.h>
#include <fcitx/text.h>

namespace windlinux {
namespace {

std::optional<std::pair<unsigned, size_t>> position(fcitx::InputContext* ic)
{
    const auto& st = ic->surroundingText();
    if (!st.isValid()) {
        return std::nullopt;
    }
    return std::make_pair(st.cursor(), std::hash<std::string>{}(st.text()));
}

bool editable(fcitx::InputContext* ic)
{
    const auto& st = ic->surroundingText();
    return !ic->capabilityFlags().testAny(fcitx::CapabilityFlag::PasswordOrSensitive)
        && (!st.isValid() || st.cursor() == st.anchor());
}

} // namespace

void WindEngine::voiceStatus(const char* message)
{
    if (auto* ic = voiceIC_.get()) {
        ic->inputPanel().setAuxUp(fcitx::Text(message));
        ic->updateUserInterface(fcitx::UserInterfaceComponent::InputPanel);
    }
}

void WindEngine::cancelVoice()
{
    if (voiceRequest_.exchange(VoiceRequest::Cancel) != VoiceRequest::Cancel) {
        voiceReady_ = false;
        voiceStatus("");
        voiceIC_.unwatch();
        voicePosition_.reset();
    }
}

bool WindEngine::voiceTargetValid()
{
    auto* ic = voiceIC_.get();
    return ic && ic == focusedIC() && editable(ic) && !router_.hasComposition()
        && !candidatesVisible_ && position(ic) == voicePosition_;
}

void WindEngine::finishVoice(std::string text)
{
    voiceWorker_.join();
    bool commit = voiceRequest_ == VoiceRequest::Stop && voiceTargetValid()
        && !text.empty() && fcitx::utf8::validate(text);
    auto target = voiceIC_;
    cancelVoice();
    if (commit && target.get() && target.get() == focusedIC() && editable(target.get())) {
        router_.seqTracker().reset();
        target.get()->commitString(text);
    }
}

bool WindEngine::voiceKey(fcitx::KeyEvent& event, int code)
{
    if (voiceWorker_.joinable() && !voiceTargetValid()) {
        cancelVoice();
    }
    if (voiceHeld_ && voiceHeld_ == code) {
        if (event.isRelease()) {
            voiceHeld_ = 0;
        }
        return true;
    }
    const auto key = event.rawKey();
    if (event.isRelease() || key.isModifier()) {
        return false;
    }
    const auto vk = keysymToVK(uint32_t(key.sym()));
    const auto mods = statesToModifiers(uint32_t(key.states()));
    const bool trigger = vk != 0 && mode_.voiceShortcut() == ((mods << 16) | vk);
    if (voiceRequest_ != VoiceRequest::Cancel) {
        if (trigger) {
            // 以主线程收到就绪通知为界，避免启动期间按键撞上工作线程的 ready。
            if (!voiceReady_) {
                cancelVoice();
            } else if (voiceRequest_.exchange(VoiceRequest::Stop) == VoiceRequest::Listen) {
                voiceStatus("正在结束听写…");
            }
        } else {
            cancelVoice();
            if (key.sym() != FcitxKey_Escape) {
                return false;
            }
        }
    } else {
        auto* ic = event.inputContext();
        if (!trigger || voiceWorker_.joinable() || ic != focusedIC() || !editable(ic)
            || router_.hasComposition() || candidatesVisible_) {
            return false;
        }
        voiceIC_ = ic->watch();
        voicePosition_ = position(ic);
        voiceRequest_ = VoiceRequest::Listen;
        try {
            voiceWorker_ = std::thread([this]() {
                auto text = runVoice(voiceHelper_, voiceRequest_, [this]() {
                    dispatcher_.schedule([this]() {
                        if (!voiceTargetValid()) {
                            cancelVoice();
                        } else if (voiceRequest_ == VoiceRequest::Listen) {
                            voiceReady_ = true;
                            voiceStatus("正在听写，再按快捷键结束，Esc 取消");
                        }
                    });
                });
                dispatcher_.schedule([this, text = std::move(text)]() mutable {
                    finishVoice(std::move(text));
                });
            });
        } catch (const std::system_error&) {
            cancelVoice();
            return false;
        }
        voiceStatus("正在启动听写，Esc 取消");
    }
    // 组合键不能再被修饰键轻敲识别为中英切换。
    tap_.reset();
    ctrlRaw_.reset();
    altHold_.reset();
    voiceHeld_ = code;
    return true;
}

} // namespace windlinux
