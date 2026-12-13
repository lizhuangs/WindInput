// 用自身的子进程模拟听写宿主，覆盖分片、乱序、超时、取消和失败退出。
#include "VoiceSession.h"
#include "TestHarness.h"

#include <cstdlib>
#include <iostream>
#include <unistd.h>

using namespace windlinux;
using namespace std::chrono_literals;

static int mock(const std::string& mode)
{
    if (mode == "silent") {
        sleep(2);
        return 0;
    }
    if (mode == "early") {
        std::cout << "ready\nfinal early";
        return 0;
    }
    std::cout << "rea" << std::flush;
    usleep(10000);
    std::cout << "dy\n" << std::flush;
    std::string input;
    if (!std::getline(std::cin, input) || input != "stop") {
        return 2;
    }
    if (mode == "hang") {
        sleep(2);
    }
    std::cout << "final " << std::flush;
    if (mode == "long") {
        std::cout << std::string(65537, 'x');
    } else if (mode == "duplicate") {
        std::cout << "one\nfinal two";
    } else if (mode == "controls") {
        std::cout << "one\ttwo";
    } else if (mode == "delete") {
        std::cout << "a\x7f";
    } else if (mode != "empty") {
        std::cout << "清风🌿";
    }
    return mode == "fail" ? 3 : 0;
}

int main(int argc, char** argv)
{
    if (auto* mode = std::getenv("WIND_VOICE_TEST_CHILD")) {
        if (std::string(mode) == "native") {
            if (argc != 2 || std::string(argv[1]) != "--voice-native") {
                return 3;
            }
        } else if (argc != 1) {
            return 3;
        }
        return mock(mode);
    }
    std::atomic<VoiceRequest> request{VoiceRequest::Listen};
    auto run = [&](const char* mode, VoiceRequest action = VoiceRequest::Stop) {
        setenv("WIND_VOICE_TEST_CHILD", mode, 1);
        request = VoiceRequest::Listen;
        int calls = 0;
        auto result = runVoice("/proc/self/exe", request, [&]() {
            ++calls;
            request = action;
        }, {300ms, 100ms, 200ms}, std::string(mode) == "native" ? VoiceMode::Native : VoiceMode::Bridge);
        CHECK(calls <= 1);
        return result;
    };

    testharness::g_case = "仅接收停止后同一进程成功返回的单条文本";
    CHECK(run("ok") == "清风🌿");
    CHECK(run("native") == "清风🌿");
    CHECK(run("native", VoiceRequest::Cancel).empty());
    for (auto mode : {"silent", "early", "hang", "long", "duplicate", "empty", "fail", "controls", "delete"}) {
        CHECK(run(mode).empty());
    }
    CHECK(run("ok", VoiceRequest::Cancel).empty());
    CHECK(run("ok", VoiceRequest::Listen).empty());
    CHECK(runVoice("/proc/self/exe", request, [] {}, {1ms, 1ms, 1ms}).empty());
    request = VoiceRequest::Cancel;
    CHECK(runVoice("/proc/self/exe", request, [] {}).empty());
    request = VoiceRequest::Listen;
    CHECK(runVoice("relative", request, [] {}).empty());
    CHECK(runVoice("/nonexistent/wind-voice", request, [] {}).empty());
    return testharness::g_failures == 0 ? 0 : 1;
}
