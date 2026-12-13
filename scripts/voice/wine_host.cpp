// 在独立 Wine 桌面建立一个空白 TSF 文档，供语音启动条件测试使用。
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <msctf.h>
#include <wrl/client.h>

#include <cstdio>
#include <cstring>
#include "wine_result.h"
#ifdef WIND_VOICE_PROBE
#include "wine_probe.h"
#endif

#pragma comment(lib, "ole32.lib")
#pragma comment(lib, "user32.lib")
#pragma comment(lib, "uuid.lib")

namespace {
using Microsoft::WRL::ComPtr;

bool check(const char* stage, HRESULT hr) {
    if (hr == S_OK) {
        return true;
    }
    std::fprintf(stderr, "%s=0x%08lX\n", stage, static_cast<unsigned long>(hr));
    return false;
}

bool activate_profile() {
    ComPtr<ITfInputProcessorProfiles> profiles;
    if (!check("profiles", CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr,
                                            CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&profiles)))) {
        return false;
    }
    CLSID service{};
    GUID profile{};
    CLSIDFromString(L"{9D2B2E2B-3C93-4D2F-9D35-6EEB85F0D2B0}", &service);
    CLSIDFromString(L"{2B4D4B3A-4D4F-4C0A-8E66-7F771A2B9C10}", &profile);
    LANGID lang = 0;
    constexpr LANGID chinese = MAKELANGID(LANG_CHINESE, SUBLANG_CHINESE_SIMPLIFIED);
    if (!check("language", profiles->GetCurrentLanguage(&lang)) || lang != chinese) {
        std::fputs("zh_CN_required\n", stderr);
        return false;
    }
    GUID active{};
    return check("activate_profile", profiles->ActivateLanguageProfile(service, lang, profile))
        && check("read_profile", profiles->GetActiveLanguageProfile(service, &lang, &active))
        && lang == chinese && IsEqualGUID(active, profile)
        && GetModuleHandleW(L"tsf-oime-core.dll") != nullptr;
}

int run_document(ITfThreadMgr* manager, TfClientId client, HWND window, bool capture) {
    ComPtr<ITfDocumentMgr> doc, previous;
    ComPtr<ITfContext> context;
    TfEditCookie cookie{};
    // 空上下文仅用于观察焦点准入，不能用来验证文本写入。
    if (!check("document", manager->CreateDocumentMgr(&doc))
        || !check("context", doc->CreateContext(client, 0, nullptr, &context, &cookie))
        || !check("push", doc->Push(context.Get()))) {
        return 4;
    }
    if (!check("associate", manager->AssociateFocus(window, doc.Get(), &previous))) {
        doc->Pop(TF_POPF_ALL);
        return 4;
    }
    int result = 5;
    bool ready = false;
    constexpr UINT_PTR timer = 1;
#ifdef WIND_VOICE_PROBE
    WineProbe output;
    constexpr bool reuse = false;
#else
    WineResult output;
    wchar_t flag[2]{};
    const bool reuse = capture && GetEnvironmentVariableW(L"WIND_VOICE_REUSE", flag, 2) == 1
        && flag[0] == L'1';
#endif
    auto deadline = GetTickCount64() + (capture ? 100000 : 30000);
    if (SetTimer(window, timer, capture ? 30 : 250, nullptr)) {
        MSG msg{};
        while (GetMessageW(&msg, nullptr, 0, 0) > 0) {
            if (msg.hwnd == window && msg.message == WM_CLOSE) {
                break;
            }
            if (msg.hwnd == window && msg.message == WM_TIMER && msg.wParam == timer) {
                if (GetTickCount64() >= deadline) {
                    break;
                }
                if (capture && ready && output.poll(window)) {
                    if (reuse) {
                        if (!OpenClipboard(window)) break;
                        const bool cleared = EmptyClipboard() != FALSE;
                        CloseClipboard();
                        if (!cleared) break;
                        output = {};
                        ready = false;
                        std::putchar('\n');
                        std::fflush(stdout);
                        continue;
                    }
                    result = 0;
                    break;
                }
                if (!ready || (capture && WineResult::isVoicePopup())) {
                    SetForegroundWindow(window);
                    SetFocus(window);
                    if (!check("set_focus", manager->SetFocus(doc.Get()))) {
                        break;
                    }
                }
                ComPtr<ITfDocumentMgr> current;
                if (GetForegroundWindow() != window || GetFocus() != window
                    || manager->GetFocus(&current) != S_OK || current.Get() != doc.Get()) {
                    if (ready) {
                        std::fputs("focus_lost\n", stderr);
                        result = 6;
                        break;
                    }
                    continue;
                }
                if (!ready) {
                    if (capture && !output.begin()) break;
                    ready = true;
                    result = capture ? 7 : 0;
                    // 待机 4 小时后仍需给最后一次采音和收尾留足时间。
                    if (reuse) deadline = GetTickCount64() + (4 * 60 * 60 + 100) * 1000ULL;
                    std::puts(reuse ? "host_focus=standby" : "host_focus=ready");
                    std::fflush(stdout);
                }
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        KillTimer(window, timer);
    }
    ComPtr<ITfDocumentMgr> detached;
    manager->AssociateFocus(window, previous.Get(), &detached);
    manager->SetFocus(nullptr);
    doc->Pop(TF_POPF_ALL);
    return result;
}

int run(bool capture) {
    if (capture) {
        const auto until = GetTickCount64() + 15000;
        while (!WaitNamedPipeW(LR"(\\.\pipe\ObricIme\oime-server)", 200)) {
            if (GetTickCount64() >= until) return 8;
            Sleep(100);
        }
    }
    ComPtr<ITfThreadMgr> manager;
    TfClientId client{};
    if (!check("manager", CoCreateInstance(CLSID_TF_ThreadMgr, nullptr, CLSCTX_INPROC_SERVER,
                                           IID_PPV_ARGS(&manager)))
        || !check("activate", manager->Activate(&client))) {
        return 2;
    }
    int result = 3;
    if (activate_profile()) {
        HWND window = CreateWindowExW(0, L"EDIT", L"", WS_VISIBLE | WS_OVERLAPPEDWINDOW | ES_MULTILINE,
                                      10, 10, 500, 300, nullptr, nullptr, GetModuleHandleW(nullptr), nullptr);
        if (window) {
            result = run_document(manager.Get(), client, window, capture);
            DestroyWindow(window);
        }
    }
    manager->Deactivate();
    return result;
}
} // namespace

int main(int argc, char** argv) {
    const bool capture = argc == 2 && std::strcmp(argv[1], "--private-capture") == 0;
    wchar_t display[32]{}, expected[32]{};
    if ((argc != 1 && !capture) || (capture &&
        (!GetEnvironmentVariableW(L"WIND_VOICE_XVFB", expected, 32)
         || !GetEnvironmentVariableW(L"DISPLAY", display, 32)
         || display[0] != L':' || std::wcscmp(display, expected) != 0))) {
        return 1;
    }
    if (!GetProcAddress(GetModuleHandleW(L"ntdll.dll"), "wine_get_version")) {
        std::fputs("wine_required\n", stderr);
        return 1;
    }
    if (FAILED(CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED))) {
        return 2;
    }
    const int result = run(capture);
    CoUninitialize();
    return result;
}
