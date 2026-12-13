#include "VoiceSession.h"

#include <algorithm>
#include <cerrno>
#include <csignal>
#include <fcntl.h>
#include <poll.h>
#include <spawn.h>
#include <string_view>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>
#include <vector>

namespace windlinux {
namespace {

using Clock = std::chrono::steady_clock;
constexpr size_t maxBytes = 65536;

class Helper {
public:
    ~Helper()
    {
        if (fd >= 0) {
            close(fd);
        }
        if (pid > 0) {
            kill(pid, SIGKILL);
            while (waitpid(pid, nullptr, 0) < 0 && errno == EINTR) {
            }
        }
    }

    bool launch(const std::string& path, VoiceMode mode, const std::string& sessionFile)
    {
        // 预览协议只向本次社区子进程声明，不能被桌面环境误开启。
        std::vector<char*> env;
        std::string entry;
        if (mode == VoiceMode::Native && !sessionFile.empty()) {
            if (sessionFile.front() != '/' || sessionFile.find('\0') != std::string::npos) {
                return false;
            }
            entry = "WIND_VOICE_SESSION=" + sessionFile;
        }
        for (auto item = environ; *item; ++item) {
            const std::string_view key(*item);
            if (key.find("WIND_VOICE_PREVIEW=") != 0
                && (entry.empty() || key.find("WIND_VOICE_SESSION=") != 0)) {
                env.push_back(*item);
            }
        }
        char preview[] = "WIND_VOICE_PREVIEW=1";
        if (mode == VoiceMode::Community) {
            env.push_back(preview);
        }
        if (!entry.empty()) {
            env.push_back(entry.data());
        }
        env.push_back(nullptr);
        int pair[2];
        if (socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, pair) < 0) {
            return false;
        }
        fd = pair[0];
        int child = pair[1];
        posix_spawn_file_actions_t actions;
        if (child <= STDERR_FILENO || posix_spawn_file_actions_init(&actions) != 0) {
            close(child);
            return false;
        }
        char native[] = "--voice-native";
        char* args[] = {const_cast<char*>(path.c_str()),
                        mode == VoiceMode::Native ? native : nullptr, nullptr};
        pid_t id = -1;
        posix_spawnattr_t attr;
        if (posix_spawnattr_init(&attr) != 0) {
            posix_spawn_file_actions_destroy(&actions);
            close(child);
            return false;
        }
        // Fcitx5 会屏蔽部分信号，听写进程必须能独立终止和回收自己的子进程。
        sigset_t none, defaults;
        sigemptyset(&none);
        sigfillset(&defaults);
        bool ok = posix_spawnattr_setsigmask(&attr, &none) == 0
            && posix_spawnattr_setsigdefault(&attr, &defaults) == 0
            && posix_spawnattr_setflags(&attr, POSIX_SPAWN_SETSIGMASK | POSIX_SPAWN_SETSIGDEF) == 0
            && posix_spawn_file_actions_adddup2(&actions, child, STDIN_FILENO) == 0
            && posix_spawn_file_actions_adddup2(&actions, child, STDOUT_FILENO) == 0
            && posix_spawn_file_actions_addopen(&actions, STDERR_FILENO, "/dev/null", O_WRONLY, 0) == 0
#ifdef __GLIBC__
#if __GLIBC_PREREQ(2, 34)
            && posix_spawn_file_actions_addclosefrom_np(&actions, STDERR_FILENO + 1) == 0
#endif
#endif
            && posix_spawn(&id, path.c_str(), &actions, &attr, args, env.data()) == 0;
        posix_spawnattr_destroy(&attr);
        posix_spawn_file_actions_destroy(&actions);
        close(child);
        if (ok) {
            pid = id;
        }
        return ok;
    }

    bool successful(Clock::time_point deadline, const std::atomic<VoiceRequest>* request = nullptr)
    {
        do {
            int status = 0;
            auto ret = waitpid(pid, &status, WNOHANG);
            if (ret > 0 || (ret < 0 && errno == ECHILD)) {
                pid = -1;
                return ret > 0 && WIFEXITED(status) && WEXITSTATUS(status) == 0;
            }
            usleep(10000);
        } while (Clock::now() < deadline && (!request || request->load() != VoiceRequest::Cancel));
        return false;
    }

    int fd = -1;

private:
    pid_t pid = -1;
};

} // namespace

std::string runVoice(const std::string& helper, const std::atomic<VoiceRequest>& request,
                     const std::function<void()>& ready, VoiceTimeouts timeouts, VoiceMode mode,
                     const std::string& sessionFile, const std::function<void(std::string)>& preview)
{
    Helper child;
    if (helper.empty() || helper.front() != '/' || helper.find('\0') != std::string::npos
        || request.load() != VoiceRequest::Listen || !child.launch(helper, mode, sessionFile)) {
        return {};
    }
    enum class State { Starting, Listening, Finishing };
    State state = State::Starting;
    auto deadline = Clock::now() + timeouts.startup;
    std::string reply;
    // ready 和 partial 以换行分帧，final 只允许在停止后出现且必须以 EOF 结束。
    auto consume = [&](unsigned char c) {
        if (c == '\n') {
            if (state == State::Starting && reply == "ready") {
                state = State::Listening;
                deadline = Clock::now() + timeouts.recording;
                ready();
            } else if (state != State::Starting && mode == VoiceMode::Community
                       && reply.compare(0, 8, "partial ") == 0) {
                if (preview && request.load() == VoiceRequest::Listen) {
                    preview(reply.substr(8));
                }
            } else {
                return false;
            }
            reply.clear();
            return true;
        }
        // 终端等宿主可能把控制字符当作命令，第三方听写程序也必须遵守此限制。
        if (c < 32 || c == 127) {
            return false;
        }
        reply.push_back(char(c));
        const auto matches = [&](std::string_view prefix) {
            return reply.size() <= maxBytes + prefix.size()
                && reply.compare(0, prefix.size(), prefix.substr(0, reply.size())) == 0;
        };
        if (state == State::Starting) {
            return reply.size() <= 5 && matches("ready");
        }
        return (mode == VoiceMode::Community && matches("partial "))
            || (state == State::Finishing && matches("final "));
    };
    while (Clock::now() < deadline) {
        auto action = request.load();
        if (action == VoiceRequest::Cancel || (state == State::Starting && action == VoiceRequest::Stop)) {
            break;
        }
        if (action == VoiceRequest::Stop && state == State::Listening) {
            if (send(child.fd, "stop\n", 5, MSG_NOSIGNAL | MSG_DONTWAIT) != 5) {
                break;
            }
            state = State::Finishing;
            deadline = Clock::now() + timeouts.finishing;
        }
        pollfd item{child.fd, POLLIN, 0};
        int n = poll(&item, 1, 20);
        if (n == 0 || (n < 0 && errno == EINTR)) {
            continue;
        }
        if (n < 0) {
            break;
        }
        char bytes[4096];
        auto len = recv(child.fd, bytes, sizeof(bytes), MSG_DONTWAIT);
        if (len < 0 && (errno == EINTR || errno == EAGAIN)) {
            continue;
        }
        if (len == 0 && state == State::Finishing && reply.size() > 6
            && reply.compare(0, 6, "final ") == 0 && child.successful(deadline, &request)
            && request.load() == VoiceRequest::Stop) {
            return reply.substr(6);
        }
        if (len <= 0 || !std::all_of(bytes, bytes + len, consume)) {
            break;
        }
    }
    send(child.fd, "cancel\n", 7, MSG_NOSIGNAL | MSG_DONTWAIT);
    child.successful(Clock::now() + std::chrono::milliseconds(250));
    return {};
}

} // namespace windlinux
