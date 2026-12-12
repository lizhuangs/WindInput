#define WIN32_LEAN_AND_MEAN
#define UNICODE
#define _UNICODE
#include <windows.h>
#include <richedit.h>
#include <shellapi.h>

#include <cstdio>
#include "windows_target.h"

#pragma comment(lib, "user32.lib")
#pragma comment(lib, "shell32.lib")

namespace {
constexpr UINT reset = WM_APP + 1;
constexpr UINT verify = WM_APP + 2;
constexpr UINT switch_field = WM_APP + 3;
constexpr UINT check_demo = WM_APP + 4;
DWORD sender_pid = 0;
enum Case { Plain, Rich, Password, ReadOnly, Numeric, Selection, Moved, Modified, ChangedFocus,
            LostForeground, TooLong, Multiline, Empty, Locked, Removed };

LRESULT CALLBACK fixture(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    static HWND edit = nullptr, other = nullptr, active = nullptr;
    if (msg == reset) {
        if (edit) DestroyWindow(edit);
        if (other) DestroyWindow(other);
        DWORD style = WS_CHILD | WS_VISIBLE;
        if (wp == Password) style |= ES_PASSWORD;
        if (wp == ReadOnly) style |= ES_READONLY;
        if (wp == Numeric) style |= ES_NUMBER;
        active = edit = CreateWindowW(wp == Rich ? MSFTEDIT_CLASS : L"EDIT", L"AB", style,
            10, 10, 300, 28, hwnd, nullptr, nullptr, nullptr);
        other = CreateWindowW(L"EDIT", L"other", WS_CHILD | WS_VISIBLE,
            10, 48, 300, 28, hwnd, nullptr, nullptr, nullptr);
        if (!edit || !other) return FALSE;
        SetFocus(edit);
        SendMessageW(edit, EM_SETSEL, 1, wp == Selection ? 2 : 1);
        if (wp == TooLong) SendMessageW(edit, EM_SETLIMITTEXT, 3, 0);
        if (sender_pid) AllowSetForegroundWindow(sender_pid);
        return TRUE;
    }
    if (msg == WM_SETFOCUS && active) SetFocus(active);
    if (msg == switch_field) {
        if (wp == ChangedFocus) active = other;
        if (wp == Locked) SendMessageW(edit, EM_SETREADONLY, TRUE, 0);
        if (wp == Modified) SetWindowTextW(edit, L"CD");
        if (wp == Modified || wp == Moved) {
            const int pos = wp == Moved ? 2 : 1;
            SendMessageW(edit, EM_SETSEL, pos, pos);
        }
        if (wp == Removed) {
            active = other;
            DestroyWindow(edit);
            edit = nullptr;
        }
        return TRUE;
    }
    if (msg == check_demo) {
        const int length = GetWindowTextLengthW(edit);
        if (length <= 2 || length >= 65535 || GetFocus() != edit) return FALSE;
        std::wstring text(length + 1, 0);
        wchar_t buf[64]{};
        GetWindowTextW(other, buf, 64);
        return GetWindowTextW(edit, text.data(), length + 1) == length
            && text[0] == L'A' && text[length - 1] == L'B' && !wcscmp(buf, L"other");
    }
    if (msg == verify) {
        wchar_t buf[64]{};
        GetWindowTextW(other, buf, 64);
        if (wcscmp(buf, L"other")) return FALSE;
        if (wp == Removed) return !edit;
        GetWindowTextW(edit, buf, 64);
        if (wp == Plain || wp == Rich) {
            if (wcscmp(buf, L"A语音B") || !SendMessageW(edit, EM_UNDO, 0, 0)) return FALSE;
            GetWindowTextW(edit, buf, 64);
        }
        return !wcscmp(buf, wp == Modified ? L"CD" : L"AB");
    }
    if (msg == WM_DESTROY) PostQuitMessage(0);
    return DefWindowProcW(hwnd, msg, wp, lp);
}

// 与 WindInput 的 proc.run 一样从前台应用启动 GUI 宿主。只验证插入位置，不输出内容。
HANDLE launch_demo(HWND root) {
    wchar_t path[MAX_PATH]{};
    const DWORD size = GetModuleFileNameW(nullptr, path, MAX_PATH);
    if (!size || size >= MAX_PATH) return nullptr;
    std::wstring exe(path, size);
    exe.resize(exe.rfind(L'\\') + 1);
    exe += L"windows_insert.exe";
    SHELLEXECUTEINFOW info{};
    info.cbSize = sizeof(info);
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpFile = exe.c_str();
    info.lpParameters = L"--insert";
    info.nShow = SW_SHOWNORMAL;
    if (GetForegroundWindow() != root || !SendMessageW(root, reset, Plain, 0)
        || !ShellExecuteExW(&info)) return nullptr;
    return info.hProcess;
}

int serve(bool demo) {
    WNDCLASSW wc{};
    wc.lpfnWndProc = fixture;
    wc.hInstance = GetModuleHandleW(nullptr);
    wc.lpszClassName = L"WindVoiceTargetTests";
    if (!LoadLibraryExW(L"msftedit.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32)
        || !RegisterClassW(&wc)) return 1;
    HWND root = CreateWindowW(wc.lpszClassName, L"WindInput 回填测试", WS_OVERLAPPEDWINDOW,
        200, 200, 350, 145, nullptr, nullptr, wc.hInstance, nullptr);
    if (!root) return 1;
    ShowWindow(root, SW_SHOW);
    SetTimer(root, 1, demo ? 200 : 20000, nullptr);
    HANDLE child = nullptr;
    const auto deadline = GetTickCount64() + 330000;
    int result = demo ? 4 : 0;
    MSG msg{};
    while (GetMessageW(&msg, nullptr, 0, 0) > 0) {
        if (msg.hwnd == root && msg.message == WM_TIMER && msg.wParam == 1) {
            if (!demo || GetTickCount64() >= deadline) break;
            if (!child && GetForegroundWindow() == root) {
                child = launch_demo(root);
                if (!child) break;
            }
            if (child && WaitForSingleObject(child, 0) == WAIT_OBJECT_0) {
                DWORD code = 0;
                if (GetExitCodeProcess(child, &code) && code == 0 && SendMessageW(root, check_demo, 0, 0)) {
                    result = 0;
                    std::puts("inserted_at_caret=1 other_unchanged=1");
                } else {
                    std::fprintf(stderr, "demo_unconfirmed exit=%lu\n", code);
                }
                break;
            }
            continue;
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    if (child) CloseHandle(child);
    return result;
}

void pump() {
    MSG msg{};
    while (PeekMessageW(&msg, nullptr, 0, 0, PM_REMOVE)) {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}

bool activate(HWND hwnd) {
    const BOOL requested = SetForegroundWindow(hwnd);
    for (int i = 0; i < 50; ++i) {
        Sleep(5);
        pump();
        if (GetForegroundWindow() == hwnd) return true;
    }
    std::fprintf(stderr, "activation failed request=%d foreground=%p expected=%p\n",
                 requested, GetForegroundWindow(), hwnd);
    return false;
}

// 真实跨进程控件，成功必须只插入一次且可撤销，拒绝时两个编辑框均不得被改写。
bool exercise(HWND root, HWND host, Case test) {
    if (!activate(root) || !SendMessageW(root, reset, test, 0)) {
        std::fputs("fixture not ready\n", stderr);
        return false;
    }
    voice::EditTarget target;
    const bool bound = target.bind();
    if (test == Password || test == ReadOnly || test == Numeric || test == Selection) {
        return !bound && SendMessageW(root, verify, test, 0);
    }
    if (!bound || GetForegroundWindow() != root || !target.ready()) {
        std::fprintf(stderr, "not ready bound=%d\n", bound);
        return false;
    }
    if (!activate(host)) return false;
    SendMessageW(root, switch_field, test, 0);
    if (test == LostForeground && !activate(root)) return false;
    pump();
    const wchar_t* text = test == Multiline ? L"语\n音" : test == Empty ? L"" : L"语音";
    const bool inserted = target.insert(host, text);
    const bool twice = target.insert(host, L"重复");
    const bool verified = SendMessageW(root, verify, test, 0) != 0;
    if (inserted != (test == Plain || test == Rich) || twice || !verified) {
        std::fprintf(stderr, "inserted=%d twice=%d verified=%d restored=%d\n",
                     inserted, twice, verified, GetForegroundWindow() == root);
        return false;
    }
    return true;
}
} // namespace

int wmain(int argc, wchar_t** argv) {
    if (argc == 2 && !wcscmp(argv[1], L"--demo")) return serve(true);
    if (argc == 3 && !wcscmp(argv[1], L"--fixture")) {
        sender_pid = wcstoul(argv[2], nullptr, 10);
        return serve(false);
    }
    wchar_t path[MAX_PATH]{};
    if (!GetModuleFileNameW(nullptr, path, MAX_PATH)) return 1;
    std::wstring command = L"\"" + std::wstring(path) + L"\" --fixture "
                         + std::to_wstring(GetCurrentProcessId());
    STARTUPINFOW startup{};
    startup.cb = sizeof(startup);
    PROCESS_INFORMATION child{};
    if (!CreateProcessW(path, command.data(), nullptr, nullptr, FALSE, CREATE_NO_WINDOW,
                        nullptr, nullptr, &startup, &child)) return 1;
    CloseHandle(child.hThread);
    HWND root = nullptr;
    DWORD pid = 0;
    for (int i = 0; i < 150 && WaitForSingleObject(child.hProcess, 20) == WAIT_TIMEOUT; ++i) {
        root = FindWindowW(L"WindVoiceTargetTests", nullptr);
        if (root && GetWindowThreadProcessId(root, &pid) && pid == child.dwProcessId) break;
    }
    if (!root || pid != child.dwProcessId) {
        CloseHandle(child.hProcess);
        std::fputs("fixture unavailable\n", stderr);
        return 2;
    }
    HWND host = CreateWindowW(L"STATIC", L"WindInput 模拟听写", WS_OVERLAPPEDWINDOW | WS_VISIBLE,
        250, 350, 300, 100, nullptr, nullptr, nullptr, nullptr);
    int failed = 0;
    for (int i = Plain; i <= Removed; ++i) {
        if (!exercise(root, host, Case(i))) {
            std::fprintf(stderr, "failed case=%d\n", i);
            ++failed;
        }
    }
    DestroyWindow(host);
    SendMessageW(root, WM_CLOSE, 0, 0);
    WaitForSingleObject(child.hProcess, 3000);
    CloseHandle(child.hProcess);
    std::printf("cases=%d failed=%d\n", Removed + 1, failed);
    return failed ? 3 : 0;
}
