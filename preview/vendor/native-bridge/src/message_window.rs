//! Message-only window: the single Win32 object a resident process needs to receive
//! `WM_HOTKEY`, tray callbacks and its own posted messages without creating any UI.

/// `WM_HOTKEY`; `wparam` carries the hotkey id.
pub const WM_HOTKEY: u32 = 0x0312;
/// First message id free for application use (`WM_APP`).
pub const WM_APP: u32 = 0x8000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Message {
    pub id: u32,
    pub wparam: usize,
    pub lparam: isize,
}

/// Messages forwarded to the handler: hotkeys and everything from `WM_APP` up,
/// which covers tray callbacks and registered messages such as `TaskbarCreated`.
pub const fn is_forwarded(id: u32) -> bool {
    id == WM_HOTKEY || id >= WM_APP
}

#[cfg(windows)]
mod win {
    use super::{Message, is_forwarded};
    use std::{cell::RefCell, collections::VecDeque, io, ops::ControlFlow};
    use windows_sys::Win32::{
        Foundation::{ERROR_CLASS_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
            HWND_MESSAGE, MSG, PostMessageW, RegisterClassW, WNDCLASSW,
        },
    };

    thread_local! {
        static INBOX: RefCell<VecDeque<Message>> = const { RefCell::new(VecDeque::new()) };
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        id: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if is_forwarded(id) {
            INBOX.with(|inbox| inbox.borrow_mut().push_back(Message { id, wparam, lparam }));
            return 0;
        }
        unsafe { DefWindowProcW(hwnd, id, wparam, lparam) }
    }

    /// Invisible window bound to the thread that created it. Destroyed on drop.
    pub struct MessageWindow {
        hwnd: HWND,
    }

    impl MessageWindow {
        pub fn create() -> io::Result<Self> {
            let class: Vec<u16> = "native.bridge.message\0".encode_utf16().collect();
            let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
            let mut wc: WNDCLASSW = unsafe { std::mem::zeroed() };
            wc.lpfnWndProc = Some(wnd_proc);
            wc.hInstance = instance;
            wc.lpszClassName = class.as_ptr();
            if unsafe { RegisterClassW(&wc) } == 0
                && unsafe { GetLastError() } != ERROR_CLASS_ALREADY_EXISTS
            {
                return Err(io::Error::last_os_error());
            }
            let hwnd = unsafe {
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    std::ptr::null(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    std::ptr::null_mut(),
                    instance,
                    std::ptr::null(),
                )
            };
            if hwnd.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self { hwnd })
        }

        /// Handle for `RegisteredHotkey::register`, `TrayIcon::create` and [`post_message`].
        pub fn hwnd(&self) -> isize {
            self.hwnd as isize
        }

        /// Blocks on the thread's message queue and hands forwarded messages to `handler`
        /// until it returns `Break` or the thread receives `WM_QUIT`.
        pub fn run(&self, mut handler: impl FnMut(Message) -> ControlFlow<()>) -> io::Result<()> {
            let mut msg: MSG = unsafe { std::mem::zeroed() };
            loop {
                match unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } {
                    0 => return Ok(()),
                    -1 => return Err(io::Error::last_os_error()),
                    _ => unsafe {
                        DispatchMessageW(&msg);
                    },
                }
                while let Some(message) = INBOX.with(|inbox| inbox.borrow_mut().pop_front()) {
                    if handler(message).is_break() {
                        return Ok(());
                    }
                }
            }
        }
    }

    impl Drop for MessageWindow {
        fn drop(&mut self) {
            unsafe {
                DestroyWindow(self.hwnd);
            }
        }
    }

    /// Posts a message to a window from any thread, e.g. to wake the resident loop from a worker.
    pub fn post_message(hwnd: isize, message: Message) -> io::Result<()> {
        let ok = unsafe { PostMessageW(hwnd as HWND, message.id, message.wparam, message.lparam) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(windows)]
pub use win::{MessageWindow, post_message};
