// 仅用于合成音频实验。每次运行使用一个独占前缀，不确认或清除未知归属的文本。
using Peek = int(WINAPI*)(const char*, unsigned long long*, char*, int);

int pending_bytes(Peek peek) {
    // 与同版 TSF 的 PeekVoiceCommitText 保持相同容量，返回上限视作可能截断。
    constexpr int capacity = 0x40001;
    std::vector<char> buffer(capacity);
    unsigned long long session = 0;
    const int bytes = peek(kRpcPipe, &session, buffer.data(), capacity);
    SecureZeroMemory(buffer.data(), buffer.size());
    if (bytes < 0 || bytes >= capacity - 1 || (bytes > 0) != (session != 0)) {
        return -1;
    }
    return bytes;
}

int run_trial(HMODULE dll, SimpleMessage message, bool cancel) {
    wchar_t source[32]{};
    if (!GetProcAddress(GetModuleHandleW(L"ntdll.dll"), "wine_get_version")
        || GetEnvironmentVariableW(L"PULSE_SOURCE", source, 32) != 9
        || std::wcscmp(source, L"synthetic") != 0) {
        std::fputs("synthetic_wine_required\n", stderr);
        return 7;
    }
    auto peek = reinterpret_cast<Peek>(GetProcAddress(dll, "RpcPipe_PeekVoiceCommitUtf8"));
    if (!peek || message(kRpcPipe, kQueryVoiceState, 0, 0) != 0 || pending_bytes(peek) != 0) {
        std::fputs("initial_state_unavailable_or_busy\n", stderr);
        return 8;
    }
    constexpr int pressStart = 0x3ef;
    constexpr int pressStop = 0x3f0;
    constexpr int pressCancel = 0x3f5;
    const int start = message(kRpcPipe, pressStart, 0, 0);
    std::printf("start_rc=%d\n", start);
    std::fflush(stdout);
    int observed = 0;
    bool failed = start < 0;
    for (int i = 0; i < (cancel ? 4 : 82) && !failed; ++i) {
        Sleep(100);
        const int state = message(kRpcPipe, kQueryVoiceState, 0, 0);
        failed = state < 0 || state > 0xffff;
        if (!failed) {
            observed |= state;
        }
    }
    const int end = message(kRpcPipe, (cancel || failed) ? pressCancel : pressStop, 0, 0);
    Sleep(cancel ? 400 : 2600);
    const int after = message(kRpcPipe, kQueryVoiceState, 0, 0);
    const int bytes = pending_bytes(peek);
    std::printf("observed_mask=0x%04X end_rc=%d after=%d pending_bytes=%d\n",
                static_cast<unsigned>(observed), end, after, bytes);
    if (failed || end < 0 || after < 0 || after > 0xffff || bytes < 0) {
        return 9;
    }
    // 零返回码和空闲快照都不足以证明录音曾经启动。
    if (cancel) {
        return observed && after == 0 && bytes == 0 ? 0 : 10;
    }
    return bytes > 0 ? 0 : 10;
}
