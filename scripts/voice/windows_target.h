#pragma once

#include <windows.h>
#include <string>

namespace voice {
// 每个听写线程只保留一个目标，跨进程仅读取控件属性、长度与选区。
class EditTarget {
public:
    EditTarget() = default;
    EditTarget(const EditTarget&) = delete;
    EditTarget& operator=(const EditTarget&) = delete;

    ~EditTarget() {
        if (changes_) UnhookWinEvent(changes_);
        if (destroy_) UnhookWinEvent(destroy_);
        if (current_ == this) current_ = nullptr;
    }

    bool bind() {
        if (current_ || root_) return false;
        root_ = GetForegroundWindow();
        rootThread_ = GetWindowThreadProcessId(root_, &pid_);
        if (!rootThread_ || pid_ == GetCurrentProcessId()) return false;
        edit_ = focused();
        if (!edit_) return false;
        editThread_ = GetWindowThreadProcessId(edit_, nullptr);
        if (!editThread_ || !writable()) return false;
        current_ = this;
        changes_ = watch(EVENT_OBJECT_VALUECHANGE);
        destroy_ = watch(EVENT_OBJECT_DESTROY);
        bound_ = changes_ && destroy_ && snapshot(length_, caret_)
              && focused() == edit_ && GetForegroundWindow() == root_;
        return bound_;
    }

    bool ready() const {
        return bound_ && !invalid_ && GetForegroundWindow() == root_
            && focused() == edit_ && unchanged();
    }

    // 只有宿主仍在前台时才允许归还焦点。写入超时可能已生效，禁止重试。
    bool insert(HWND host, const std::wstring& text) {
        if (!bound_) return false;
        bound_ = false;
        DWORD_PTR limit = 0;
        if (invalid_ || text.empty() || text.find_first_of(L"\r\n\0", 0, 3) != std::wstring::npos
            || !unchanged() || !query(EM_GETLIMITTEXT, limit)
            || length_ + text.size() > limit || length_ + text.size() >= 65535
            || !host || GetForegroundWindow() != host || !SetForegroundWindow(root_)) {
            return false;
        }
        // 跨线程激活异步完成。只等待原窗口，不追随后来取得焦点的应用。
        for (int i = 0; i < 25; ++i) {
            HWND foreground = GetForegroundWindow();
            if (foreground == root_ && focused() == edit_) break;
            if (foreground && foreground != root_ && foreground != host) return false;
            Sleep(10);
        }
        if (GetForegroundWindow() != root_ || focused() != edit_ || !unchanged()
            || invalid_ || GetForegroundWindow() != root_ || focused() != edit_) return false;
        DWORD_PTR result = 0;
        if (!SendMessageTimeoutW(edit_, EM_REPLACESEL, TRUE, LPARAM(text.c_str()),
                                 flags, timeout_ms, &result)) return false;
        DWORD_PTR length = 0, caret = 0;
        return snapshot(length, caret) && length == length_ + text.size()
            && caret == caret_ + text.size();
    }

private:
    static constexpr UINT flags = SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT;
    static constexpr UINT timeout_ms = 250;
    inline static thread_local EditTarget* current_ = nullptr;
    HWND root_ = nullptr, edit_ = nullptr;
    DWORD pid_ = 0, rootThread_ = 0, editThread_ = 0;
    DWORD_PTR length_ = 0, caret_ = 0;
    HWINEVENTHOOK changes_ = nullptr, destroy_ = nullptr;
    bool invalid_ = false, bound_ = false;

    static void CALLBACK changed(HWINEVENTHOOK hook, DWORD, HWND hwnd, LONG object, LONG, DWORD, DWORD) {
        auto* t = current_;
        if (t && ((hook == t->changes_ && hwnd == t->edit_)
            || (hook == t->destroy_ && object == OBJID_WINDOW && (hwnd == t->root_ || hwnd == t->edit_)))) {
            t->invalid_ = true;
        }
    }

    HWINEVENTHOOK watch(DWORD event) const {
        // 记事本的顶层窗口和编辑框可以分属不同线程，销毁事件需同时覆盖两者。
        return SetWinEventHook(event, event, nullptr, changed, pid_,
                               event == EVENT_OBJECT_DESTROY ? 0 : editThread_, WINEVENT_OUTOFCONTEXT);
    }

    HWND focused() const {
        GUITHREADINFO info{};
        info.cbSize = sizeof(info);
        return GetGUIThreadInfo(rootThread_, &info) && info.hwndActive == root_ ? info.hwndFocus : nullptr;
    }

    bool query(UINT message, DWORD_PTR& result) const {
        return SendMessageTimeoutW(edit_, message, 0, 0, flags, timeout_ms, &result) != 0;
    }

    bool writable() const {
        DWORD pid = 0;
        wchar_t name[64]{};
        DWORD_PTR password = 0;
        const auto style = GetWindowLongPtrW(edit_, GWL_STYLE);
        return GetWindowThreadProcessId(root_, &pid) == rootThread_ && pid == pid_
            && GetWindowThreadProcessId(edit_, &pid) == editThread_ && pid == pid_
            && GetAncestor(edit_, GA_ROOT) == root_ && IsWindowVisible(edit_)
            && IsWindowEnabled(root_) && IsWindowEnabled(edit_) && !IsIconic(root_)
            && GetClassNameW(edit_, name, 64)
            && (!_wcsicmp(name, L"Edit") || !_wcsicmp(name, L"RichEdit20W")
                || !_wcsicmp(name, L"RichEdit50W") || !_wcsicmp(name, L"RichEditD2DPT"))
            && style && !(style & (ES_PASSWORD | ES_READONLY | ES_NUMBER))
            && query(EM_GETPASSWORDCHAR, password) && !password;
    }

    // EM_GETSEL 的打包返回值只能表示 16 位位置。拒绝截断和覆盖选中文本。
    bool snapshot(DWORD_PTR& length, DWORD_PTR& caret) const {
        DWORD_PTR selection = 0;
        if (!query(WM_GETTEXTLENGTH, length) || length >= 65535 || !query(EM_GETSEL, selection)
            || LOWORD(selection) != HIWORD(selection) || LOWORD(selection) > length) return false;
        caret = LOWORD(selection);
        return true;
    }

    bool unchanged() const {
        DWORD_PTR length = 0, caret = 0;
        return writable() && snapshot(length, caret) && length == length_ && caret == caret_;
    }
};
} // namespace voice
