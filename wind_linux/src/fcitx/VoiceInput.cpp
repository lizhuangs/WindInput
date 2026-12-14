// 听写期间只在主线程持有输入框和面板，工作线程通过 dispatcher 交付预览和最终文本。
#include "WindEngine.h"
#include "KeyMap.h"

#include <algorithm>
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

std::string voiceProgram(bool community)
{
    const char* helper = std::getenv(community ? "WIND_INPUT_NATIVE_VOICE" : "WIND_INPUT_VOICE");
    if (!helper || !*helper) {
        helper = community ? WIND_NATIVE_VOICE : WIND_DOUBAO_VOICE;
    }
    // 旧开发包将脚本绝对路径写入环境变量。升级后只查找同目录的新程序。
    std::filesystem::path program(helper);
    if (!community && program.filename() == "linux_voice.py") {
        program.replace_filename("wind_input_voice_bridge");
    }
    return program.is_absolute() && access(program.c_str(), X_OK) == 0 ? program.string() : "";
}

} // namespace

void WindEngine::reloadConfig()
{
    // 仅在连接旧服务时使用。新版配置由清风服务迁移，插件不再写这份文件。
    fcitx::RawConfig raw;
    fcitx::readAsIni(raw, "conf/windinput.conf");
    std::optional<VoiceMode> legacy;
    if (auto mode = raw.get("VoiceMode")) {
        if (mode->value() == "原生模式" || mode->value() == "社区豆包桥接") {
            legacy = VoiceMode::Community;
        } else if (mode->value() == "清风原生模式") {
            legacy = VoiceMode::Native;
        } else if (mode->value() == "桥接模式") {
            legacy = VoiceMode::Bridge;
        }
    } else if (auto native = raw.get("NativeVoice")) {
        legacy = native->value() == "True" ? VoiceMode::Community : VoiceMode::Bridge;
    }
    const auto hold = raw.get("NativeHold");
    const bool alt = hold && hold->value() == "True";
    const auto file = raw.get("VoiceSessionFile");
    const std::string session = file ? file->value() : "";
    auto bridge = voiceProgram(false);
    auto community = voiceProgram(true);
    if (bridge != voiceHelper_ || community != communityHelper_
        || (!mode_.voice().managed && (legacy != legacyVoiceMode_ || alt != legacyCommunityAlt_
                                          || session != legacySessionFile_))) {
        cancelVoice();
    }
    legacyVoiceMode_ = legacy;
    legacySessionFile_ = session;
    legacyCommunityAlt_ = alt;
    voiceHelper_ = std::move(bridge);
    communityHelper_ = std::move(community);
    // 仅在加载配置时检查。旧版同名包装脚本可能忽略参数，后台执行会误启动听写。
    char magic[4];
    std::error_code ec;
    voiceBridgeBinary_ = std::filesystem::path(voiceHelper_).filename() == "wind_input_voice_bridge"
        && std::filesystem::is_regular_file(voiceHelper_, ec)
        && std::ifstream(voiceHelper_, std::ios::binary).read(magic, sizeof(magic))
        && std::string_view(magic, sizeof(magic)) == "\177ELF";
    refreshVoiceStandby();
}

void WindEngine::refreshVoiceStandby()
{
    auto path = voiceBridgeBinary_ && mode_.voice().shortcut && voiceMode() == VoiceMode::Bridge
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
        // 桥接就绪后空闲 4 小时自行退出，额外留出初始化和清理时间。
        [this, until = now + (4 * 60 * 60 + 45) * 1000000ULL](fcitx::EventSourceTime* timer, uint64_t) {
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

VoiceMode WindEngine::voiceMode() const
{
    return mode_.voice().managed ? mode_.voice().mode : legacyVoiceMode_.value_or(mode_.voice().mode);
}

bool WindEngine::voiceAvailable() const
{
    const auto mode = voiceMode();
    return mode == VoiceMode::Native
        || !(mode == VoiceMode::Community ? communityHelper_ : voiceHelper_).empty();
}

bool WindEngine::voiceHoldEnabled() const
{
    const auto& voice = mode_.voice();
    return voice.shortcut || (voiceMode() == VoiceMode::Community
        && (voice.managed ? voice.communityAlt : legacyCommunityAlt_));
}

void WindEngine::voiceStatus(const char* message)
{
    if (auto* ic = voiceIC_.get()) {
        ic->inputPanel().setAuxUp(fcitx::Text(message));
        ic->updateUserInterface(fcitx::UserInterfaceComponent::InputPanel);
    }
}

void WindEngine::clearVoicePreview()
{
    // Notepad-- 清除预览后可能不刷新周边文本，下一轮不能把残留草稿当正文。
    auto* ic = voiceIC_.get();
    if (ic && voicePreviewPosition_ && position(ic) == voicePreviewPosition_) {
        ic->surroundingText().invalidate();
    }
    voicePreviewPosition_.reset();
    voicePreviewOffset_.reset();
    setVoicePreview({});
}

void WindEngine::voiceError(const char* message)
{
    altVoiceActive_ = false;
    voiceRequest_ = VoiceRequest::Cancel;
    voiceReady_ = false;
    clearVoicePreview();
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
        clearVoicePreview();
        voiceStatus("");
        voiceIC_.unwatch();
        voicePosition_.reset();
    }
}

bool WindEngine::voiceTargetValid()
{
    auto* ic = voiceIC_.get();
    if (!ic || ic != focusedIC() || !editable(ic) || router_.hasComposition() || candidatesVisible_) {
        return false;
    }
    const auto current = position(ic);
    if (current == voicePosition_) {
        return true;
    }
    if (!current || !voicePreviewVisible_ || ic->program() != "Notepad--") {
        return false;
    }
    // 新预览发出后，编辑器可能仍在回报上一次已核对的草稿。
    if (current == voicePreviewPosition_) {
        return true;
    }
    const auto draft = ic->inputPanel().clientPreedit().toString();
    if (draft.empty()) {
        return false;
    }
    // Notepad-- 回报含草稿的正文，光标是 UTF-8 字节位置，上限为整段字符数。
    const auto& text = ic->surroundingText().text();
    const auto length = fcitx::utf8::length(text);
    for (auto offset = text.find(draft); offset != std::string::npos; offset = text.find(draft, offset + 1)) {
        if ((voicePreviewOffset_ && *voicePreviewOffset_ != offset)
            || current->first != std::min(offset + draft.size(), length)) {
            continue;
        }
        auto original = text;
        original.erase(offset, draft.size());
        const VoicePosition base{std::min(offset, length - fcitx::utf8::length(draft)),
                                 std::hash<std::string>{}(original)};
        if (voicePosition_ && *voicePosition_ != base) {
            continue;
        }
        // 首次收到周边文本可能已是预览，此后只接受同一位置、同一正文。
        voicePosition_ = base;
        voicePreviewOffset_ = offset;
        voicePreviewPosition_ = current;
        return true;
    }
    return false;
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
    const auto mode = voiceMode();
    if (!voiceAvailable()) {
        return false;
    }
    voiceIC_ = ic->watch();
    // 新服务自行读取清风配置，避免旧的本地路径覆盖用户新选择。
    const auto file = mode == VoiceMode::Native && !mode_.voice().managed ? legacySessionFile_ : std::string{};
    const auto helper = mode == VoiceMode::Native ? servicePath()
        : mode == VoiceMode::Community ? communityHelper_ : voiceHelper_;
    voicePosition_ = position(ic);
    voiceRequest_ = VoiceRequest::Listen;
    standbyTimer_.reset();
    auto* standby = standbyPath_.empty() ? nullptr : &voiceStandby_;
    try {
        voiceWorker_ = std::thread([this, mode, file, standby, helper]() {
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
    const bool finishHold = altVoiceActive_ && event.isRelease() && event.rawKey().sym() == FcitxKey_Alt_R;
    handleVoiceAlt(event);
    if (finishHold) {
        // 宿主收到单独的 Alt 松键会激活菜单，异步识别返回前编辑区就已失焦。
        altHold_.reset();
        return true;
    }
    if (voiceHeld_ && voiceHeld_ == code) {
        // Qt 自动重复时也发送松键，只有物理松键才能允许下次切换听写。
        if (event.isRelease() && !event.rawKey().states().test(fcitx::KeyState::Repeat)) {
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
    const bool trigger = vk != 0 && mode_.voice().shortcut == ((mods << 16) | vk);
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
