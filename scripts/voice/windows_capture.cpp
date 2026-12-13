// Windows 单次听写宿主。豆包处理按住与松开，宿主只交付已确认的原生编辑框文本。
#define WIN32_LEAN_AND_MEAN
#define UNICODE
#define _UNICODE
#include <windows.h>
#include <audiopolicy.h>
#include <commctrl.h>
#include <mmdeviceapi.h>
#include <msctf.h>
#include <richedit.h>
#include <tlhelp32.h>
#include <wrl/client.h>

#include <cstdio>
#include <string>

#include "windows_session.h"
#include "windows_target.h"
#include "../../wind_tsf/include/VoiceChannel.h"

#pragma comment(lib, "ole32.lib")
#pragma comment(lib, "comctl32.lib")
#pragma comment(lib, "user32.lib")
#pragma comment(lib, "gdi32.lib")
#pragma comment(lib, "uuid.lib")

namespace {
using Microsoft::WRL::ComPtr;
using voice::Phase;
using wind::voice::Packet;
constexpr int max_chars = 65536;

// 每个进程只运行一次听写。TSF 目标由原应用持有，宿主只归还前台和确认文字。
struct Destination {
    voice::EditTarget* edit = nullptr;
    Packet* packet = nullptr;

    bool ready() const {
        return edit ? edit->ready() : packet && packet->state == Packet::Bound && packet->matches();
    }

    bool insert(HWND host, const std::wstring& text) const {
        return edit ? edit->insert(host, text)
                    : GetForegroundWindow() == host && packet && packet->confirm(text);
    }
};

DWORD find_service() {
    DWORD session = 0, pid = 0;
    if (!ProcessIdToSessionId(GetCurrentProcessId(), &session)) {
        return 0;
    }
    HANDLE snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    if (snapshot == INVALID_HANDLE_VALUE) {
        return 0;
    }
    PROCESSENTRY32 entry{};
    entry.dwSize = sizeof(entry);
    for (BOOL more = Process32First(snapshot, &entry); more; more = Process32Next(snapshot, &entry)) {
        DWORD candidate = 0;
        if (_wcsicmp(entry.szExeFile, L"ImeService.exe") != 0
            || !ProcessIdToSessionId(entry.th32ProcessID, &candidate) || candidate != session) {
            continue;
        }
        HANDLE process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, entry.th32ProcessID);
        wchar_t path[MAX_PATH]{};
        DWORD length = MAX_PATH;
        if (process && QueryFullProcessImageNameW(process, 0, path, &length)
            && std::wstring(path).find(L"\\DoubaoIME\\") != std::wstring::npos) {
            pid = entry.th32ProcessID;
        }
        if (process) {
            CloseHandle(process);
        }
    }
    CloseHandle(snapshot);
    return pid;
}

enum class Mic { Unknown, Idle, Active };

Mic microphone(IMMDeviceEnumerator* devices, DWORD pid) {
    ComPtr<IMMDeviceCollection> inputs;
    UINT count = 0;
    if (FAILED(devices->EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE, &inputs))
        || FAILED(inputs->GetCount(&count)) || count == 0) {
        return Mic::Unknown;
    }
    for (UINT i = 0; i < count; ++i) {
        ComPtr<IMMDevice> input;
        ComPtr<IAudioSessionManager2> manager;
        ComPtr<IAudioSessionEnumerator> sessions;
        int size = 0;
        if (FAILED(inputs->Item(i, &input))
            || FAILED(input->Activate(__uuidof(IAudioSessionManager2), CLSCTX_ALL, nullptr,
                                      reinterpret_cast<void**>(manager.GetAddressOf())))
            || FAILED(manager->GetSessionEnumerator(&sessions)) || FAILED(sessions->GetCount(&size))) {
            return Mic::Unknown;
        }
        for (int j = 0; j < size; ++j) {
            ComPtr<IAudioSessionControl> control;
            ComPtr<IAudioSessionControl2> details;
            DWORD owner = 0;
            AudioSessionState state{};
            if (FAILED(sessions->GetSession(j, &control)) || FAILED(control.As(&details))
                || FAILED(details->GetState(&state))) {
                return Mic::Unknown;
            }
            if (state != AudioSessionStateActive) {
                continue;
            }
            if (FAILED(details->GetProcessId(&owner))) {
                return Mic::Unknown;
            }
            if (owner == pid) {
                return Mic::Active;
            }
        }
    }
    return Mic::Idle;
}

class CaptureProfile {
public:
    bool activate() {
        if (FAILED(CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr, CLSCTX_INPROC_SERVER,
                                    IID_PPV_ARGS(&profiles_)))
            || profiles_->GetActiveProfile(GUID_TFCAT_TIP_KEYBOARD, &previous_) != S_OK) return false;
        CLSIDFromString(L"{9D2B2E2B-3C93-4D2F-9D35-6EEB85F0D2B0}", &service_);
        CLSIDFromString(L"{2B4D4B3A-4D4F-4C0A-8E66-7F771A2B9C10}", &profile_);
        if (is_doubao(previous_)) return true;
        const LANGID lang = MAKELANGID(LANG_CHINESE, SUBLANG_CHINESE_SIMPLIFIED);
        changed_ = SUCCEEDED(profiles_->ActivateProfile(TF_PROFILETYPE_INPUTPROCESSOR,
                               lang, service_, profile_, nullptr, flags));
        TF_INPUTPROCESSORPROFILE current{};
        return changed_ && profiles_->GetActiveProfile(GUID_TFCAT_TIP_KEYBOARD, &current) == S_OK
            && is_doubao(current);
    }

    // 先在听写进程恢复原输入法，再归还前台。否则浏览器可能在回填时停用原 TSF 会话。
    bool restore() {
        if (!changed_) return true;
        changed_ = false;
        TF_INPUTPROCESSORPROFILE current{};
        return profiles_->GetActiveProfile(GUID_TFCAT_TIP_KEYBOARD, &current) == S_OK
            && is_doubao(current)
            && SUCCEEDED(profiles_->ActivateProfile(previous_.dwProfileType, previous_.langid,
                         previous_.clsid, previous_.guidProfile, previous_.hkl, flags));
    }

    ~CaptureProfile() { restore(); }

private:
    bool is_doubao(const TF_INPUTPROCESSORPROFILE& p) const {
        return p.clsid == service_ && p.guidProfile == profile_;
    }
    static constexpr DWORD flags = TF_IPPMF_FORPROCESS | TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE;
    ComPtr<ITfInputProcessorProfileMgr> profiles_;
    TF_INPUTPROCESSORPROFILE previous_{};
    GUID service_{}, profile_{};
    bool changed_ = false;
};

bool write_text(HWND edit, Destination* target, CaptureProfile& profile) {
    const int length = GetWindowTextLengthW(edit);
    if (length <= 0 || length >= max_chars) {
        return false;
    }
    std::wstring text(length + 1, 0);
    if (GetWindowTextW(edit, text.data(), length + 1) != length) {
        return false;
    }
    if (target) {
        text.resize(length);
        if (!voice::valid_text(text) || !profile.restore()) return false;
        return target->insert(GetParent(edit), text);
    }
    HANDLE out = GetStdHandle(STD_OUTPUT_HANDLE);
    DWORD mode = 0, written = 0;
    if (GetConsoleMode(out, &mode)) {
        return WriteConsoleW(out, text.data(), length, &written, nullptr) && written == DWORD(length);
    }
    std::string bytes(length * 4, 0);
    const int size = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, text.data(), length,
                                         bytes.data(), int(bytes.size()), nullptr, nullptr);
    return size > 0 && WriteFile(out, bytes.data(), size, &written, nullptr) && written == DWORD(size);
}

struct Window {
    HWND edit = nullptr;
    HWND status = nullptr;
    voice::Session session;
    bool lost = false;
    bool composing = false;
};

LRESULT CALLBACK on_edit(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp, UINT_PTR, DWORD_PTR data) {
    auto& window = *reinterpret_cast<Window*>(data);
    if (msg == WM_IME_STARTCOMPOSITION || msg == WM_IME_ENDCOMPOSITION) {
        window.composing = msg == WM_IME_STARTCOMPOSITION;
    }
    return DefSubclassProc(hwnd, msg, wp, lp);
}

LRESULT CALLBACK on_message(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    auto* window = reinterpret_cast<Window*>(GetWindowLongPtrW(hwnd, GWLP_USERDATA));
    // 单独松开 Alt 时不能进入系统菜单的消息循环，否则听写计时和取消都会停住。
    if (msg == WM_SYSCOMMAND && (wp & 0xfff0) == SC_KEYMENU && lp == 0) {
        return 0;
    }
    if (window && msg == WM_COMMAND && HWND(lp) == window->edit && HIWORD(wp) == EN_CHANGE) {
        window->session.changed(GetTickCount64());
    }
    if (window && msg == WM_ACTIVATE && LOWORD(wp) == WA_INACTIVE) {
        window->lost = true;
    }
    if (msg == WM_CLOSE) {
        PostQuitMessage(1);
        return 0;
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}

int listen(HWND hwnd, Window& window, IMMDeviceEnumerator* devices, DWORD pid, bool automatic,
           Destination* target) {
    SetForegroundWindow(hwnd);
    SetFocus(window.edit);
    CaptureProfile profile;
    if (!profile.activate()) {
        std::fputs("profile_activation_failed\n", stderr);
        return 3;
    }
    if (!SetTimer(hwnd, 1, 120, nullptr)) {
        return 4;
    }
    const auto deadline = GetTickCount64() + 300000;
    std::fputs("ready\n", stderr);
    bool key_down = false;
    MSG msg{};
    auto& session = window.session;
    while (GetMessageW(&msg, nullptr, 0, 0) > 0) {
        const bool enter = msg.message == WM_KEYDOWN && msg.wParam == VK_RETURN;
        if (msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE) {
            break;
        }
        if (enter || (msg.hwnd == hwnd && msg.message == WM_TIMER)) {
            if (target && target->packet && target->packet->state != Packet::Bound) return 5;
            if (!target && session.phase == Phase::Ready && GetTickCount64() < deadline
                && GetForegroundWindow() != hwnd) {
                continue;
            }
            if ((window.lost && (target || session.phase != Phase::Ready)) || GetForegroundWindow() != hwnd
                || GetFocus() != window.edit || GetTickCount64() >= deadline) {
                std::fputs("focus_lost_or_timeout\n", stderr);
                return 5;
            }
            window.lost = false;
            const bool pressed_now = (GetAsyncKeyState(VK_RMENU) & 0x8000) != 0;
            if (pressed_now != key_down) {
                std::fputs(pressed_now ? "right_alt_down\n" : "right_alt_up\n", stderr);
                key_down = pressed_now;
                if (session.phase == Phase::Ready) {
                    SetWindowTextW(window.status, key_down
                        ? L"已检测到右 Alt，等待豆包开始录音…\r\n请保持按住，看到波形后再说话。"
                        : L"未检测到豆包录音。请点击下方输入框，\r\n再长按右 Alt。按 Esc 取消。");
                }
            }
            const Mic mic = microphone(devices, pid);
            if (mic == Mic::Unknown) {
                std::fputs("audio_status_unknown\n", stderr);
                return 6;
            }
            const Phase before = session.phase;
            session.sample(GetTickCount64(), mic == Mic::Active, window.composing,
                           GetWindowTextLengthW(window.edit) > 0, !pressed_now);
            if (session.phase != before) {
                if (session.phase == Phase::Recording) {
                    SetWindowTextW(window.status, L"正在听写，请说话。说完松开右 Alt。");
                    std::fputs("recording\n", stderr);
                } else if (session.phase == Phase::Waiting) {
                    SetWindowTextW(window.status, L"录音已结束，等待豆包提交文字…");
                    std::fputs("stopped\n", stderr);
                } else if (session.phase == Phase::Review) {
                    SetWindowTextW(window.status, target ? L"请核对文字，按 Enter 写入原输入框，Esc 放弃。"
                                                           : automatic ? L"文字已收到，稍后自动返回。"
                                                           : L"请核对下方文字，按 Enter 返回结果，Esc 放弃。");
                    std::fputs("review\n", stderr);
                } else if (session.phase == Phase::Failed) {
                    std::fputs("result_unconfirmed\n", stderr);
                    return 7;
                }
            }
            const bool submit = automatic ? session.auto_ready(GetTickCount64())
                                          : enter && before == Phase::Review;
            // 长按 Enter 跨过核对提示时，系统的重复按键不能替用户确认。
            const bool repeated = !automatic && enter && (msg.lParam & (1L << 30)) != 0;
            if (submit && session.confirm(repeated)) {
                if (window.lost || GetForegroundWindow() != hwnd || GetFocus() != window.edit
                    || find_service() != pid) {
                    std::fputs("target_changed\n", stderr);
                    return 5;
                }
                return write_text(window.edit, target, profile) ? 0 : 8;
            }
            continue;
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    return 1;
}

int run(bool capture, bool automatic, Destination* target) {
    const DWORD pid = find_service();
    ComPtr<IMMDeviceEnumerator> devices;
    if (!pid || FAILED(CoCreateInstance(__uuidof(MMDeviceEnumerator), nullptr, CLSCTX_ALL,
                                        IID_PPV_ARGS(&devices))) || microphone(devices.Get(), pid) != Mic::Idle) {
        std::fputs("service_missing_or_audio_not_idle\n", stderr);
        return 2;
    }
    if (!capture) {
        std::fputs("service=available microphone=idle\n", stderr);
        return 0;
    }
    WNDCLASSW wc{};
    wc.lpfnWndProc = on_message;
    wc.hInstance = GetModuleHandleW(nullptr);
    wc.lpszClassName = L"WindInputVoiceTest";
    wc.hbrBackground = GetSysColorBrush(COLOR_WINDOW);
    wc.hCursor = LoadCursorW(nullptr, IDC_ARROW);
    if (!LoadLibraryExW(L"msftedit.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32) || !RegisterClassW(&wc)) {
        return 4;
    }
    Window window;
    HWND hwnd = CreateWindowExW(0, wc.lpszClassName, L"WindInput 语音输入 · 豆包",
        WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU, CW_USEDEFAULT, CW_USEDEFAULT, 600, 270,
        nullptr, nullptr, wc.hInstance, nullptr);
    if (!hwnd) {
        return 4;
    }
    window.status = CreateWindowW(L"STATIC", target
        ? L"按住右 Alt，看到波形后说话，松开结束。\r\n核对后按 Enter 写入原输入框。切窗或按 Esc 放弃。"
        : L"按住右 Alt，看到波形后说「你好，今天是星期三」。\r\n说完松开右 Alt，等待窗口返回结果。请保持窗口在前台。",
        WS_CHILD | WS_VISIBLE, 20, 18, 545, 46, hwnd, nullptr, wc.hInstance, nullptr);
    window.edit = CreateWindowExW(WS_EX_CLIENTEDGE, MSFTEDIT_CLASS, L"",
        WS_CHILD | WS_VISIBLE | ES_MULTILINE | ES_AUTOVSCROLL | WS_VSCROLL,
        20, 68, 540, 128, hwnd, nullptr, wc.hInstance, nullptr);
    if (!window.edit || !window.status || !SetWindowSubclass(window.edit, on_edit, 1, DWORD_PTR(&window))) {
        DestroyWindow(hwnd);
        return 4;
    }
    HFONT font = CreateFontW(-19, 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE, DEFAULT_CHARSET,
                             0, 0, CLEARTYPE_QUALITY, 0, L"Microsoft YaHei UI");
    SendMessageW(window.status, WM_SETFONT, WPARAM(font), TRUE);
    SendMessageW(window.edit, WM_SETFONT, WPARAM(font), TRUE);
    SendMessageW(window.edit, EM_EXLIMITTEXT, 0, max_chars);
    SendMessageW(window.edit, EM_SETEDITSTYLE, SES_USECTF, SES_USECTF);
    SendMessageW(window.edit, EM_SETEVENTMASK, 0, ENM_CHANGE);
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, LONG_PTR(&window));
    int result = 5;
    if (!target || target->ready()) {
        ShowWindow(hwnd, SW_SHOW);
        result = listen(hwnd, window, devices.Get(), pid, automatic, target);
    }
    DestroyWindow(hwnd);
    DeleteObject(font);
    return result;
}

int run_child(const wchar_t* argument) {
    wchar_t* end = nullptr;
    const DWORD id = wcstoul(argument, &end, 10);
    if (!id || !end || *end) return 9;
    HANDLE map = ULongToHandle(id);
    auto* packet = static_cast<Packet*>(MapViewOfFile(map, FILE_MAP_WRITE, 0, 0, sizeof(Packet)));
    if (!packet) return 9;
    CloseHandle(map);
    Destination target{nullptr, packet};
    for (int i = 0; i < 500 && packet->state == Packet::Pending; ++i) Sleep(10);
    int result = 9;
    if (target.ready() && SUCCEEDED(OleInitialize(nullptr))) {
        result = run(true, false, &target);
        OleUninitialize();
    }
    UnmapViewOfFile(packet);
    return result;
}
} // namespace

int wmain(int argc, wchar_t** argv) {
    if (argc == 3 && !wcscmp(argv[1], L"--tsf-child")) return run_child(argv[2]);
    const bool insert = argc == 2 && !wcscmp(argv[1], L"--insert");
    if (argc != 2 || (wcscmp(argv[1], L"--check") && wcscmp(argv[1], L"--capture")
                      && wcscmp(argv[1], L"--auto") && !insert)) {
        std::fputs("usage: windows_capture --check | --capture | --auto | --insert\n", stderr);
        return 1;
    }
    voice::EditTarget target;
    if (insert && !target.bind()) {
        MessageBoxW(nullptr, L"请在可写的原生编辑框中启动听写，且不要选中文字。",
                    L"WindInput 语音输入", MB_OK | MB_ICONINFORMATION);
        return 9;
    }
    if (FAILED(OleInitialize(nullptr))) {
        return 2;
    }
    Destination destination{&target, nullptr};
    const int result = run(wcscmp(argv[1], L"--check") != 0, !wcscmp(argv[1], L"--auto"),
                           insert ? &destination : nullptr);
    OleUninitialize();
    if (insert && result > 1 && result != 5) {
        MessageBoxW(nullptr, result == 8 ? L"未能确认写入。请先检查原输入框，避免重复输入。"
            : L"听写未完成。请检查豆包输入法、录音设备和识别结果。",
            L"WindInput 语音输入", MB_OK | MB_ICONWARNING);
    }
    return result;
}
