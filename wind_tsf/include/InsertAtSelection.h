#pragma once

#include <msctf.h>

// 调用方持有对应上下文的写锁。文字已交给宿主后，移动光标失败也不能重复插入。
inline HRESULT WindInsertAtSelection(ITfContext* context, TfEditCookie cookie,
                                     const wchar_t* text, LONG length, DWORD flags) {
    ITfInsertAtSelection* insert = nullptr;
    HRESULT hr = context->QueryInterface(IID_ITfInsertAtSelection, reinterpret_cast<void**>(&insert));
    if (FAILED(hr) || !insert) return E_NOINTERFACE;
    ITfRange* result = nullptr;
    hr = insert->InsertTextAtSelection(cookie, flags, text, length, &result);
    insert->Release();
    if (result) {
        if (SUCCEEDED(hr) && SUCCEEDED(result->Collapse(cookie, TF_ANCHOR_END))) {
            TF_SELECTION end{};
            end.range = result;
            end.style.ase = TF_AE_NONE;
            context->SetSelection(cookie, 1, &end);
        }
        result->Release();
    }
    return hr;
}
