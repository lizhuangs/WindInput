// 听写期间只在主线程持有输入框和面板，工作线程通过 dispatcher 交付预览和最终文本。
#include "WindEngine.h"
#include "KeyMap.h"

#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <unistd.h>

#include <fcitx-utils/capabilityflags.h>
#include <fcitx-utils/misc.h>
#include <fcitx-utils/utf8.h>
#include <fcitx-config/iniparser.h>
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
    const auto previous = *config_.voiceMode;
    const auto previousFile = *config_.sessionFile;
    const bool previousHold = *config_.nativeHold;
    config_.load(raw, true);
    if (previous != *config_.voiceMode || previousHold != *config_.nativeHold
        || previousFile != *config_.sessionFile) {
        cancelVoice();
    }
    fcitx::safeSaveAsIni(config_, "conf/windinput.conf");
    reloadConfig();
}

void WindEngine::reloadConfig()
{
    fcitx::RawConfig raw;
    fcitx::readAsIni(raw, "conf/windinput.conf");
    // 旧版“原生模式”是社区独立宿主，升级时保留实际后端。
    if (auto mode = raw.get("VoiceMode")) {
        if (mode->value() == "原生模式") {
            mode->setValue(VoiceBackendToString(VoiceBackend::External));
        }
    } else {
        const auto legacy = raw.get("NativeVoice");
        const auto fallback = !legacy ? VoiceBackend::Follow
            : legacy->value() == "True" ? VoiceBackend::External : VoiceBackend::Bridge;
        raw.setValueByPath("VoiceMode", VoiceBackendToString(fallback));
    }
    const auto previous = *config_.voiceMode;
    const auto previousFile = *config_.sessionFile;
    const bool previousHold = *config_.nativeHold;
    config_.load(raw);
    const bool external = *config_.voiceMode == VoiceBackend::External;
    const char* helper = std::getenv(external ? "WIND_INPUT_NATIVE_VOICE" : "WIND_INPUT_VOICE");
    if (!helper || !*helper) {
        helper = external ? WIND_NATIVE_VOICE : WIND_DOUBAO_VOICE;
    }
    // 旧开发包将脚本绝对路径写入环境变量。升级后只查找同目录的新程序。
    std::filesystem::path program(helper);
    if (!external && program.filename() == "linux_voice.py") {
        program.replace_filename("wind_input_voice_bridge");
    }
    std::string path = program.is_absolute() && access(program.c_str(), X_OK) == 0 ? program.string() : "";
    if (previous != *config_.voiceMode || previousHold != *config_.nativeHold
        || previousFile != *config_.sessionFile || path != voiceHelper_) {
        cancelVoice();
        voiceHelper_ = std::move(path);
    }
    // 仅在加载配置时检查。旧版同名包装脚本可能忽略参数，后台执行会误启动听写。
    char magic[4];
    std::error_code ec;
    voiceBridgeBinary_ = !external && program.filename() == "wind_input_voice_bridge"
        && std::filesystem::is_regular_file(voiceHelper_, ec)
        && std::ifstream(voiceHelper_, std::ios::binary).read(magic, sizeof(magic))
        && std::string_view(magic, sizeof(magic)) == "\177ELF";
    refreshVoiceStandby();
}

void WindEngine::refreshVoiceStandby()
{
    auto path = voiceBridgeBinary_ && mode_.voiceShortcut() && !useNativeService()
        ? voiceHelper_ : std::string{};
    if (path == standbyPath_) {
        return;
    }
    standbyPath_ = std::move(path);
    // 工作线程独占句柄到 join，取消后由 finishVoice 收尾。
    if (voiceWorker_.joinable()) {
        cancelVoice();
        return;
    }
    voiceStandby_.reset();
    if (!standbyPath_.empty()) {
        voiceStandby_ = prepareVoice(standbyPath_);
    }
    watchVoiceStandby();
}

void WindEngine::watchVoiceStandby()
{
    standbyTimer_.reset();
    if (!voiceStandby_) {
        return;
    }
    const auto now = fcitx::now(CLOCK_MONOTONIC);
    standbyTimer_ = instance_->eventLoop().addTimeEvent(
        CLOCK_MONOTONIC, now + 1000000, 0,
        // 桥接从就绪起空闲 60 秒自行退出，额外留出初始化和清理时间。
        [this, until = now + 70000000](fcitx::EventSourceTime* timer, uint64_t) {
            const auto current = fcitx::now(CLOCK_MONOTONIC);
            if (current >= until || !voiceRunning(voiceStandby_)) {
                voiceStandby_.reset();
                timer->setEnabled(false);
            } else {
                timer->setTime(current + 1000000);
                timer->setOneShot();
            }
            return true;
        });
}

bool WindEngine::useNativeService() const
{
    return *config_.voiceMode == VoiceBackend::Native
        || (*config_.voiceMode == VoiceBackend::Follow && mode_.nativeVoice());
}

bool WindEngine::voiceHoldEnabled() const
{
    return mode_.voiceShortcut()
        || (*config_.voiceMode == VoiceBackend::External && *config_.nativeHold);
}

void WindEngine::voiceStatus(const char* message)
{
    if (auto* ic = voiceIC_.get()) {
        ic->inputPanel().setAuxUp(fcitx::Text(message));
        ic->updateUserInterface(fcitx::UserInterfaceComponent::InputPanel);
    }
}

void WindEngine::voiceError(const char* message)
{
    altVoiceActive_ = false;
    voiceRequest_ = VoiceRequest::Cancel;
    voiceReady_ = false;
    setVoicePreview({});
    voiceStatus(message);
    voiceErrorTimer_ = instance_->eventLoop().addTimeEvent(
        CLOCK_MONOTONIC, fcitx::now(CLOCK_MONOTONIC) + 4000000, 0,
        [this](fcitx::EventSourceTime*, uint64_t) {
            cancelVoice();
            return true;
        });
}

void WindEngine::cancelVoice()
{
    altVoicePending_ = false;
    altVoiceActive_ = false;
    if (altVoiceTimer_) {
        altVoiceTimer_->setEnabled(false);
    }
    if (voiceErrorTimer_) {
        voiceErrorTimer_->setEnabled(false);
    }
    if (voiceRequest_.exchange(VoiceRequest::Cancel) != VoiceRequest::Cancel || voiceIC_.get()) {
        voiceReady_ = false;
        setVoicePreview({});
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
    if (voiceRequest_ == VoiceRequest::Cancel || standbyPath_.empty()) {
        voiceStandby_.reset();
    }
    watchVoiceStandby();
    if (voiceRequest_ != VoiceRequest::Cancel && voiceTargetValid() && text.empty()) {
        voiceError("未收到听写结果，请检查麦克风、网络及豆包语音授权");
        return;
    }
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
    const bool native = useNativeService();
    const auto mode = native ? VoiceMode::Native
        : *config_.voiceMode == VoiceBackend::External ? VoiceMode::Community : VoiceMode::Bridge;
    if (!native && voiceHelper_.empty()) {
        return false;
    }
    voiceIC_ = ic->watch();
    const char* session = native ? std::getenv("WIND_VOICE_SESSION") : nullptr;
    const auto file = native ? *config_.sessionFile : std::string{};
    if (native && file.empty() && (!session || !*session)) {
        voiceError("原生听写缺少设备会话，请在 Fcitx5 中指定会话文件");
        return true;
    }
    voicePosition_ = position(ic);
    voiceRequest_ = VoiceRequest::Listen;
    standbyTimer_.reset();
    auto* standby = standbyPath_.empty() ? nullptr : &voiceStandby_;
    try {
        voiceWorker_ = std::thread([this, mode, file, standby, helper = native ? servicePath() : voiceHelper_]() {
            VoiceTimeouts timeouts;
            if (mode == VoiceMode::Native) {
                timeouts.finishing = std::chrono::seconds(40);
            }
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
            }, timeouts, mode, file, [this](std::string preview) {
                dispatcher_.schedule([this, preview = std::move(preview)] {
                    if (voiceRequest_ != VoiceRequest::Listen) {
                        return;
                    }
                    if (!voiceTargetValid() || !fcitx::utf8::validate(preview)) {
                        cancelVoice();
                        return;
                    }
                    setVoicePreview(preview);
                });
            }, standby);
            dispatcher_.schedule([this, text = std::move(text)]() mutable {
                finishVoice(std::move(text));
            });
        });
    } catch (const std::system_error&) {
        voiceStandby_.reset();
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
    if (altVoicePending_ || voiceWorker_.joinable() || !voiceHoldEnabled()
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
            if (voiceHoldEnabled() && current && current == focusedIC() && editable(current) && position(current) == initial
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
    if (voiceRequest_ == VoiceRequest::Cancel && voiceIC_.get()) {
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
