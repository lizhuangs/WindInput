// 听写期间只在主线程持有输入框和面板。工作线程只收发当前宿主的控制信号与最终文本。
#include "WindEngine.h"
#include "KeyMap.h"

#include <fcitx-utils/capabilityflags.h>
#include <fcitx-utils/utf8.h>
#include <fcitx-config/iniparser.h>
#include <cstdlib>
#include <unistd.h>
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

void WindEngine::setConfig(const fcitx::RawConfig& raw)
{
    config_.load(raw, true);
    fcitx::safeSaveAsIni(config_, "conf/windinput.conf");
    reloadConfig();
}

void WindEngine::reloadConfig()
{
    fcitx::RawConfig raw;
    fcitx::readAsIni(raw, "conf/windinput.conf");
    if (!raw.get("VoiceMode")) {
        if (auto legacy = raw.get("NativeVoice")) {
            raw.setValueByPath("VoiceMode", VoiceModeToString(
                legacy->value() == "True" ? VoiceMode::Native : VoiceMode::Bridge));
        }
    }
    config_.load(raw);
    const char* helper = std::getenv("WIND_INPUT_NATIVE_VOICE");
    if (*config_.voiceMode == VoiceMode::Bridge) {
        helper = std::getenv("WIND_INPUT_VOICE");
        if (!helper || *helper != '/') {
            helper = WIND_DOUBAO_VOICE;
        }
    } else if (!helper || !*helper) {
        helper = WIND_NATIVE_VOICE;
    }
    std::string path = helper && *helper == '/' && access(helper, X_OK) == 0 ? helper : "";
    if (path != voiceHelper_) {
        cancelVoice();
        voiceHelper_ = std::move(path);
    }
}

void WindEngine::voiceStatus(const char* message)
{
    if (auto* ic = voiceIC_.get()) {
        ic->inputPanel().setAuxUp(fcitx::Text(message));
        ic->updateUserInterface(fcitx::UserInterfaceComponent::InputPanel);
    }
}

void WindEngine::cancelVoice()
{
    altVoicePending_ = false;
    altVoiceActive_ = false;
    if (altVoiceTimer_) {
        altVoiceTimer_->setEnabled(false);
    }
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

bool WindEngine::startVoice(fcitx::InputContext* ic)
{
    voiceIC_ = ic->watch();
    voicePosition_ = position(ic);
    voiceRequest_ = VoiceRequest::Listen;
    try {
        voiceWorker_ = std::thread([this, helper = voiceHelper_]() {
            auto text = runVoice(helper, voiceRequest_, [this]() {
                dispatcher_.schedule([this]() {
                    if (!voiceTargetValid()) {
                        cancelVoice();
                    } else if (voiceRequest_ == VoiceRequest::Listen) {
                        voiceReady_ = true;
                        voiceStatus(altVoiceActive_ ? "正在听写，松开右 Alt 结束"
                                                    : "正在听写，再按快捷键结束，Esc 取消");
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
    return true;
}

void WindEngine::handleVoiceAlt(fcitx::KeyEvent& event)
{
    const auto key = event.rawKey();
    if (key.sym() != FcitxKey_Alt_R || event.isRelease()) {
        altVoicePending_ = false;
        if (altVoiceTimer_) {
            altVoiceTimer_->setEnabled(false);
        }
        if (!altVoiceActive_) {
            return;
        }
        if (key.sym() == FcitxKey_Alt_R && event.isRelease() && voiceReady_) {
            altVoiceActive_ = false;
            voiceRequest_ = VoiceRequest::Stop;
            voiceStatus("正在结束听写…");
        } else if (event.isRelease() || key.sym() != FcitxKey_Escape) {
            cancelVoice();
        }
        return;
    }

    auto* ic = event.inputContext();
    const bool nativeHold = *config_.voiceMode == VoiceMode::Native && *config_.nativeHold;
    if (altVoicePending_ || voiceWorker_.joinable() || (!mode_.voiceShortcut() && !nativeHold)
        || statesToModifiers(uint32_t(key.states())) != 0 || !editable(ic)
        || ic != focusedIC() || router_.hasComposition() || candidatesVisible_) {
        return;
    }
    altVoicePending_ = true;
    altVoiceTimer_ = instance_->eventLoop().addTimeEvent(
        CLOCK_MONOTONIC, fcitx::now(CLOCK_MONOTONIC) + 400000, 0,
        [this, target = ic->watch(), initial = position(ic)](fcitx::EventSourceTime*, uint64_t) {
            altVoicePending_ = false;
            auto* current = target.get();
            if (current && current == focusedIC() && editable(current) && position(current) == initial
                && !voiceWorker_.joinable() && !router_.hasComposition() && !candidatesVisible_) {
                altVoiceActive_ = true;
                startVoice(current);
            }
            return true;
        });
    altVoiceTimer_->setOneShot();
}

bool WindEngine::voiceKey(fcitx::KeyEvent& event, int code)
{
    if (voiceWorker_.joinable() && !voiceTargetValid()) {
        cancelVoice();
    }
    handleVoiceAlt(event);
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
        if (!startVoice(ic)) {
            return false;
        }
    }
    // 组合键不能再被修饰键轻敲识别为中英切换。
    tap_.reset();
    ctrlRaw_.reset();
    altHold_.reset();
    voiceHeld_ = code;
    return true;
}

} // namespace windlinux
