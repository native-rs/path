#![allow(non_upper_case_globals)]
//! Windows UI Automation (UIA) provider for RustyFiles's Open / Save / Folder picker window.
//!
//! GPUI draws its controls on a single DirectComposition surface without Win32 child `HWND`s, so UIA-based screen readers and
//! automation tools cannot otherwise inspect the picker. Subclassing the window exposes
//! the standard file name and command IDs, plus checkboxes declared by the calling app.

use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::{
    IInvokeProvider, IInvokeProvider_Impl, IRawElementProviderFragment, IRawElementProviderFragment_Impl,
    IRawElementProviderFragmentRoot, IRawElementProviderFragmentRoot_Impl, IRawElementProviderSimple, IRawElementProviderSimple_Impl,
    IToggleProvider, IToggleProvider_Impl, IValueProvider, IValueProvider_Impl, NavigateDirection, NavigateDirection_FirstChild, NavigateDirection_LastChild,
    NavigateDirection_NextSibling, NavigateDirection_Parent, NavigateDirection_PreviousSibling, ProviderOptions,
    ProviderOptions_ServerSideProvider, ProviderOptions_UseComThreading, UIA_AutomationIdPropertyId, UIA_ButtonControlTypeId,
    ToggleState, ToggleState_Off, ToggleState_On, UIA_CheckBoxControlTypeId, UIA_ClassNamePropertyId, UIA_ControlTypePropertyId, UIA_EditControlTypeId, UIA_E_ELEMENTNOTENABLED, UIA_InvokePatternId, UIA_IsEnabledPropertyId,
    UIA_IsInvokePatternAvailablePropertyId, UIA_IsKeyboardFocusablePropertyId, UIA_IsValuePatternAvailablePropertyId,
    UIA_NamePropertyId, UIA_PATTERN_ID, UIA_PROPERTY_ID, UIA_TogglePatternId, UIA_IsTogglePatternAvailablePropertyId, UIA_ValuePatternId, UIA_WindowControlTypeId, UiaAppendRuntimeId,
    StructureChangeType_ChildrenInvalidated, UIA_IsOffscreenPropertyId, UiaClientsAreListening, UiaDisconnectProvider,
    UiaHostProviderFromHwnd, UiaRaiseStructureChangedEvent, UiaRect, UiaReturnRawElementProvider, UiaRootObjectId,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, WM_GETOBJECT, WM_NCDESTROY};
use windows::core::{BSTR, IUnknown, IUnknownImpl, Interface, PCWSTR, Result, implement};

const SUBCLASS_ID: usize = 0x5246_5549; // "RFUI"

/// Commands sent from UIA clients back to the GPUI picker window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickerUiaCmd {
    SetName(String),
    SetCheckbox(u32, bool),
    FocusCheckbox(u32),
    Accept,
    Cancel,
}

#[derive(Debug, Clone)]
pub struct PickerUiaCheck {
    pub id: u32,
    pub label: String,
    pub enabled: bool,
    pub visible: bool,
    pub checked: bool,
}

/// Static labels and initial state used to expose the picker over UIA.
#[derive(Debug, Clone)]
pub struct PickerUiaConfig {
    pub title: String,
    pub edit_label: String,
    pub ok_label: String,
    /// The Cancel button's name in the interface's language (it was always "Cancel").
    pub cancel_label: String,
    pub initial_name: String,
    pub checks: Vec<PickerUiaCheck>,
}

/// The parts of the picker a UIA client sees, for [`PickerUiaHandle::set_bounds`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerPart {
    Name,
    Accept,
    Cancel,
    Checkbox(u32),
}

struct SharedState {
    hwnd: isize,
    title: String,
    edit_label: String,
    ok_label: String,
    cancel_label: String,
    name: Mutex<String>,
    /// Where each part was last drawn, in the window's client pixels (left, top, width, height), in `ChildKind::index` order: what a
    /// screen reader outlines. `None` until the first frame; then the estimate below is used.
    drawn: Mutex<Vec<Option<(i32, i32, i32, i32)>>>,
    checks: Mutex<Vec<PickerUiaCheck>>,
    focused_check: Mutex<Option<usize>>,
    /// Cleared deterministically when `PickerUiaHandle` drops (or on `WM_NCDESTROY`) so any lingering COM reference held by
    /// UIAutomationCore cannot keep the UI command channel open after the picker closes.
    on_cmd: Mutex<Option<Box<dyn Fn(PickerUiaCmd) + Send + Sync>>>,
}

impl SharedState {
    fn children(&self) -> Vec<ChildKind> {
        let checks = self.checks.lock().unwrap_or_else(|p| p.into_inner());
        let visible = checks.iter().enumerate().filter_map(|(i, check)| check.visible.then_some(ChildKind::Checkbox(i)));
        std::iter::once(ChildKind::Edit)
            .chain(visible)
            .chain([ChildKind::Accept, ChildKind::Cancel])
            .collect()
    }

    fn check_index(&self, id: u32) -> Option<usize> {
        self.checks.lock().unwrap_or_else(|p| p.into_inner()).iter().position(|check| check.id == id)
    }

    fn emit(&self, cmd: PickerUiaCmd) {
        if let Some(cb) = self.on_cmd.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
            cb(cmd);
        }
    }

    fn clear_callback(&self) {
        *self.on_cmd.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }

    fn window_rect(&self) -> UiaRect {
        let mut r = RECT::default();
        if self.hwnd != 0 && unsafe { GetWindowRect(HWND(self.hwnd as *mut c_void), &mut r) }.is_ok() {
            UiaRect {
                left: r.left as f64,
                top: r.top as f64,
                width: (r.right - r.left).max(1) as f64,
                height: (r.bottom - r.top).max(1) as f64,
            }
        } else {
            UiaRect { left: 0.0, top: 0.0, width: 800.0, height: 600.0 }
        }
    }

    fn child_rect(&self, kind: ChildKind) -> UiaRect {
        let drawn = self.drawn.lock().unwrap_or_else(|p| p.into_inner())[kind.index()];
        if let Some((l, t, w, h)) = drawn
            && self.hwnd != 0
        {
            let mut pt = POINT { x: l, y: t };
            if unsafe { ClientToScreen(HWND(self.hwnd as *mut c_void), &mut pt) }.as_bool() {
                return UiaRect { left: pt.x as f64, top: pt.y as f64, width: w.max(1) as f64, height: h.max(1) as f64 };
            }
        }
        let w = self.window_rect();
        let strip_h = 44.0_f64.min(w.height * 0.25).max(1.0);
        let top = w.top + (w.height - strip_h - 8.0).max(0.0);
        let btn_w = 96.0_f64.min(w.width * 0.2).max(24.0);
        match kind {
            ChildKind::Edit => UiaRect {
                left: w.left + 12.0,
                top,
                width: (w.width - btn_w * 2.0 - 48.0).max(40.0),
                height: strip_h,
            },
            ChildKind::Accept => UiaRect {
                left: w.left + (w.width - btn_w * 2.0 - 24.0).max(0.0),
                top,
                width: btn_w,
                height: strip_h,
            },
            ChildKind::Cancel => UiaRect {
                left: w.left + (w.width - btn_w - 12.0).max(0.0),
                top,
                width: btn_w,
                height: strip_h,
            },
            ChildKind::Checkbox(_) => UiaRect::default(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChildKind {
    Edit,
    Accept,
    Cancel,
    Checkbox(usize),
}

impl ChildKind {
    fn index(self) -> usize {
        match self {
            Self::Edit => 0,
            Self::Accept => 1,
            Self::Cancel => 2,
            Self::Checkbox(i) => 3 + i,
        }
    }
}

fn runtime_id_array(child_id: i32) -> Result<*mut windows::Win32::System::Com::SAFEARRAY> {
    unsafe {
        let psa = SafeArrayCreateVector(VT_I4, 0, 2);
        if psa.is_null() {
            return Err(windows::Win32::Foundation::E_OUTOFMEMORY.into());
        }
        let vals = [UiaAppendRuntimeId as i32, child_id];
        for (i, v) in vals.iter().enumerate() {
            let idx = i as i32;
            SafeArrayPutElement(psa, &idx, (v as *const i32).cast())?;
        }
        Ok(psa)
    }
}

#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IRawElementProviderFragmentRoot)]
struct RootProvider {
    state: Arc<SharedState>,
}

impl RootProvider {
    fn child(&self, kind: ChildKind) -> IRawElementProviderFragment {
        make_child(&self.state, kind)
    }
}

impl IRawElementProviderSimple_Impl for RootProvider_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }

    fn GetPatternProvider(&self, _patternid: UIA_PATTERN_ID) -> Result<IUnknown> {
        Err(windows::core::Error::empty())
    }

    fn GetPropertyValue(&self, propertyid: UIA_PROPERTY_ID) -> Result<VARIANT> {
        match propertyid {
            UIA_ControlTypePropertyId => Ok(VARIANT::from(UIA_WindowControlTypeId.0)),
            UIA_NamePropertyId => Ok(VARIANT::from(BSTR::from(self.state.title.as_str()))),
            UIA_IsEnabledPropertyId => Ok(VARIANT::from(true)),
            _ => Ok(VARIANT::default()),
        }
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        if self.state.hwnd == 0 {
            return Err(windows::core::Error::empty());
        }
        unsafe { UiaHostProviderFromHwnd(HWND(self.state.hwnd as *mut c_void)) }
    }
}

impl IRawElementProviderFragment_Impl for RootProvider_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        match direction {
            NavigateDirection_FirstChild => Ok(self.child(ChildKind::Edit)),
            NavigateDirection_LastChild => Ok(self.child(ChildKind::Cancel)),
            _ => Err(windows::core::Error::empty()),
        }
    }

    fn GetRuntimeId(&self) -> Result<*mut windows::Win32::System::Com::SAFEARRAY> {
        runtime_id_array(0)
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(self.state.window_rect())
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut windows::Win32::System::Com::SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        self.as_interface::<IRawElementProviderSimple>().cast()
    }
}

impl IRawElementProviderFragmentRoot_Impl for RootProvider_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        for kind in self.state.children() {
            let r = self.state.child_rect(kind);
            if r.width > 0. && r.height > 0. && x >= r.left && x <= r.left + r.width && y >= r.top && y <= r.top + r.height {
                return Ok(self.child(kind));
            }
        }
        self.as_interface::<IRawElementProviderSimple>().cast()
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        let focused = *self.state.focused_check.lock().unwrap_or_else(|p| p.into_inner());
        Ok(self.child(focused.map_or(ChildKind::Edit, ChildKind::Checkbox)))
    }
}

#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IValueProvider)]
struct EditProvider {
    state: Arc<SharedState>,
}

impl IRawElementProviderSimple_Impl for EditProvider_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }

    fn GetPatternProvider(&self, patternid: UIA_PATTERN_ID) -> Result<IUnknown> {
        if patternid == UIA_ValuePatternId {
            self.as_interface::<IValueProvider>().cast()
        } else {
            Err(windows::core::Error::empty())
        }
    }

    fn GetPropertyValue(&self, propertyid: UIA_PROPERTY_ID) -> Result<VARIANT> {
        match propertyid {
            UIA_ControlTypePropertyId => Ok(VARIANT::from(UIA_EditControlTypeId.0)),
            UIA_NamePropertyId => Ok(VARIANT::from(BSTR::from(self.state.edit_label.as_str()))),
            UIA_AutomationIdPropertyId => Ok(VARIANT::from(BSTR::from("1001"))),
            UIA_ClassNamePropertyId => Ok(VARIANT::from(BSTR::from("Edit"))),
            UIA_IsEnabledPropertyId | UIA_IsKeyboardFocusablePropertyId | UIA_IsValuePatternAvailablePropertyId => Ok(VARIANT::from(true)),
            _ => Ok(VARIANT::default()),
        }
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        Err(windows::core::Error::empty())
    }
}

impl IRawElementProviderFragment_Impl for EditProvider_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        navigate_child(&self.state, ChildKind::Edit, direction)
    }

    fn GetRuntimeId(&self) -> Result<*mut windows::Win32::System::Com::SAFEARRAY> {
        runtime_id_array(ChildKind::Edit.index() as i32 + 1)
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(self.state.child_rect(ChildKind::Edit))
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut windows::Win32::System::Com::SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        let root: IRawElementProviderFragmentRoot = RootProvider { state: self.state.clone() }.into();
        Ok(root)
    }
}

impl IValueProvider_Impl for EditProvider_Impl {
    fn SetValue(&self, val: &PCWSTR) -> Result<()> {
        let text = unsafe { val.to_string() }.unwrap_or_default();
        *self.state.name.lock().unwrap_or_else(|p| p.into_inner()) = text.clone();
        self.state.emit(PickerUiaCmd::SetName(text));
        Ok(())
    }

    fn Value(&self) -> Result<BSTR> {
        let text = self.state.name.lock().unwrap_or_else(|p| p.into_inner()).clone();
        Ok(BSTR::from(text))
    }

    fn IsReadOnly(&self) -> Result<windows::core::BOOL> {
        Ok(false.into())
    }
}

#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IInvokeProvider)]
struct ButtonProvider {
    state: Arc<SharedState>,
    kind: ChildKind,
}

impl IRawElementProviderSimple_Impl for ButtonProvider_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }

    fn GetPatternProvider(&self, patternid: UIA_PATTERN_ID) -> Result<IUnknown> {
        if patternid == UIA_InvokePatternId {
            self.as_interface::<IInvokeProvider>().cast()
        } else {
            Err(windows::core::Error::empty())
        }
    }

    fn GetPropertyValue(&self, propertyid: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let (auto_id, name) = match self.kind {
            ChildKind::Accept => ("1", self.state.ok_label.as_str()),
            ChildKind::Cancel => ("2", self.state.cancel_label.as_str()),
            _ => unreachable!(),
        };
        match propertyid {
            UIA_ControlTypePropertyId => Ok(VARIANT::from(UIA_ButtonControlTypeId.0)),
            UIA_NamePropertyId => Ok(VARIANT::from(BSTR::from(name))),
            UIA_AutomationIdPropertyId => Ok(VARIANT::from(BSTR::from(auto_id))),
            UIA_ClassNamePropertyId => Ok(VARIANT::from(BSTR::from("Button"))),
            UIA_IsEnabledPropertyId | UIA_IsKeyboardFocusablePropertyId | UIA_IsInvokePatternAvailablePropertyId => Ok(VARIANT::from(true)),
            _ => Ok(VARIANT::default()),
        }
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        Err(windows::core::Error::empty())
    }
}

impl IRawElementProviderFragment_Impl for ButtonProvider_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        navigate_child(&self.state, self.kind, direction)
    }

    fn GetRuntimeId(&self) -> Result<*mut windows::Win32::System::Com::SAFEARRAY> {
        runtime_id_array(self.kind.index() as i32 + 1)
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(self.state.child_rect(self.kind))
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut windows::Win32::System::Com::SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        let root: IRawElementProviderFragmentRoot = RootProvider { state: self.state.clone() }.into();
        Ok(root)
    }
}

impl IInvokeProvider_Impl for ButtonProvider_Impl {
    fn Invoke(&self) -> Result<()> {
        let cmd = match self.kind {
            ChildKind::Accept => PickerUiaCmd::Accept,
            ChildKind::Cancel => PickerUiaCmd::Cancel,
            _ => return Ok(()),
        };
        self.state.emit(cmd);
        Ok(())
    }
}

fn navigate_child(state: &Arc<SharedState>, kind: ChildKind, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
    let sibling = |offset: isize| {
        let children = state.children();
        let index = children.iter().position(|child| *child == kind)
            .and_then(|i| i.checked_add_signed(offset));
        index.and_then(|i| children.get(i)).copied()
            .map(|child| make_child(state, child)).ok_or_else(windows::core::Error::empty)
    };
    match direction {
        NavigateDirection_Parent => {
            let root: IRawElementProviderFragment = RootProvider { state: state.clone() }.into();
            Ok(root)
        }
        NavigateDirection_PreviousSibling => sibling(-1),
        NavigateDirection_NextSibling => sibling(1),
        _ => Err(windows::core::Error::empty()),
    }
}

fn make_child(state: &Arc<SharedState>, kind: ChildKind) -> IRawElementProviderFragment {
    match kind {
        ChildKind::Edit => EditProvider { state: state.clone() }.into(),
        ChildKind::Accept => ButtonProvider { state: state.clone(), kind: ChildKind::Accept }.into(),
        ChildKind::Cancel => ButtonProvider { state: state.clone(), kind: ChildKind::Cancel }.into(),
        ChildKind::Checkbox(index) => CheckProvider { state: state.clone(), index }.into(),
    }
}

#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IToggleProvider)]
struct CheckProvider {
    state: Arc<SharedState>,
    index: usize,
}

impl IRawElementProviderSimple_Impl for CheckProvider_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }

    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        if pattern == UIA_TogglePatternId {
            self.as_interface::<IToggleProvider>().cast()
        } else {
            Err(windows::core::Error::empty())
        }
    }

    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let checks = self.state.checks.lock().unwrap_or_else(|p| p.into_inner());
        let check = &checks[self.index];
        match property {
            UIA_ControlTypePropertyId => Ok(VARIANT::from(UIA_CheckBoxControlTypeId.0)),
            UIA_NamePropertyId => Ok(VARIANT::from(BSTR::from(check.label.as_str()))),
            UIA_AutomationIdPropertyId => Ok(VARIANT::from(BSTR::from(format!("PathOption{}", check.id)))),
            UIA_ClassNamePropertyId => Ok(VARIANT::from(BSTR::from("CheckBox"))),
            UIA_IsTogglePatternAvailablePropertyId => Ok(VARIANT::from(true)),
            UIA_IsEnabledPropertyId | UIA_IsKeyboardFocusablePropertyId => Ok(VARIANT::from(check.visible && check.enabled)),
            UIA_IsOffscreenPropertyId => Ok(VARIANT::from(!check.visible)),
            windows::Win32::UI::Accessibility::UIA_HasKeyboardFocusPropertyId => {
                Ok(VARIANT::from(*self.state.focused_check.lock().unwrap_or_else(|p| p.into_inner()) == Some(self.index)))
            }
            _ => Ok(VARIANT::default()),
        }
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        Err(windows::core::Error::empty())
    }
}

impl IRawElementProviderFragment_Impl for CheckProvider_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        navigate_child(&self.state, ChildKind::Checkbox(self.index), direction)
    }

    fn GetRuntimeId(&self) -> Result<*mut windows::Win32::System::Com::SAFEARRAY> {
        runtime_id_array(ChildKind::Checkbox(self.index).index() as i32 + 1)
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let visible = self.state.checks.lock().unwrap_or_else(|p| p.into_inner())[self.index].visible;
        Ok(if visible { self.state.child_rect(ChildKind::Checkbox(self.index)) } else { UiaRect::default() })
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut windows::Win32::System::Com::SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        let (id, enabled) = {
            let checks = self.state.checks.lock().unwrap_or_else(|p| p.into_inner());
            let check = &checks[self.index];
            (check.id, check.visible && check.enabled)
        };
        if !enabled {
            return Err(windows::core::Error::from_hresult(windows::core::HRESULT(UIA_E_ELEMENTNOTENABLED as i32)));
        }
        self.state.emit(PickerUiaCmd::FocusCheckbox(id));
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(RootProvider { state: self.state.clone() }.into())
    }
}

impl IToggleProvider_Impl for CheckProvider_Impl {
    fn Toggle(&self) -> Result<()> {
        let (id, value) = {
            let mut checks = self.state.checks.lock().unwrap_or_else(|p| p.into_inner());
            let check = &mut checks[self.index];
            if !check.visible || !check.enabled {
                return Err(windows::core::Error::from_hresult(windows::core::HRESULT(UIA_E_ELEMENTNOTENABLED as i32)));
            }
            check.checked = !check.checked;
            (check.id, check.checked)
        };
        self.state.emit(PickerUiaCmd::SetCheckbox(id, value));
        Ok(())
    }

    fn ToggleState(&self) -> Result<ToggleState> {
        let checks = self.state.checks.lock().unwrap_or_else(|p| p.into_inner());
        Ok(if checks[self.index].checked { ToggleState_On } else { ToggleState_Off })
    }
}

struct SubclassData {
    root: IRawElementProviderSimple,
    state: Arc<SharedState>,
}

unsafe extern "system" fn subclass_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _uid: usize, refdata: usize) -> LRESULT {
    if msg == WM_GETOBJECT && (lparam.0 as i32) == UiaRootObjectId && refdata != 0 {
        let data = unsafe { &*(refdata as *const SubclassData) };
        return unsafe { UiaReturnRawElementProvider(hwnd, wparam, lparam, &data.root) };
    }
    if msg == WM_NCDESTROY && refdata != 0 {
        if unsafe { RemoveWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID) }.as_bool() {
            let data = unsafe { Box::from_raw(refdata as *mut SubclassData) };
            data.state.clear_callback();
            let _ = unsafe { UiaDisconnectProvider(&data.root) };
        }
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// Handle kept by the picker session to sync the name box and keep the UIA subclass alive until the picker closes.
pub struct PickerUiaHandle {
    hwnd: isize,
    state: Arc<SharedState>,
    root: IRawElementProviderSimple,
    subclass_ptr: usize,
}

impl PickerUiaHandle {
    pub fn set_name(&self, name: &str) {
        *self.state.name.lock().unwrap_or_else(|p| p.into_inner()) = name.to_string();
    }

    pub fn update_checks(&self, updated: Vec<PickerUiaCheck>) {
        let visibility_changed = {
            let mut checks = self.state.checks.lock().unwrap_or_else(|p| p.into_inner());
            // Child providers keep their indices even when a control leaves the accessibility tree.
            if !checks.iter().map(|check| check.id).eq(updated.iter().map(|check| check.id)) {
                return;
            }
            let visibility_changed = checks.iter().zip(&updated).any(|(old, new)| old.visible != new.visible);
            if visibility_changed {
                let mut drawn = self.state.drawn.lock().unwrap_or_else(|p| p.into_inner());
                for (i, check) in updated.iter().enumerate() {
                    if !check.visible {
                        drawn[ChildKind::Checkbox(i).index()] = None;
                    }
                }
            }
            let mut focused = self.state.focused_check.lock().unwrap_or_else(|p| p.into_inner());
            if focused.is_some_and(|i| !updated[i].visible) {
                *focused = None;
            }
            *checks = updated;
            visibility_changed
        };
        if visibility_changed && unsafe { UiaClientsAreListening() }.as_bool() {
            let _ = unsafe { UiaRaiseStructureChangedEvent(&self.root, StructureChangeType_ChildrenInvalidated, std::ptr::null_mut(), 0) };
        }
    }

    pub fn set_focused_check(&self, id: Option<u32>) {
        let index = id.and_then(|id| self.state.check_index(id));
        *self.state.focused_check.lock().unwrap_or_else(|p| p.into_inner()) = index;
    }

    /// Where `part` was drawn, in the window's client pixels: UIA clients get its real place on the screen.
    pub fn set_bounds(&self, part: PickerPart, rect: (i32, i32, i32, i32)) {
        let i = match part {
            PickerPart::Name => ChildKind::Edit.index(),
            PickerPart::Accept => ChildKind::Accept.index(),
            PickerPart::Cancel => ChildKind::Cancel.index(),
            PickerPart::Checkbox(id) => {
                let Some(i) = self.state.check_index(id) else { return };
                ChildKind::Checkbox(i).index()
            }
        };
        self.state.drawn.lock().unwrap_or_else(|p| p.into_inner())[i] = Some(rect);
    }
}

impl Drop for PickerUiaHandle {
    fn drop(&mut self) {
        self.state.clear_callback();
        if self.hwnd != 0 {
            if unsafe { RemoveWindowSubclass(HWND(self.hwnd as *mut c_void), Some(subclass_proc), SUBCLASS_ID) }.as_bool() && self.subclass_ptr != 0 {
                let data = unsafe { Box::from_raw(self.subclass_ptr as *mut SubclassData) };
                let _ = unsafe { UiaDisconnectProvider(&data.root) };
            } else {
                let _ = unsafe { UiaDisconnectProvider(&self.root) };
            }
        }
    }
}

/// Attaches the UIA provider to `hwnd` via `SetWindowSubclass`. `on_cmd` is called directly from the provider when a UIA client sets
/// the file name or invokes Accept / Cancel, so the caller can push into an async channel without polling.
pub fn attach(hwnd: isize, cfg: PickerUiaConfig, on_cmd: impl Fn(PickerUiaCmd) + Send + Sync + 'static) -> Option<PickerUiaHandle> {
    if hwnd == 0 {
        return None;
    }
    let state = Arc::new(SharedState {
        hwnd,
        title: cfg.title,
        edit_label: cfg.edit_label,
        ok_label: cfg.ok_label,
        cancel_label: cfg.cancel_label,
        name: Mutex::new(cfg.initial_name),
        drawn: Mutex::new(vec![None; 3 + cfg.checks.len()]),
        checks: Mutex::new(cfg.checks),
        focused_check: Mutex::new(None),
        on_cmd: Mutex::new(Some(Box::new(on_cmd))),
    });
    let root: IRawElementProviderSimple = RootProvider { state: state.clone() }.into();
    let data = Box::new(SubclassData { root: root.clone(), state: state.clone() });
    let ptr = Box::into_raw(data) as usize;
    let ok = unsafe { SetWindowSubclass(HWND(hwnd as *mut c_void), Some(subclass_proc), SUBCLASS_ID, ptr) }.as_bool();
    if !ok {
        unsafe { drop(Box::from_raw(ptr as *mut SubclassData)) };
        return None;
    }
    Some(PickerUiaHandle { hwnd, state, root, subclass_ptr: ptr })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SendMessageW, WNDCLASSW, WS_OVERLAPPEDWINDOW,
    };

    #[test]
    fn picker_exposes_opt_in_checkboxes_and_keeps_disabled_state() {
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(SharedState {
            hwnd: 0,
            title: "Export".into(),
            edit_label: "Export as".into(),
            ok_label: "Export".into(),
            cancel_label: "Back".into(),
            name: Mutex::new("example.txt".into()),
            drawn: Mutex::new(vec![None; 5]),
            checks: Mutex::new(vec![
                PickerUiaCheck { id: 41, label: "Include details".into(), enabled: true, visible: true, checked: false },
                PickerUiaCheck { id: 42, label: "Read-only option".into(), enabled: false, visible: true, checked: true },
            ]),
            focused_check: Mutex::new(None),
            on_cmd: Mutex::new(Some(Box::new(move |cmd| { let _ = tx.send(cmd); }))),
        });
        let root: IRawElementProviderFragment = RootProvider { state: state.clone() }.into();
        let edit = unsafe { root.Navigate(NavigateDirection_FirstChild) }.unwrap();
        let check = unsafe { edit.Navigate(NavigateDirection_NextSibling) }.unwrap();
        let disabled = unsafe { check.Navigate(NavigateDirection_NextSibling) }.unwrap();
        let toggle: IToggleProvider = check.cast().unwrap();
        assert_eq!(unsafe { toggle.ToggleState() }.unwrap(), ToggleState_Off);
        unsafe { toggle.Toggle() }.unwrap();
        assert_eq!(unsafe { toggle.ToggleState() }.unwrap(), ToggleState_On);
        assert_eq!(rx.try_recv().unwrap(), PickerUiaCmd::SetCheckbox(41, true));
        assert!(unsafe { disabled.cast::<IToggleProvider>().unwrap().Toggle() }.is_err());
        state.checks.lock().unwrap()[0].visible = false;
        assert!(unsafe { toggle.Toggle() }.is_err());
        assert!(unsafe { check.SetFocus() }.is_err());
        assert_eq!(unsafe { check.BoundingRectangle() }.unwrap().width, 0.);
        let remaining = unsafe { edit.Navigate(NavigateDirection_NextSibling) }.unwrap();
        assert_eq!(unsafe { remaining.cast::<IToggleProvider>().unwrap().ToggleState() }.unwrap(), ToggleState_On);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn uia_tree_exposes_standard_ids_and_drives_value_and_invoke() {
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(SharedState {
            hwnd: 0,
            title: "Save As".into(),
            edit_label: "File name:".into(),
            ok_label: "Save".into(),
            cancel_label: "Cancel".into(),
            name: Mutex::new("initial.txt".into()),
            drawn: Mutex::new(vec![None; 3]),
            checks: Mutex::new(Vec::new()),
            focused_check: Mutex::new(None),
            on_cmd: Mutex::new(Some(Box::new(move |cmd| {
                let _ = tx.send(cmd);
            }))),
        });
        let root: IRawElementProviderFragment = RootProvider { state: state.clone() }.into();
        let edit = unsafe { root.Navigate(NavigateDirection_FirstChild) }.expect("edit");
        let accept = unsafe { edit.Navigate(NavigateDirection_NextSibling) }.expect("accept");
        let cancel = unsafe { accept.Navigate(NavigateDirection_NextSibling) }.expect("cancel");
        assert!(unsafe { cancel.Navigate(NavigateDirection_NextSibling) }.is_err());

        let edit_simple: IRawElementProviderSimple = edit.cast().unwrap();
        let aid = unsafe { edit_simple.GetPropertyValue(UIA_AutomationIdPropertyId) }.unwrap();
        assert_eq!(aid.to_string(), "1001");

        let val: IValueProvider = edit.cast().unwrap();
        assert_eq!(unsafe { val.Value() }.unwrap().to_string(), "initial.txt");
        let wide = crate::wide::wide("report.pdf");
        unsafe { val.SetValue(PCWSTR(wide.as_ptr())) }.unwrap();
        assert_eq!(unsafe { val.Value() }.unwrap().to_string(), "report.pdf");
        assert_eq!(rx.try_recv().unwrap(), PickerUiaCmd::SetName("report.pdf".into()));

        let accept_inv: IInvokeProvider = accept.cast().unwrap();
        unsafe { accept_inv.Invoke() }.unwrap();
        assert_eq!(rx.try_recv().unwrap(), PickerUiaCmd::Accept);

        let cancel_inv: IInvokeProvider = cancel.cast().unwrap();
        unsafe { cancel_inv.Invoke() }.unwrap();
        assert_eq!(rx.try_recv().unwrap(), PickerUiaCmd::Cancel);
    }

    #[test]
    fn subclass_answers_wm_getobject_and_releases_callback_on_drop() {
        unsafe extern "system" fn test_wnd_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap();
            let cls = crate::wide::wide("RfPickerUiaTestCls");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(test_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                Default::default(),
                PCWSTR(cls.as_ptr()),
                PCWSTR(cls.as_ptr()),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                400,
                300,
                None,
                None,
                Some(hinst.into()),
                None,
            )
            .expect("test window");
            let (tx, rx) = mpsc::channel();
            let handle = attach(
                hwnd.0 as isize,
                PickerUiaConfig {
                    title: "Save".into(),
                    edit_label: "File name:".into(),
                    ok_label: "Save".into(),
                    cancel_label: "Cancel".into(),
                    initial_name: "a.txt".into(),
                    checks: Vec::new(),
                },
                move |cmd| {
                    let _ = tx.send(cmd);
                },
            )
            .expect("attach");
            let res = SendMessageW(hwnd, WM_GETOBJECT, Some(WPARAM(0)), Some(LPARAM(UiaRootObjectId as isize)));
            assert_ne!(res.0, 0, "WM_GETOBJECT should return a UIA provider");
            drop(handle);
            assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected)), "dropping handle must close the command channel");
            let _ = DestroyWindow(hwnd);
        }
    }
}
