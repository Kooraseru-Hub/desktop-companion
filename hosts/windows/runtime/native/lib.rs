//! Native, non-activating Windows presentation and notification-area controls.
//! All HWND, icon and GDI ownership stays here; the application receives safe values.
#![cfg(target_os = "windows")]

mod flyout;

use anyhow::{Context, Result, bail, ensure};
use std::{
    cell::{Cell, RefCell},
    marker::PhantomData,
    path::PathBuf,
    ptr,
    rc::Rc,
    time::Duration,
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{LibraryLoader::GetModuleHandleW, Threading::*},
        UI::{
            Controls::{Dialogs::*, *},
            HiDpi::*,
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::GUID,
};

const CALLBACK: u32 = WM_APP + 1;
const ID: GUID = GUID::from_u128(0x131a83af_2cc4_4ca4_812c_c1c426be6185);
const CLASS: &[u16] = &[
    68, 101, 115, 107, 116, 111, 112, 67, 111, 109, 112, 97, 110, 105, 111, 110, 0,
];

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}
fn check(value: windows_sys::core::BOOL, operation: &str) -> Result<()> {
    if value == 0 {
        bail!("{operation}: {}", std::io::Error::last_os_error());
    }
    Ok(())
}

/// Validated user intent emitted by native controls; the application owns the requested behavior.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Toggle,
    ChooseModel,
    Tracking,
    FootIk,
    Roaming,
    Quit,
    OpenMenu,
    OpenControls,
    ChooseArea,
    ResetArea,
    Area(Rect),
    ResizeArea { width: u32, height: u32 },
    LookTransition { milliseconds: u32, commit: bool },
    ChooseIdle,
    ChooseWalk,
    ChooseReference,
    ResetAnimations,
    FrameLimit { value: u32, commit: bool },
}

/// Control snapshot rendered by the flyout without transferring application-state ownership.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Controls {
    pub running: bool,
    pub tracking: bool,
    pub foot_ik: bool,
    pub roaming: bool,
    pub frame_limit: u32,
    pub look_transition_ms: u32,
    pub area: Option<Rect>,
}

/// Physical desktop rectangle; origins may be negative on secondary monitors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

struct State {
    events: RefCell<Vec<Event>>,
    explorer: u32,
    owner: Cell<HWND>,
    icon: Cell<HICON>,
    tray: Cell<bool>,
    overlay: Cell<HWND>,
    ui: flyout::State,
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // WM_NCCREATE installs a pointer into a stable Box owned longer than both HWNDs.
    if message == WM_NCCREATE {
        let create = unsafe { &*(lparam as *const CREATESTRUCTW) };
        unsafe {
            SetWindowLongPtrW(window, GWLP_USERDATA, create.lpCreateParams as isize);
        }
    }
    let state = unsafe { (GetWindowLongPtrW(window, GWLP_USERDATA) as *const State).as_ref() };
    if let Some(state) = state {
        if let Some(result) = flyout::message(state, window, message, wparam, lparam) {
            return result;
        }
        if message == CALLBACK {
            let notification = (lparam as u32) & 0xffff;
            // NIN_KEYSELECT is NIN_SELECT | NINF_KEY, per the Windows SDK.
            if notification == WM_CONTEXTMENU
                || notification == NIN_SELECT
                || notification == (NIN_SELECT | 1)
            {
                state
                    .events
                    .borrow_mut()
                    .push(if notification == WM_CONTEXTMENU {
                        Event::OpenMenu
                    } else {
                        Event::OpenControls
                    });
            }
            return 0;
        }
        if message == state.explorer && state.tray.get() && window == state.owner.get() {
            // Explorer restarts discard notification icons. Re-add without creating a new process.
            unsafe {
                add_icon(window, state.icon.get());
            }
            return 0;
        }
        if message == WM_CLOSE || (message == WM_ENDSESSION && wparam != 0) {
            state.events.borrow_mut().push(Event::Quit);
            return 0;
        }
        if window == state.overlay.get() {
            if message == WM_MOUSEACTIVATE {
                return MA_NOACTIVATE as isize;
            }
            if message == WM_NCHITTEST {
                return HTTRANSPARENT as isize;
            }
        }
    }
    match message {
        WM_QUERYENDSESSION => 1,
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

fn icon_data(window: HWND) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uFlags: NIF_GUID,
        guidItem: ID,
        ..Default::default()
    };
    let tip = wide("Desktop Companion");
    data.szTip[..tip.len()].copy_from_slice(&tip);
    data
}

unsafe fn add_icon(window: HWND, icon: HICON) -> bool {
    let mut data = icon_data(window);
    data.uFlags |= NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
    data.uCallbackMessage = CALLBACK;
    data.hIcon = icon;
    if unsafe { Shell_NotifyIconW(NIM_ADD, &data) } == 0 {
        return false;
    }
    data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    unsafe {
        Shell_NotifyIconW(NIM_SETVERSION, &data);
    }
    true
}

struct Bitmap {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    pixels: *mut u8,
    length: usize,
    width: u32,
    height: u32,
}

impl Bitmap {
    fn new(width: u32, height: u32) -> Result<Self> {
        ensure!(
            (1..=4096).contains(&width) && (1..=4096).contains(&height),
            "invalid overlay dimensions"
        );
        Self::surface(width, height)
    }

    /// Temporary selector surfaces can span several displays. Keep their allocation
    /// bounded independently of the much smaller avatar overlay.
    fn surface(width: u32, height: u32) -> Result<Self> {
        ensure!(
            (1..=16384).contains(&width)
                && (1..=16384).contains(&height)
                && width as u64 * height as u64 <= 33_554_432,
            "desktop selection exceeds the supported 32-megapixel surface budget"
        );
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let dc = unsafe { CreateCompatibleDC(ptr::null_mut()) };
        ensure!(!dc.is_null(), "creating overlay DC failed");
        let mut pixels = ptr::null_mut();
        let bitmap =
            unsafe { CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut pixels, ptr::null_mut(), 0) };
        if bitmap.is_null() || pixels.is_null() {
            unsafe {
                if !bitmap.is_null() {
                    DeleteObject(bitmap);
                }
                DeleteDC(dc);
            }
            bail!("creating overlay bitmap failed");
        }
        let previous = unsafe { SelectObject(dc, bitmap) };
        Ok(Self {
            dc,
            bitmap,
            previous,
            pixels: pixels.cast(),
            length: width as usize * height as usize * 4,
            width,
            height,
        })
    }

    fn write_bgra(&mut self, source: &[u8]) -> Result<()> {
        ensure!(
            source.len() == self.length,
            "bitmap pixel buffer length mismatch"
        );
        check(unsafe { GdiFlush() }, "finishing bitmap drawing")?;
        // SAFETY: CreateDIBSection allocated exactly length writable bytes. This
        // object owns that allocation, and the source is an independent Rust slice.
        // Flush completes queued GDI access before CPU writes begin.
        unsafe {
            ptr::copy_nonoverlapping(source.as_ptr(), self.pixels, self.length);
        }
        Ok(())
    }

    fn rgba(&self) -> Result<Vec<u8>> {
        check(unsafe { GdiFlush() }, "finishing bitmap drawing")?;
        // SAFETY: the owned top-down 32-bit DIB remains alive for this copy; its
        // allocation size was validated at construction. No borrowed view escapes.
        let source = unsafe { std::slice::from_raw_parts(self.pixels, self.length) };
        let mut rgba = Vec::with_capacity(self.length);
        for pixel in source.as_chunks::<4>().0 {
            rgba.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
        }
        Ok(rgba)
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

fn companion_icon() -> Result<HICON> {
    let mut bitmap = Bitmap::new(32, 32)?;
    // Small original companion face. Premultiplied pixels and an empty legacy mask.
    let mut pixels = vec![0u8; 32 * 32 * 4];
    for y in 0..32_i32 {
        for x in 0..32_i32 {
            let inside = (x - 16).pow(2) + (y - 16).pow(2) < 14 * 14;
            let eye = (x == 11 || x == 21) && (13..=17).contains(&y);
            let mouth = y == 22 && (13..=19).contains(&x);
            let color = if !inside {
                [0, 0, 0, 0]
            } else if eye || mouth {
                [48, 36, 24, 255]
            } else {
                [208, 218, 105, 255]
            };
            let at = ((y * 32 + x) * 4) as usize;
            pixels[at..at + 4].copy_from_slice(&color);
        }
    }
    bitmap.write_bgra(&pixels)?;
    unsafe {
        let mask = CreateBitmap(32, 32, 1, 1, [0u8; 128].as_ptr().cast());
        ensure!(!mask.is_null(), "creating tray icon mask failed");
        let info = ICONINFO {
            fIcon: 1,
            hbmMask: mask,
            hbmColor: bitmap.bitmap,
            ..Default::default()
        };
        let icon = CreateIconIndirect(&info);
        DeleteObject(mask);
        ensure!(!icon.is_null(), "creating companion tray icon failed");
        Ok(icon)
    }
}

/// UI-thread-owned host. Not Send/Sync: native window callbacks stay on their owner thread.
pub struct Host {
    owner: HWND,
    overlay: HWND,
    _state: Box<State>,
    bitmap: Option<Bitmap>,
    controls: Controls,
    mutex: HANDLE,
    timer: HANDLE,
    dpi_context: DPI_AWARENESS_CONTEXT,
    tray: bool,
    _thread: PhantomData<Rc<()>>,
}

impl Host {
    /// Creates thread-affine native windows and tray resources without activating the avatar.
    ///
    /// # Errors
    /// Reports native class, window, tray or bitmap initialization failure.
    pub fn new() -> Result<Self> {
        Self::create(true)
    }

    fn create(tray: bool) -> Result<Self> {
        let mut host = Self {
            owner: ptr::null_mut(),
            overlay: ptr::null_mut(),
            _state: Box::new(State {
                events: RefCell::new(Vec::new()),
                explorer: unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) },
                owner: Cell::new(ptr::null_mut()),
                icon: Cell::new(ptr::null_mut()),
                tray: Cell::new(false),
                overlay: Cell::new(ptr::null_mut()),
                ui: flyout::State::default(),
            }),
            bitmap: None,
            controls: Controls::default(),
            mutex: ptr::null_mut(),
            timer: ptr::null_mut(),
            dpi_context: ptr::null_mut(),
            tray: false,
            _thread: PhantomData,
        };
        unsafe {
            host.timer = CreateWaitableTimerExW(
                ptr::null(),
                ptr::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            );
            ensure!(!host.timer.is_null(), "creating frame timer failed");
            if tray {
                host.mutex = CreateMutexW(
                    ptr::null(),
                    0,
                    wide("Local\\Kooraseru.DesktopCompanion").as_ptr(),
                );
                ensure!(!host.mutex.is_null(), "creating instance mutex failed");
                ensure!(
                    GetLastError() != ERROR_ALREADY_EXISTS,
                    "Desktop Companion is already running in this session"
                );
            }
            host.dpi_context =
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            ensure!(
                !host.dpi_context.is_null(),
                "enabling physical desktop coordinates failed"
            );
            let instance = GetModuleHandleW(ptr::null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: CLASS.as_ptr(),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                ensure!(
                    GetLastError() == ERROR_CLASS_ALREADY_EXISTS,
                    "registering native host failed"
                );
            }
            let state = &*host._state as *const State as *const std::ffi::c_void;
            let title = wide("Desktop Companion");
            let styles = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            host.owner = CreateWindowExW(
                styles,
                CLASS.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                ptr::null_mut(),
                ptr::null_mut(),
                instance,
                state,
            );
            ensure!(!host.owner.is_null(), "creating tray owner failed");
            host.overlay = CreateWindowExW(
                styles | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST,
                CLASS.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                host.owner,
                ptr::null_mut(),
                instance,
                state,
            );
            ensure!(
                !host.overlay.is_null(),
                "creating transparent overlay failed"
            );
            host._state.owner.set(host.owner);
            host._state.overlay.set(host.overlay);
            if tray {
                host._state.icon.set(companion_icon()?);
                ensure!(
                    add_icon(host.owner, host._state.icon.get()),
                    "adding notification-area icon failed"
                );
                host.tray = true;
                host._state.tray.set(true);
            }
        }
        Ok(host)
    }

    /// Updates the flyout from an application-owned control snapshot.
    pub fn controls(&mut self, controls: Controls) {
        if self.controls != controls {
            self.controls = controls;
            flyout::sync(self);
        }
    }

    /// Processes pending native messages and returns requested application events.
    ///
    /// # Errors
    /// Reports native message-loop or control processing failure.
    pub fn pump(&mut self) -> Result<Vec<Event>> {
        unsafe {
            let mut message = MSG::default();
            while PeekMessageW(&mut message, ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                if message.message == WM_QUIT {
                    self._state.events.borrow_mut().push(Event::Quit);
                }
                if flyout::keyboard(self, &message) {
                    continue;
                }
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        let queued = std::mem::take(&mut *self._state.events.borrow_mut());
        let mut events = Vec::new();
        for event in queued {
            let event = if event == Event::OpenMenu {
                let Some(selected) = self.menu()? else {
                    continue;
                };
                selected
            } else {
                event
            };
            if event == Event::OpenControls {
                flyout::toggle(self)?;
            } else {
                events.push(event);
            }
        }
        Ok(events)
    }

    fn menu(&self) -> Result<Option<Event>> {
        unsafe {
            let menu = CreatePopupMenu();
            ensure!(!menu.is_null(), "creating tray menu failed");
            for (id, label, checked) in [
                (1, "Show companion", self.controls.running),
                (2, "Choose VRM model...", false),
                (3, "Follow cursor", self.controls.tracking),
                (4, "Foot IK", self.controls.foot_ik),
                (6, "Roaming", self.controls.roaming),
                (8, "Choose roaming area...", false),
                (7, "Quick controls...", false),
                (5, "Exit", false),
            ] {
                if AppendMenuW(
                    menu,
                    MF_STRING | if checked { MF_CHECKED } else { 0 },
                    id,
                    wide(label).as_ptr(),
                ) == 0
                {
                    DestroyMenu(menu);
                    bail!("populating tray menu failed");
                }
            }
            let mut point = POINT::default();
            GetCursorPos(&mut point);
            // Foreground permission is requested only in response to the user's tray click.
            SetForegroundWindow(self.owner);
            let choice = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                point.x,
                point.y,
                0,
                self.owner,
                ptr::null(),
            );
            PostMessageW(self.owner, WM_NULL, 0, 0);
            DestroyMenu(menu);
            Ok(match choice {
                1 => Some(Event::Toggle),
                2 => Some(Event::ChooseModel),
                3 => Some(Event::Tracking),
                4 => Some(Event::FootIk),
                5 => Some(Event::Quit),
                6 => Some(Event::Roaming),
                7 => Some(Event::OpenControls),
                8 => Some(Event::ChooseArea),
                _ => None,
            })
        }
    }

    /// Updates the displayed model and animation labels without changing their selection.
    pub fn status(&self, model: &str, animations: &str) {
        flyout::status(self, model, animations);
    }

    /// Selection is user initiated. Escape/focus loss keeps the existing area.
    pub fn choose_area(&self) -> Result<()> {
        flyout::select(self)
    }

    /// Interactive region configuration owns presentation until it is accepted or cancelled.
    pub fn selecting_area(&self) -> bool {
        flyout::selecting(&self._state.ui)
    }

    /// Resolves an explicit area or the primary work area in physical desktop pixels.
    ///
    /// # Errors
    /// Rejects areas that cannot be assigned to a connected display work area.
    pub fn resolve_area(&self, area: Option<Rect>) -> Result<Rect> {
        let Some(rect) = area else {
            return self.work_area();
        };
        self.validate_area(rect)?;
        Ok(rect)
    }

    /// Checks that a roaming rectangle fits within one connected display work area.
    ///
    /// # Errors
    /// Rejects invalid dimensions or out-of-bounds placement.
    pub fn validate_area(&self, rect: Rect) -> Result<()> {
        ensure!(
            (160..=8192).contains(&rect.width) && (180..=8192).contains(&rect.height),
            "Choose an area at least 160 by 180 pixels, no larger than 8192 pixels"
        );
        let native = RECT {
            left: rect.x,
            top: rect.y,
            right: rect
                .x
                .checked_add_unsigned(rect.width)
                .context("area horizontal overflow")?,
            bottom: rect
                .y
                .checked_add_unsigned(rect.height)
                .context("area vertical overflow")?,
        };
        unsafe {
            let monitor = MonitorFromRect(&native, MONITOR_DEFAULTTONULL);
            ensure!(
                !monitor.is_null(),
                "Selected display is disconnected; choose a new area"
            );
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            check(
                GetMonitorInfoW(monitor, &mut info),
                "reading selected display",
            )?;
            ensure!(
                native.left >= info.rcWork.left
                    && native.top >= info.rcWork.top
                    && native.right <= info.rcWork.right
                    && native.bottom <= info.rcWork.bottom,
                "Roaming area must fit inside one display work area"
            );
        }
        Ok(())
    }

    /// Opens native selection for motion data or a diagnostic reference recording.
    ///
    /// # Errors
    /// Reports dialog failure; cancellation returns None.
    pub fn choose_animation(&self, reference: bool) -> Result<Option<PathBuf>> {
        self.choose_file(if reference {
            "Mate model-bound poses (*.json)\0*.json\0\0"
        } else {
            "VRM animations (*.vrma)\0*.vrma\0\0"
        })
    }

    /// Opens native model selection without activating content.
    ///
    /// # Errors
    /// Reports dialog failure; cancellation returns None.
    pub fn choose_model(&self) -> Result<Option<PathBuf>> {
        self.choose_file("VRM models (*.vrm)\0*.vrm\0\0")
    }

    fn choose_file(&self, filter: &str) -> Result<Option<PathBuf>> {
        flyout::dismiss(self);
        let mut buffer = vec![0u16; 32768];
        let filter = wide(filter);
        let mut dialog = OPENFILENAMEW {
            lStructSize: size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: self.owner,
            lpstrFilter: filter.as_ptr(),
            lpstrFile: buffer.as_mut_ptr(),
            nMaxFile: buffer.len() as u32,
            Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
            ..Default::default()
        };
        if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
            let code = unsafe { CommDlgExtendedError() };
            ensure!(code == 0, "Windows model picker failed: {code:#x}");
            return Ok(None);
        }
        use std::os::windows::ffi::OsStringExt;
        let end = buffer
            .iter()
            .position(|c| *c == 0)
            .context("unterminated picker path")?;
        Ok(Some(std::ffi::OsString::from_wide(&buffer[..end]).into()))
    }

    /// Reads the primary display work area in physical pixels.
    ///
    /// # Errors
    /// Reports unavailable monitor work-area information.
    pub fn work_area(&self) -> Result<Rect> {
        unsafe {
            let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            check(
                GetMonitorInfoW(monitor, &mut info),
                "reading monitor work area",
            )?;
            let rect = info.rcWork;
            Ok(Rect {
                x: rect.left,
                y: rect.top,
                width: (rect.right - rect.left) as u32,
                height: (rect.bottom - rect.top) as u32,
            })
        }
    }

    /// Returns the global cursor position when the native query succeeds.
    pub fn cursor(&self) -> Option<(i32, i32)> {
        let mut point = POINT::default();
        (unsafe { GetCursorPos(&mut point) } != 0).then_some((point.x, point.y))
    }

    /// Returns the native window DPI scale relative to 96 DPI.
    pub fn scale(&self) -> f32 {
        unsafe { GetDpiForWindow(self.overlay).max(96) as f32 / 96.0 }
    }

    fn upload(&mut self, rect: Rect, pixels: &[u8]) -> Result<()> {
        if self
            .bitmap
            .as_ref()
            .is_none_or(|bitmap| bitmap.width != rect.width || bitmap.height != rect.height)
        {
            self.bitmap = Some(Bitmap::new(rect.width, rect.height)?);
        }
        let bitmap = self.bitmap.as_mut().unwrap();
        bitmap.write_bgra(pixels)?;
        unsafe {
            let position = POINT {
                x: rect.x,
                y: rect.y,
            };
            let size = SIZE {
                cx: rect.width as i32,
                cy: rect.height as i32,
            };
            let origin = POINT::default();
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            check(
                UpdateLayeredWindow(
                    self.overlay,
                    ptr::null_mut(),
                    &position,
                    &size,
                    bitmap.dc,
                    &origin,
                    0,
                    &blend,
                    ULW_ALPHA,
                ),
                "presenting companion",
            )
        }
    }

    /// Pixels must be top-down premultiplied BGRA, exactly width * height * 4 bytes.
    pub fn present(&mut self, rect: Rect, pixels: &[u8]) -> Result<()> {
        self.upload(rect, pixels)?;
        unsafe {
            ShowWindow(self.overlay, SW_SHOWNOACTIVATE);
        }
        Ok(())
    }

    /// Hides the avatar surface without changing the selected model or saved preferences.
    pub fn hide(&self) {
        unsafe {
            ShowWindow(self.overlay, SW_HIDE);
        }
    }

    /// Moves the native avatar surface without activating or focusing it.
    ///
    /// # Errors
    /// Reports native window-position failure.
    pub fn move_to(&self, x: i32, y: i32) -> Result<()> {
        unsafe {
            check(
                SetWindowPos(
                    self.overlay,
                    ptr::null_mut(),
                    x,
                    y,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
                ),
                "moving companion",
            )
        }
    }

    /// Clears the remembered notification error after a successful application operation.
    pub fn clear_error(&self) {
        flyout::error(self, "");
    }

    /// Reports an actionable application failure through native notification controls.
    pub fn notify_error(&self, text: &str) {
        flyout::error(self, text);
        eprintln!("{text}");
        if !self.tray {
            return;
        }
        let mut data = icon_data(self.owner);
        data.uFlags |= NIF_INFO;
        data.dwInfoFlags = NIIF_ERROR;
        for (out, value) in data.szInfo.iter_mut().take(255).zip(text.encode_utf16()) {
            *out = value;
        }
        let title = wide("Desktop Companion");
        data.szInfoTitle[..title.len()].copy_from_slice(&title);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }

    /// Waits for native input or the next presentation deadline.
    ///
    /// # Errors
    /// Reports native wait failure.
    pub fn wait(&self, duration: Duration) -> Result<()> {
        if duration.is_zero() {
            return Ok(());
        }
        unsafe {
            let deadline = -((duration.as_nanos() / 100).clamp(1, i64::MAX as u128) as i64);
            check(
                SetWaitableTimer(self.timer, &deadline, 0, None, ptr::null(), 0),
                "scheduling frame timer",
            )?;
            let result = MsgWaitForMultipleObjectsEx(
                1,
                &self.timer,
                INFINITE,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
            ensure!(result != WAIT_FAILED, "waiting for frame timer failed");
        }
        Ok(())
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        unsafe {
            if self.tray {
                Shell_NotifyIconW(NIM_DELETE, &icon_data(self.owner));
            }
            if !self.overlay.is_null() {
                DestroyWindow(self.overlay);
            }
            flyout::destroy(self);
            if !self.owner.is_null() {
                DestroyWindow(self.owner);
            }
            if !self._state.icon.get().is_null() {
                DestroyIcon(self._state.icon.get());
            }
            if !self.mutex.is_null() {
                CloseHandle(self.mutex);
            }
            if !self.timer.is_null() {
                CloseHandle(self.timer);
            }
            if !self.dpi_context.is_null() {
                SetThreadDpiAwarenessContext(self.dpi_context);
            }
        }
    }
}

/// Render the actual native controls into a memory bitmap without showing UI or changing focus.
pub fn selection_preview() -> Result<(u32, u32, Vec<u8>)> {
    let foreground = unsafe { GetForegroundWindow() };
    let host = Host::create(false)?;
    let result = flyout::selection_preview(&host)?;
    ensure!(
        unsafe { GetForegroundWindow() } == foreground,
        "selection preview changed focus"
    );
    Ok(result)
}

/// Render the actual native controls into a memory bitmap without showing UI or changing focus.
pub fn controls_preview() -> Result<(u32, u32, Vec<u8>)> {
    let foreground = unsafe { GetForegroundWindow() };
    let mut host = Host::create(false)?;
    host.controls(Controls {
        frame_limit: 60,
        look_transition_ms: 650,
        tracking: true,
        ..Default::default()
    });
    host.status(
        "Choose a VRM model to start",
        "VRMA playback: idle bundled / walk bundled",
    );
    flyout::ensure_panel(&host)?;
    let (width, height, pixels) = flyout::preview(&host)?;
    ensure!(
        unsafe { GetForegroundWindow() } == foreground,
        "preview changed focus"
    );
    Ok((width, height, pixels))
}

/// Exercises real HWND/GDI setup without showing UI, taking focus or adding a tray icon.
pub fn probe() -> Result<()> {
    let foreground = unsafe { GetForegroundWindow() };
    let mut host = Host::create(false)?;
    let styles = unsafe { GetWindowLongPtrW(host.overlay, GWL_EXSTYLE) } as u32;
    ensure!(
        styles & (WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED)
            == (WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED),
        "overlay safety styles missing"
    );
    host.upload(
        Rect {
            x: -4,
            y: -4,
            width: 2,
            height: 2,
        },
        &[0; 16],
    )?;
    ensure!(
        unsafe { IsWindowVisible(host.overlay) } == 0,
        "probe unexpectedly became visible"
    );
    ensure!(
        unsafe { GetForegroundWindow() } == foreground,
        "probe changed foreground window"
    );
    ensure!(
        host.work_area()?.height > 0,
        "monitor work area unavailable"
    );
    ensure!(host.pump()?.is_empty(), "unexpected native event");
    host.wait(Duration::from_millis(1))?;
    host.controls(Controls {
        frame_limit: 60,
        ..Default::default()
    });
    flyout::probe(&mut host, foreground)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn selector_native_paint_preserves_clear_pixels_and_covers_button_corners() {
        // The preview checks actual WM_PRINT output from white-erased child
        // surfaces, as well as the selected and dimmed background pixels.
        super::selection_preview().unwrap();
    }

    #[test]
    fn bitmap_copy_checks_lengths_and_owns_its_pixel_conversion() {
        let mut bitmap = super::Bitmap::new(1, 1).unwrap();
        assert!(bitmap.write_bgra(&[]).is_err());
        assert!(bitmap.write_bgra(&[0; 8]).is_err());
        bitmap.write_bgra(&[1, 2, 3, 255]).unwrap();
        assert_eq!(bitmap.rgba().unwrap(), [3, 2, 1, 255]);
    }

    #[test]
    fn hidden_windows_can_be_created_uploaded_and_destroyed_repeatedly() {
        for _ in 0..4 {
            super::probe().unwrap();
        }
    }
}
