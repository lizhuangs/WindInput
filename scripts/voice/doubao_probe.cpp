// 豆包 1.1.3.7 x64 的只读探针。Wine 实验版单独编译，见 README.md。
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <bcrypt.h>

#include <cstdio>
#include <cstring>
#include <cwchar>
#include <vector>

#pragma comment(lib, "bcrypt.lib")

namespace {
constexpr char kRpcPipe[] = R"(\\.\pipe\ObricIme\oime-server)";
constexpr DWORD kSize = 3513744;
constexpr unsigned char kDigest[] = {
    0x97, 0xb2, 0x33, 0xb8, 0xcf, 0x15, 0x61, 0x7b, 0x95, 0x4d, 0x68, 0x20, 0xac, 0xb3, 0x59, 0x4c,
    0xbd, 0xe9, 0x96, 0x3d, 0x8f, 0xb4, 0xbe, 0x1b, 0xe6, 0x74, 0xb4, 0xf2, 0x60, 0x93, 0xba, 0x95,
};

bool matches_build(HANDLE file) {
    LARGE_INTEGER size{};
    if (!GetFileSizeEx(file, &size) || size.QuadPart != kSize) {
        return false;
    }
    std::vector<unsigned char> bytes(kSize);
    DWORD count = 0;
    if (!ReadFile(file, bytes.data(), kSize, &count, nullptr) || count != kSize) {
        return false;
    }
    BCRYPT_ALG_HANDLE alg = nullptr;
    if (BCryptOpenAlgorithmProvider(&alg, BCRYPT_SHA256_ALGORITHM, nullptr, 0) < 0) {
        return false;
    }
    unsigned char digest[sizeof(kDigest)]{};
    const auto status = BCryptHash(alg, nullptr, 0, bytes.data(), count, digest, sizeof(digest));
    BCryptCloseAlgorithmProvider(alg, 0);
    return status >= 0 && std::memcmp(digest, kDigest, sizeof(digest)) == 0;
}

using SimpleMessage = int(WINAPI*)(const char*, int, int, int);
constexpr int kQueryVoiceState = 0x3ee;

#ifdef WIND_VOICE_WINE_TRIAL
#include "wine_trial.h"
#endif

int inspect(HMODULE dll, const wchar_t* option) {
    const char* required[] = {
        "RpcPipe_VoiceControlV2", "RpcPipe_PeekVoiceCommitExUtf8",
        "RpcPipe_CompleteVoiceCommitEx", "RpcPipe_VoiceCleanupV2",
    };
    for (auto name : required) {
        if (!GetProcAddress(dll, name)) {
            std::fprintf(stderr, "missing_export=%s\n", name);
            return 4;
        }
    }
    auto message = reinterpret_cast<SimpleMessage>(GetProcAddress(dll, "RpcPipe_SimpleMessage"));
    if (!message) {
        std::fputs("missing_export=RpcPipe_SimpleMessage\n", stderr);
        return 4;
    }
    std::puts("rpc_exports=ok");
    if (!option) {
        return 0;
    }
    if (!WaitNamedPipeA(kRpcPipe, 300)) {
        std::fprintf(stderr, "pipe_unavailable=%lu\n", GetLastError());
        return 5;
    }
#ifdef WIND_VOICE_WINE_TRIAL
    if (std::wcscmp(option, L"--query") != 0) {
        return run_trial(dll, message, std::wcscmp(option, L"--trial-cancel") == 0);
    }
#endif
    // 同版 tsf-oime-core 的 QueryServerVoiceState 只接受低 16 位范围内的结果。
    const int state = message(kRpcPipe, kQueryVoiceState, 0, 0);
    if (state < 0 || state > 0xffff) {
        std::fprintf(stderr, "query_failed=%d\n", state);
        return 6;
    }
    std::printf("voice_state=0x%04X\n", static_cast<unsigned>(state));
    return 0;
}
} // namespace

int wmain(int argc, wchar_t** argv) {
    static_assert(sizeof(void*) == 8, "Build for x64");
    const wchar_t* option = argc == 3 ? argv[2] : nullptr;
    bool valid = !option || std::wcscmp(option, L"--query") == 0;
#ifdef WIND_VOICE_WINE_TRIAL
    valid = valid || std::wcscmp(option, L"--trial-cancel") == 0
                  || std::wcscmp(option, L"--trial-stop") == 0;
#endif
    if (argc < 2 || argc > 3 || !valid) {
        std::fputs("usage: doubao_probe <absolute DLL path> [--query]\n", stderr);
        return 1;
    }
    const wchar_t* path = argv[1];
    if (std::wcslen(path) < 3 || path[1] != L':' || (path[2] != L'\\' && path[2] != L'/')) {
        std::fputs("absolute_drive_path_required\n", stderr);
        return 1;
    }
    HANDLE file = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, nullptr, OPEN_EXISTING, 0, nullptr);
    if (file == INVALID_HANDLE_VALUE) {
        std::fprintf(stderr, "open_failed=%lu\n", GetLastError());
        return 2;
    }
    // 校验至加载期间保持只读共享，拒绝安装器流切片和其他版本。
    if (!matches_build(file)) {
        CloseHandle(file);
        std::fputs("build_check_failed\n", stderr);
        return 2;
    }
    HMODULE dll = LoadLibraryExW(path, nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32);
    const DWORD error = GetLastError();
    CloseHandle(file);
    if (!dll) {
        std::fprintf(stderr, "load_failed=%lu\n", error);
        return 3;
    }
    const int result = inspect(dll, option);
    FreeLibrary(dll);
    return result;
}
