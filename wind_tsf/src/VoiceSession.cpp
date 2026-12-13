#include "VoiceSession.h"
#include "Globals.h"
#include "InsertAtSelection.h"

namespace wind::voice {
// 一次只读会话绑定光标，用户确认后在同一上下文申请一次写锁。
class Edit final : public ITfEditSession, public ITfTextEditSink {
public:
    Edit(std::unique_ptr<Channel> channel, ITfThreadMgr* manager, TfClientId client,
         Eligible eligible, DWORD flags)
        : channel_(std::move(channel)), manager_(manager), client_(client),
          eligible_(std::move(eligible)), flags_(flags) {
        manager_->AddRef();
    }

    STDMETHODIMP QueryInterface(REFIID iid, void** out) override {
        if (!out) return E_POINTER;
        *out = nullptr;
        if (iid == IID_IUnknown || iid == IID_ITfEditSession)
            *out = static_cast<ITfEditSession*>(this);
        else if (iid == IID_ITfTextEditSink)
            *out = static_cast<ITfTextEditSink*>(this);
        else return E_NOINTERFACE;
        AddRef();
        return S_OK;
    }
    STDMETHODIMP_(ULONG) AddRef() override { return InterlockedIncrement(&refs_); }
    STDMETHODIMP_(ULONG) Release() override {
        const LONG left = InterlockedDecrement(&refs_);
        if (!left) delete this;
        return left;
    }

    void begin() {
        if (manager_->GetFocus(&document_) != S_OK || !document_
            || document_->GetTop(&context_) != S_OK || !context_ || !valid()) {
            cancel();
            return;
        }
        // 普通焦点监听在 DocMgr 暂时置空时会解绑。听写期间独立监听原上下文。
        if (FAILED(context_->QueryInterface(IID_ITfSource, reinterpret_cast<void**>(&source_)))
            || !source_ || FAILED(source_->AdviseSink(IID_ITfTextEditSink,
                static_cast<ITfTextEditSink*>(this), &sink_)) || phase_ == Done) {
            stopListening();
            cancel();
            return;
        }
        request(TF_ES_READ);
    }

    void stopListening() {
        if (source_ && sink_ != TF_INVALID_COOKIE) {
            source_->UnadviseSink(sink_);
            sink_ = TF_INVALID_COOKIE;
        }
    }

    void cancel() {
        phase_ = Done;
        InterlockedExchange(&channel_->packet->state, Packet::Cancelled);
    }

    bool poll(bool stop) {
        if (phase_ == Done || expired()) return false;
        if (channel_->trigger && phase_ == Waiting) {
            if (!channel_->packet->matches() || (GetAsyncKeyState(VK_ESCAPE) & 0x8000)) return false;
            // 首次松开主键后才接受结束请求，防止长按自动重复。
            if (stop && released_) {
                auto& state = channel_->packet->state;
                if (state == Packet::Bound) return false;
                InterlockedCompareExchange(&state, Packet::Stopping, Packet::Recording);
            }
            if (!(GetAsyncKeyState(channel_->trigger) & 0x8000)) released_ = true;
        }
        if (phase_ == Waiting && WaitForSingleObject(channel_->process, 0) != WAIT_TIMEOUT) {
            if (!channel_->succeeded() || !valid()) return false;
            phase_ = Writing;
            deadline_ = GetTickCount64() + 2000;
            request(TF_ES_READWRITE);
        }
        return phase_ != Done;
    }

    void focus(ITfDocumentMgr* doc) {
        if (doc == document_) return;
        // Chromium 归还前台时会经过临时文档。只有确认中的切换可等待最终校验，
        // 原文档仍受编辑监听保护，申请写锁前和锁内都必须重新匹配原目标。
        if (!channel_->trigger && phase_ == Waiting
            && (!doc || channel_->packet->state == Packet::Returning)) return;
        cancel();
    }

    STDMETHODIMP OnEndEdit(ITfContext* context, TfEditCookie, ITfEditRecord* record) override {
        if (phase_ == Done || context != context_) return S_OK;
        BOOL moved = FALSE;
        IEnumTfRanges* changes = nullptr;
        if (!record || record->GetSelectionStatus(&moved) != S_OK || moved
            || record->GetTextAndPropertyUpdates(TF_GTP_INCL_TEXT, nullptr, 0, &changes) != S_OK
            || !changes) {
            cancel();
        } else {
            ITfRange* range = nullptr;
            ULONG fetched = 0;
            if (changes->Next(1, &range, &fetched) != S_FALSE || fetched) cancel();
            SafeRelease(range);
        }
        SafeRelease(changes);
        return S_OK;
    }

    STDMETHODIMP DoEditSession(TfEditCookie cookie) override {
        if ((phase_ != Reading && phase_ != Writing) || !valid()
            || !eligible_(context_, cookie) || phase_ == Done) return E_ABORT;
        TF_SELECTION selection{};
        ULONG count = 0;
        BOOL empty = FALSE;
        HRESULT hr = context_->GetSelection(cookie, TF_DEFAULT_SELECTION, 1, &selection, &count);
        if (hr != S_OK || count != 1 || !selection.range || selection.style.fInterimChar
            || selection.range->IsEmpty(cookie, &empty) != S_OK || !empty) {
            SafeRelease(selection.range);
            cancel();
            return E_ABORT;
        }
        if (phase_ == Done) {
            selection.range->Release();
            return E_ABORT;
        }
        if (phase_ == Reading) {
            hr = selection.range->Clone(&caret_);
            selection.range->Release();
            if (hr != S_OK || !caret_ || !valid()) return E_ABORT;
            phase_ = Waiting;
            deadline_ = channel_->started + 310000;
            InterlockedExchange(&channel_->packet->state, Packet::Bound);
            return S_OK;
        }
        LONG delta = 0;
        hr = selection.range->CompareStart(cookie, caret_, TF_ANCHOR_START, &delta);
        selection.range->Release();
        if (hr != S_OK || delta != 0 || !valid() || !channel_->succeeded()) return E_ABORT;
        // 写入可能同步触发 OnEndEdit。先消费本次结果，失败也不改投其它窗口。
        phase_ = Done;
        auto* packet = channel_->packet;
        return WindInsertAtSelection(context_, cookie, packet->text, packet->length, flags_);
    }

private:
    ~Edit() {
        SafeRelease(source_);
        SafeRelease(caret_);
        SafeRelease(context_);
        SafeRelease(document_);
        manager_->Release();
    }

    bool expired() const { return GetTickCount64() >= deadline_; }
    bool valid() const {
        if (phase_ == Done || expired() || !channel_->packet->matches()) return false;
        ITfDocumentMgr* doc = nullptr;
        ITfContext* top = nullptr;
        TF_STATUS status{};
        const bool ok = manager_->GetFocus(&doc) == S_OK && doc && doc == document_
            && doc->GetTop(&top) == S_OK && top && top == context_
            && top->GetStatus(&status) == S_OK && !(status.dwDynamicFlags & TF_SD_READONLY);
        SafeRelease(top);
        SafeRelease(doc);
        return ok && phase_ != Done && channel_->packet->matches();
    }

    void request(DWORD flags) {
        HRESULT session = E_FAIL;
        if (FAILED(context_->RequestEditSession(client_, this, flags | TF_ES_ASYNCDONTCARE, &session))
            || FAILED(session)) cancel();
    }

    LONG refs_ = 1;
    enum { Reading, Waiting, Writing, Done } phase_ = Reading;
    std::unique_ptr<Channel> channel_;
    ITfThreadMgr* manager_;
    TfClientId client_;
    Eligible eligible_;
    DWORD flags_;
    ITfDocumentMgr* document_ = nullptr;
    ITfContext* context_ = nullptr;
    ITfRange* caret_ = nullptr;
    ITfSource* source_ = nullptr;
    DWORD sink_ = TF_INVALID_COOKIE;
    bool released_ = false;
    ULONGLONG deadline_ = GetTickCount64() + 4000;
};

void Session::attach(HWND window) {
    std::lock_guard<std::mutex> guard(lock_);
    window_ = window;
}

void Session::detach() {
    cancel();
    std::lock_guard<std::mutex> guard(lock_);
    window_ = nullptr;
    pending_.reset();
}

void Session::launch(const std::wstring& path, DWORD nativeKey) {
    HWND window;
    const unsigned generation = generation_.load();
    {
        std::lock_guard<std::mutex> guard(lock_);
        if (busy_ && nativeKey) stopRequested_ = true;
        if (!window_ || pending_ || busy_) return;
        window = window_;
    }
    auto channel = std::make_unique<Channel>();
    if (!channel->launch(path, GetWindowThreadProcessId(window, nullptr), nativeKey)) return;
    std::lock_guard<std::mutex> guard(lock_);
    if (window == window_ && generation == generation_ && !busy_ && !pending_
        && PostMessageW(window, startMessage, 0, 0)) {
        pendingGeneration_ = generation;
        pending_ = std::move(channel);
    }
}

void Session::start(ITfThreadMgr* manager, TfClientId client, Eligible eligible,
                    DWORD insertFlags) {
    std::unique_ptr<Channel> channel;
    {
        std::lock_guard<std::mutex> guard(lock_);
        if (!pending_ || busy_) return;
        channel = std::move(pending_);
        if (!manager || pendingGeneration_ != generation_ || !SetTimer(window_, timer, 80, nullptr)) return;
        stopRequested_ = false;
        busy_ = true;
    }
    auto* edit = new Edit(std::move(channel), manager, client, std::move(eligible), insertFlags);
    edit_ = edit;
    edit->AddRef();
    edit->begin();
    edit->Release();
}

void Session::poll() {
    auto* edit = edit_;
    if (!edit) return;
    edit->AddRef();
    if (!edit->poll(stopRequested_.exchange(false)) && edit == edit_) cancel();
    edit->Release();
}

void Session::cancel() {
    ++generation_;
    auto* edit = edit_;
    if (!edit) return;
    edit_ = nullptr;
    KillTimer(window_, timer);
    edit->cancel();
    edit->stopListening();
    edit->Release();
    std::lock_guard<std::mutex> guard(lock_);
    busy_ = false;
}

void Session::focus(ITfDocumentMgr* document) {
    ++generation_;
    if (edit_) edit_->focus(document);
}

void Session::threadBlur() {
    // 确认前允许切到听写宿主，申请读写锁期间的焦点跳转一律作废。
    focus(nullptr);
}

} // namespace wind::voice
