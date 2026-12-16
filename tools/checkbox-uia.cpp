// Read the actual UI Automation tree using Windows' native Win32 provider.
#include <windows.h>
#include <uiautomation.h>
#include <wrl/client.h>
#include <cstdio>
#include <cstdlib>
using Microsoft::WRL::ComPtr;
int wmain(int argc, wchar_t **argv) {
    if (argc != 2 || FAILED(CoInitializeEx(nullptr,COINIT_MULTITHREADED))) return 10;
    auto h = reinterpret_cast<HWND>(_wcstoui64(argv[1], nullptr, 10));
    if (!IsWindow(h) || GetDlgCtrlID(h)!=101 || (GetWindowLongW(h,GWL_STYLE) & BS_TYPEMASK)!=BS_AUTOCHECKBOX) return 11;
    ComPtr<IUIAutomation> api;
    if (FAILED(CoCreateInstance(__uuidof(CUIAutomation),nullptr,CLSCTX_INPROC_SERVER,IID_PPV_ARGS(&api)))) return 12;
    ComPtr<IUIAutomationElement> item;
    if (FAILED(api->ElementFromHandle(h,&item)) || !item) return 13;
    CONTROLTYPEID type=0;
    BSTR text=nullptr;
    if (FAILED(item->get_CurrentControlType(&type)) || FAILED(item->get_CurrentName(&text)) || !text) return 14;
    printf("Windows UIA role %d; Checkbox role %d\n", type,UIA_CheckBoxControlTypeId);
    bool same = wcscmp(text,L"Открыть после обновления")==0;
    SysFreeString(text);
    if(!same) return 15;
    if(type!=UIA_CheckBoxControlTypeId) return 16;
    ComPtr<IUIAutomationTogglePattern> toggle;
    if (FAILED(item->GetCurrentPatternAs(UIA_TogglePatternId,IID_PPV_ARGS(&toggle))) || !toggle) return 17;
    ToggleState value;
    if(FAILED(toggle->get_CurrentToggleState(&value)) || value!=ToggleState_Off) return 18;
    if (FAILED(toggle->Toggle())) return 19;
    for (int i=0;i<30;i++) {
        if (SUCCEEDED(toggle->get_CurrentToggleState(&value)) && value==ToggleState_On) return 0;
        Sleep(50);
    }
    return 20;
}
