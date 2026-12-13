// 交互桌面集成测试。用真实 RichEdit 文档和 TSF 编辑锁，辅助进程默认只交付固定文本。
#include <windows.h>
#include <richedit.h>
#include <ole2.h>
#include <cstdio>
#include <thread>
#include "VoiceSession.h"

#pragma comment(lib, "user32.lib")
#pragma comment(lib, "ole32.lib")
#pragma comment(lib, "uuid.lib")

namespace {
using wind::voice::Packet;
using wind::voice::Session;

// 模拟听写期间的前台切换，无需麦克风或豆包服务。
int sender(const wchar_t* id) {
    HANDLE map = ULongToHandle(wcstoul(id, nullptr, 10));
    auto* packet = static_cast<Packet*>(MapViewOfFile(map, FILE_MAP_WRITE, 0, 0, sizeof(Packet)));
    if (!packet) return 1;
    CloseHandle(map);
    for (int i = 0; i < 300 && packet->state == Packet::Pending; ++i) Sleep(10);
    bool ok = false;
    if (packet->state == Packet::Bound && packet->matches()) {
        HWND host = CreateWindowW(L"STATIC", L"WindInput 模拟听写", WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                                   200, 350, 350, 110, nullptr, nullptr, nullptr, nullptr);
        SetForegroundWindow(host);
        Sleep(120);
        ok = host && GetForegroundWindow() == host && packet->confirm(L"测试");
        DestroyWindow(host);
    }
    UnmapViewOfFile(packet);
    return ok ? 0 : 2;
}

LRESULT CALLBACK frame(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    if (msg == WM_SETFOCUS) SetFocus(GetDlgItem(hwnd, 1));
    return DefWindowProcW(hwnd, msg, wp, lp);
}

enum Case { Normal, Moved, Cancelled, Blocked, ChangedDocument, Stale, Native, NativeBlur, Demo };

// 原生子进程全程不接管焦点，必须收到第二次触发才能交付。
int nativeSender(const wchar_t* id) {
    HANDLE map = ULongToHandle(wcstoul(id, nullptr, 10));
    auto* packet = static_cast<Packet*>(MapViewOfFile(map, FILE_MAP_WRITE, 0, 0, sizeof(Packet)));
    CloseHandle(map);
    if (!packet) return 1;
    for (int i = 0; i < 300 && packet->state == Packet::Pending; ++i) Sleep(10);
    InterlockedCompareExchange(&packet->state, Packet::Recording, Packet::Bound);
    for (int i = 0; i < 300 && packet->state == Packet::Recording; ++i) Sleep(10);
    bool ok = packet->state == Packet::Stopping && packet->matches();
    if (ok) {
        packet->length = 2;
        memcpy(packet->text, L"测试", 2 * sizeof(wchar_t));
        InterlockedExchange(&packet->state, Packet::Confirmed);
    }
    UnmapViewOfFile(packet);
    return ok ? 0 : 2;
}

// 只接受本次会话的一份单行文本，无效输入不得触发前台恢复。
bool packetLimits() {
    auto packet = std::make_unique<Packet>();
    if (packet->confirm(L"unbound")) return false;
    packet->state = Packet::Bound;
    if (packet->confirm(L"") || packet->confirm(std::wstring(65536, L'a'))
        || packet->confirm(L"one\ntwo") || packet->confirm(std::wstring(L"a\0b", 3))) return false;
    packet->state = Packet::Cancelled;
    return !packet->confirm(L"late") && !packet->length;
}

// 即使允许顶层窗口由另一个线程管理，也只能写回原进程、原编辑线程和原控件。
bool packetTarget(HWND root, HWND edit) {
    auto packet = std::make_unique<Packet>();
    packet->root = HandleToULong(root);
    packet->focus = HandleToULong(edit);
    packet->tid = GetWindowThreadProcessId(edit, &packet->pid);
    if (!packet->matches()) return false;
    ++packet->pid;
    if (packet->matches()) return false;
    --packet->pid;
    packet->tid = 0;
    if (packet->matches()) return false;
    packet->tid = GetWindowThreadProcessId(edit, nullptr);
    packet->focus = packet->root;
    return !packet->matches();
}

bool exercise(HWND root, HWND edit, ITfThreadMgr* manager, TfClientId client,
              const std::wstring& exe, Case test) {
    SetForegroundWindow(root);
    SetFocus(edit);
    SetWindowTextW(edit, L"AB");
    SendMessageW(edit, EM_SETSEL, 1, 1);
    Session session;
    session.attach(root);
    const auto start = GetTickCount64();
    bool launched = false, away = false, returned = false, dispatched = false;
    const bool native = test == Native || test == NativeBlur;
    bool stopped = false;
    int checks = 0;
    MSG msg{};
    ULONGLONG restored = 0;
    while (GetTickCount64() - start < (test == Demo ? 315000ULL : 4000ULL) && IsWindow(root)) {
        while (PeekMessageW(&msg, nullptr, 0, 0, PM_REMOVE)) {
            if (msg.hwnd == root && msg.message == Session::startMessage) {
                dispatched = true;
                if (test == Stale) session.threadBlur();
                session.start(manager, client, [&](ITfContext*, TfEditCookie) {
                    ++checks;
                    return test != Blocked || !away;
                });
            } else if (msg.hwnd == root && msg.message == WM_TIMER && msg.wParam == Session::timer) {
                session.poll();
            } else {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if (!launched && GetTickCount64() - start > 150 && GetForegroundWindow() == root) {
            if (!packetTarget(root, edit)) {
                session.detach();
                return false;
            }
            launched = true;
            std::thread senderThread([&] { session.launch(exe, native ? VK_F8 : 0); });
            senderThread.join();
        }
        if (native && !stopped && dispatched && GetTickCount64() - start > 750) {
            stopped = true;
            if (test == NativeBlur) session.threadBlur();
            session.launch(exe, VK_F8);
        }
        if (native && stopped && GetTickCount64() - start > 1600) break;
        if (launched && !away && GetForegroundWindow() && GetForegroundWindow() != root) {
            away = true;
            session.threadBlur();
            if (test == Moved) SendMessageW(edit, EM_SETSEL, 2, 2);
            if (test == ChangedDocument) {
                ITfDocumentMgr* other = nullptr;
                if (SUCCEEDED(manager->CreateDocumentMgr(&other)) && other) {
                    session.focus(other);
                    other->Release();
                }
            }
        }
        if (away && !returned && GetForegroundWindow() == root) {
            returned = true;
            restored = GetTickCount64();
            if (test == Cancelled) session.cancel();
        }
        if (returned && GetTickCount64() - restored > 800) break;
        if (test == Stale && dispatched && GetTickCount64() - start > 600) break;
        Sleep(5);
    }
    session.detach();
    wchar_t value[32]{};
    GetWindowTextW(edit, value, 32);
    const int length = GetWindowTextLengthW(edit);
    const bool verified = test == Demo
        ? length > 2 && length < 32 && value[0] == L'A' && value[length - 1] == L'B'
        : !wcscmp(value, test == Normal || test == Native ? L"A测试B" : L"AB");
    const bool ok = verified && dispatched && (native ? !away && stopped && checks > 0
        : test == Stale ? !away && !checks : returned && checks > 0);
    std::printf("case=%d checks=%d away=%d returned=%d passed=%d\n", test, checks, away, returned, ok);
    return ok;
}

bool run(ITfThreadMgr* manager, TfClientId client, bool demo) {
    WNDCLASSW wc{};
    wc.lpfnWndProc = frame;
    wc.hInstance = GetModuleHandleW(nullptr);
    wc.lpszClassName = L"WindVoiceTsfTests";
    if (!LoadLibraryExW(L"msftedit.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32)
        || !RegisterClassW(&wc)) return false;
    HWND root = CreateWindowW(wc.lpszClassName, L"WindInput TSF 测试", WS_OVERLAPPEDWINDOW,
        200, 200, 350, 145, nullptr, nullptr, wc.hInstance, nullptr);
    if (!root) return false;
    HWND edit = CreateWindowW(MSFTEDIT_CLASS, L"", WS_CHILD | WS_VISIBLE | ES_MULTILINE,
                               10, 10, 300, 70, root, reinterpret_cast<HMENU>(1), wc.hInstance, nullptr);
    SendMessageW(edit, EM_SETEDITSTYLE, SES_USECTF, SES_USECTF);
    ShowWindow(root, SW_SHOW);
    wchar_t exe[MAX_PATH]{};
    bool ok = edit && GetModuleFileNameW(nullptr, exe, MAX_PATH);
    if (demo && ok) {
        std::wstring host(exe);
        host.resize(host.rfind(L'\\') + 1);
        ok = exercise(root, edit, manager, client, host + L"wind_voice.exe", Demo);
    } else {
        for (int i = Normal; ok && i <= NativeBlur; ++i)
            ok = exercise(root, edit, manager, client, exe, Case(i));
    }
    DestroyWindow(root);
    return ok;
}
} // namespace

int wmain(int argc, wchar_t** argv) {
    if (argc == 4 && !wcscmp(argv[1], L"--voice-native") && !wcscmp(argv[2], L"--tsf-map"))
        return nativeSender(argv[3]);
    if (argc == 3 && !wcscmp(argv[1], L"--tsf-child")) return sender(argv[2]);
    if (!packetLimits() || FAILED(OleInitialize(nullptr))) return 1;
    ITfThreadMgr* manager = nullptr;
    TfClientId client = 0;
    bool ok = false;
    if (SUCCEEDED(CoCreateInstance(CLSID_TF_ThreadMgr, nullptr, CLSCTX_INPROC_SERVER,
                                   IID_PPV_ARGS(&manager)))) {
        if (SUCCEEDED(manager->Activate(&client))) {
            ok = run(manager, client, argc == 2 && !wcscmp(argv[1], L"--demo"));
            manager->Deactivate();
        }
        manager->Release();
    }
    OleUninitialize();
    return ok ? 0 : 1;
}
