#pragma once

#include <windows.h>
#include <algorithm>
#include <cstdint>
#include <string>
#include <vector>

namespace wind::voice {
// x86 宿主和 x64 辅助进程共享，布局不能含指针或随位数变化的类型。
struct Packet {
    enum : LONG { Pending, Bound, Confirmed, Cancelled, Returning, Recording, Stopping };
    volatile LONG state;
    DWORD root, focus, pid, tid;
    DWORD length;
    wchar_t text[65536];

    bool matches() const {
        GUITHREADINFO info{};
        info.cbSize = sizeof(info);
        DWORD owner = 0;
        HWND foreground = GetForegroundWindow();
        // TSF 绑定编辑线程。现代记事本的同进程顶层窗口由另一个线程管理。
        return foreground && HandleToULong(foreground) == root
            && GetWindowThreadProcessId(foreground, &owner) && owner == pid
            && GetGUIThreadInfo(tid, &info) && info.hwndActive == foreground
            && info.hwndFocus && HandleToULong(info.hwndFocus) == focus
            && GetWindowThreadProcessId(info.hwndFocus, &owner) == tid && owner == pid
            && GetAncestor(info.hwndFocus, GA_ROOT) == foreground;
    }

    bool confirm(const std::wstring& value) {
        if (state != Bound || value.empty() || value.size() >= 65536
            || value.find_first_of(L"\r\n\0", 0, 3) != std::wstring::npos) return false;
        if (InterlockedCompareExchange(&state, Returning, Bound) != Bound) return false;
        const HWND host = GetForegroundWindow();
        const HWND target = reinterpret_cast<HWND>(ULongToHandle(static_cast<LONG>(root)));
        SetForegroundWindow(target);
        // 跨线程激活可能等候听写窗口处理同步消息，不能只睡眠等焦点恢复。
        const auto deadline = GetTickCount64() + 1000;
        while (!matches()) {
            HWND current = GetForegroundWindow();
            if (state != Returning || GetTickCount64() >= deadline
                || (current && current != host && current != target)) return false;
            MSG msg{};
            PeekMessageW(&msg, nullptr, 0, 0, PM_NOREMOVE);
            Sleep(10);
        }
        length = static_cast<DWORD>(value.size());
        memcpy(text, value.data(), length * sizeof(wchar_t));
        return InterlockedCompareExchange(&state, Confirmed, Returning) == Returning;
    }
};
static_assert(sizeof(Packet) == 24 + 65536 * 2);

class Channel {
public:
    Channel() = default;
    Channel(const Channel&) = delete;
    Channel& operator=(const Channel&) = delete;
    ~Channel() {
        if (packet) {
            InterlockedExchange(&packet->state, Packet::Cancelled);
            SecureZeroMemory(packet->text, sizeof(packet->text));
            UnmapViewOfFile(packet);
        }
        if (process) CloseHandle(process);
    }

    // 仅在异步读线程启动。子进程只能继承本次匿名映射，须等原文档绑定后才能展示窗口。
    bool launch(const std::wstring& exe, DWORD thread, DWORD nativeKey = 0) {
        trigger = nativeKey;
        GUITHREADINFO info{};
        info.cbSize = sizeof(info);
        if (packet || !GetGUIThreadInfo(thread, &info) || !info.hwndFocus) return false;
        SECURITY_ATTRIBUTES security{sizeof(security), nullptr, TRUE};
        HANDLE map = CreateFileMappingW(INVALID_HANDLE_VALUE, &security, PAGE_READWRITE, 0,
                                        sizeof(Packet), nullptr);
        if (!map) return false;
        packet = static_cast<Packet*>(MapViewOfFile(map, FILE_MAP_WRITE, 0, 0, sizeof(Packet)));
        bool ok = false;
        if (packet) {
            packet->root = HandleToULong(info.hwndActive);
            packet->focus = HandleToULong(info.hwndFocus);
            packet->pid = GetCurrentProcessId();
            packet->tid = thread;
            ok = packet->matches() && spawn(exe, map);
        }
        CloseHandle(map);
        return ok;
    }

    bool succeeded() const {
        DWORD exit = 1;
        return process && WaitForSingleObject(process, 0) == WAIT_OBJECT_0
            && GetExitCodeProcess(process, &exit) && exit == 0
            && packet->state == Packet::Confirmed && packet->length && packet->length < 65536
            && std::none_of(packet->text, packet->text + packet->length,
                            [](wchar_t c) { return c < 32 || c == 127; });
    }

    Packet* packet = nullptr;
    DWORD trigger = 0;
    HANDLE process = nullptr;
    const ULONGLONG started = GetTickCount64();

private:
    bool spawn(const std::wstring& exe, HANDLE map) {
        std::wstring args = L"\"" + exe + (trigger ? L"\" --voice-native --tsf-map " : L"\" --tsf-child ")
            + std::to_wstring(HandleToULong(map));
        SIZE_T size = 0;
        InitializeProcThreadAttributeList(nullptr, 1, 0, &size);
        std::vector<BYTE> storage(size);
        STARTUPINFOEXW startup{};
        startup.StartupInfo.cb = sizeof(startup);
        startup.lpAttributeList = reinterpret_cast<LPPROC_THREAD_ATTRIBUTE_LIST>(storage.data());
        if (!size || !InitializeProcThreadAttributeList(startup.lpAttributeList, 1, 0, &size)) return false;
        PROCESS_INFORMATION child{};
        const bool ok = UpdateProcThreadAttribute(startup.lpAttributeList, 0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &map, sizeof(map), nullptr, nullptr)
            && CreateProcessW(exe.c_str(), args.data(), nullptr, nullptr, TRUE,
                              EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW, nullptr,
                              nullptr, &startup.StartupInfo, &child);
        DeleteProcThreadAttributeList(startup.lpAttributeList);
        if (ok) {
            CloseHandle(child.hThread);
            process = child.hProcess;
        }
        return ok;
    }
};
} // namespace wind::voice
