//! App-owned Quick Settings-style flyout and explicit, cancellable desktop region selection.
//! Native buttons/trackbars retain keyboard and accessibility behavior; the avatar stays click-through.
use super::*;
use windows_sys::Win32::{
    Graphics::Dwm::*,
    UI::{Accessibility::*, Input::KeyboardAndMouse::*},
};

const PANEL: windows_sys::core::PCWSTR = windows_sys::w!("DesktopCompanionFlyout");
const SELECTOR: windows_sys::core::PCWSTR = windows_sys::w!("DesktopCompanionRegion");
const SHOW: usize = 100;
const TRACK: usize = 101;
const IK: usize = 102;
const ROAM: usize = 103;
const AREA: usize = 104;
const MODEL: usize = 105;
const RESET_AREA: usize = 106;
const APPLY_AREA: usize = 107;
const IDLE: usize = 108;
const WALK: usize = 109;
const REFERENCE: usize = 110;
const RESET_ANIMATIONS: usize = 111;
const EXIT: usize = 112;
const SETTINGS: usize = 113;
const FRAME: usize = 120;
const LOOK: usize = 121;
const WIDTH: usize = 122;
const HEIGHT: usize = 123;

#[derive(Default)]
pub(super) struct State {
    panel: Cell<HWND>,
    selector: Cell<HWND>,
    controls: Cell<Controls>,
    scale: Cell<f32>,
    font: Cell<HFONT>,
    tile_font: Cell<HFONT>,
    icon_font: Cell<HFONT>,
    background: Cell<HBRUSH>,
    foreground: Cell<u32>,
    accent: Cell<u32>,
    high_contrast: Cell<bool>,
    dirty_frame: Cell<bool>,
    dirty_look: Cell<bool>,
    expanded: Cell<bool>,
    model: RefCell<String>,
    animations: RefCell<String>,
    error: RefCell<String>,
}

fn item(window: HWND, id: usize) -> HWND {
    unsafe { GetDlgItem(window, id as i32) }
}

fn text(window: HWND, value: &str) {
    unsafe {
        SetWindowTextW(window, wide(value).as_ptr());
    }
}

fn fill(dc: HDC, rect: &RECT, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(dc, rect, brush);
        DeleteObject(brush);
    }
}

fn high_contrast() -> bool {
    let mut settings = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            settings.cbSize,
            (&mut settings as *mut HIGHCONTRASTW).cast(),
            0,
        ) != 0
            && settings.dwFlags & HCF_HIGHCONTRASTON != 0
    }
}

fn palette(state: &State) {
    unsafe {
        let contrast = high_contrast();
        state.high_contrast.set(contrast);
        let background = if contrast {
            GetSysColor(COLOR_WINDOW)
        } else {
            0x00252525
        };
        let foreground = if contrast {
            GetSysColor(COLOR_WINDOWTEXT)
        } else {
            0x00f4f4f4
        };
        let mut argb = 0;
        let mut opaque = 0;
        let accent = if !contrast && DwmGetColorizationColor(&mut argb, &mut opaque) >= 0 {
            ((argb >> 16) & 255) | (argb & 0xff00) | ((argb & 255) << 16)
        } else {
            GetSysColor(COLOR_HIGHLIGHT)
        };
        let previous = state.background.replace(CreateSolidBrush(background));
        if !previous.is_null() {
            DeleteObject(previous);
        }
        state.foreground.set(foreground);
        state.accent.set(accent);
    }
}

fn register(name: windows_sys::core::PCWSTR) -> Result<()> {
    let class = WNDCLASSW {
        lpfnWndProc: Some(procedure),
        hInstance: unsafe { GetModuleHandleW(ptr::null()) },
        hCursor: unsafe { LoadCursorW(ptr::null_mut(), IDC_ARROW) },
        lpszClassName: name,
        ..Default::default()
    };
    if unsafe { RegisterClassW(&class) } == 0 {
        ensure!(
            unsafe { GetLastError() } == ERROR_CLASS_ALREADY_EXISTS,
            "registering native flyout failed"
        );
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn child(
    host: &Host,
    class: windows_sys::core::PCWSTR,
    title: &str,
    id: usize,
    style: u32,
    rect: (i32, i32, i32, i32),
) -> Result<HWND> {
    let ui = &host._state.ui;
    let scaled = |v: i32| (v as f32 * ui.scale.get()).round() as i32;
    let window = unsafe {
        CreateWindowExW(
            0,
            class,
            wide(title).as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            scaled(rect.0),
            scaled(rect.1),
            scaled(rect.2),
            scaled(rect.3),
            ui.panel.get(),
            id as HMENU,
            GetModuleHandleW(ptr::null()),
            ptr::null(),
        )
    };
    ensure!(!window.is_null(), "creating flyout control failed: {title}");
    unsafe {
        SendMessageW(window, WM_SETFONT, ui.font.get() as usize, 1);
    }
    Ok(window)
}

pub(super) fn ensure_panel(host: &Host) -> Result<()> {
    let ui = &host._state.ui;
    if !ui.panel.get().is_null() {
        return Ok(());
    }
    register(PANEL)?;
    let area = host.work_area()?;
    let scale = host
        .scale()
        .min((area.height as f32 - 24.0) / 690.0)
        .max(0.5);
    ui.scale.set(scale);
    palette(ui);
    unsafe {
        ui.font.set(CreateFontW(
            -(14.0 * scale).round() as i32,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            DEFAULT_PITCH as u32,
            windows_sys::w!("Segoe UI"),
        ));
        for (target, size, family) in [
            (&ui.tile_font, 12, windows_sys::w!("Segoe UI")),
            (&ui.icon_font, 20, windows_sys::w!("Segoe Fluent Icons")),
        ] {
            let previous = target.replace(CreateFontW(
                -(size as f32 * scale).round() as i32,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                DEFAULT_PITCH as u32,
                family,
            ));
            if !previous.is_null() {
                DeleteObject(previous);
            }
            ensure!(!target.get().is_null(), "creating flyout icon fonts failed");
        }
        ensure!(!ui.font.get().is_null(), "creating flyout font failed");
        let panel = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            PANEL,
            windows_sys::w!("Desktop Companion quick controls"),
            WS_POPUP | WS_BORDER | WS_CLIPCHILDREN,
            0,
            0,
            (440.0 * scale) as i32,
            (690.0 * scale) as i32,
            host.owner,
            ptr::null_mut(),
            GetModuleHandleW(ptr::null()),
            (&*host._state as *const super::State).cast(),
        );
        ensure!(!panel.is_null(), "creating tray flyout failed");
        ui.panel.set(panel);
        let rounded = DWMWCP_ROUND;
        DwmSetWindowAttribute(
            panel,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&rounded as *const i32).cast(),
            size_of::<i32>() as u32,
        );
        let dark: i32 = 1;
        DwmSetWindowAttribute(
            panel,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&dark as *const i32).cast(),
            size_of::<i32>() as u32,
        );
        // Unsupported DWM decoration attributes fall back to an ordinary opaque panel.
    }
    let result = (|| -> Result<()> {
        child(
            host,
            windows_sys::w!("STATIC"),
            "Desktop Companion",
            200,
            0,
            (24, 18, 390, 28),
        )?;
        for (id, title, x, y) in [
            (SHOW, "Companion", 24, 56),
            (TRACK, "Follow cursor", 160, 56),
            (IK, "Foot ground IK", 296, 56),
            (ROAM, "Roaming", 24, 132),
            (AREA, "Choose area", 160, 132),
            (MODEL, "Choose model", 296, 132),
        ] {
            child(
                host,
                windows_sys::w!("BUTTON"),
                title,
                id,
                WS_TABSTOP | BS_OWNERDRAW as u32,
                (x, y, 120, 64),
            )?;
        }
        child(
            host,
            windows_sys::w!("STATIC"),
            "",
            201,
            0,
            (24, 214, 392, 24),
        )?;
        child(
            host,
            windows_sys::w!("STATIC"),
            "Width",
            202,
            0,
            (24, 249, 60, 24),
        )?;
        child(
            host,
            windows_sys::w!("EDIT"),
            "",
            WIDTH,
            WS_TABSTOP | WS_BORDER | ES_NUMBER as u32 | ES_AUTOHSCROLL as u32,
            (85, 245, 70, 28),
        )?;
        child(
            host,
            windows_sys::w!("STATIC"),
            "Height",
            208,
            0,
            (170, 249, 60, 24),
        )?;
        child(
            host,
            windows_sys::w!("EDIT"),
            "",
            HEIGHT,
            WS_TABSTOP | WS_BORDER | ES_NUMBER as u32 | ES_AUTOHSCROLL as u32,
            (235, 245, 70, 28),
        )?;
        child(
            host,
            windows_sys::w!("BUTTON"),
            "Apply",
            APPLY_AREA,
            WS_TABSTOP | BS_OWNERDRAW as u32,
            (320, 243, 96, 32),
        )?;
        child(
            host,
            windows_sys::w!("BUTTON"),
            "Use primary display work area",
            RESET_AREA,
            WS_TABSTOP | BS_OWNERDRAW as u32,
            (24, 282, 392, 32),
        )?;
        let initialization = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES,
        };
        unsafe {
            check(
                InitCommonControlsEx(&initialization),
                "initializing sliders",
            )?;
        }
        for (id, label, y, min, max) in [(FRAME, 203, 330, 0, 1000), (LOOK, 204, 404, 200, 3000)] {
            child(
                host,
                windows_sys::w!("STATIC"),
                "",
                label,
                0,
                (24, y, 392, 24),
            )?;
            let slider = child(
                host,
                TRACKBAR_CLASSW,
                if id == FRAME {
                    "Frame rate (0 is Unlimited)"
                } else {
                    "Look transition (milliseconds)"
                },
                id,
                WS_TABSTOP | TBS_HORZ | TBS_NOTICKS | TBS_FIXEDLENGTH,
                (24, y + 26, 392, 36),
            )?;
            unsafe {
                SendMessageW(
                    slider,
                    TBM_SETTHUMBLENGTH,
                    (36.0 * scale).round() as usize,
                    0,
                );
                SendMessageW(slider, TBM_SETRANGEMIN, 0, min);
                SendMessageW(slider, TBM_SETRANGEMAX, 1, max);
                SendMessageW(
                    slider,
                    TBM_SETPAGESIZE,
                    0,
                    if id == FRAME { 10 } else { 100 },
                );
            }
        }
        child(
            host,
            windows_sys::w!("STATIC"),
            "",
            205,
            0x00008000, // SS_PATHELLIPSIS (winuser.h)
            (24, 480, 392, 22),
        )?;
        for (id, title, x, y, w) in [
            (IDLE, "Idle animation...", 24, 510, 190),
            (WALK, "Walk animation...", 226, 510, 190),
            (REFERENCE, "Pose cache (diagnostic)...", 24, 552, 190),
            (RESET_ANIMATIONS, "Bundled animations", 226, 552, 190),
        ] {
            child(
                host,
                windows_sys::w!("BUTTON"),
                title,
                id,
                WS_TABSTOP | BS_OWNERDRAW as u32,
                (x, y, w, 34),
            )?;
        }
        child(
            host,
            windows_sys::w!("STATIC"),
            "",
            206,
            0x00008000, // SS_PATHELLIPSIS (winuser.h)
            (24, 600, 260, 52),
        )?;
        child(
            host,
            windows_sys::w!("BUTTON"),
            "Exit",
            EXIT,
            WS_TABSTOP | BS_OWNERDRAW as u32,
            (326, 614, 90, 36),
        )?;
        child(
            host,
            windows_sys::w!("BUTTON"),
            "More settings",
            SETTINGS,
            WS_TABSTOP | BS_OWNERDRAW as u32,
            (24, 614, 190, 36),
        )?;
        child(
            host,
            windows_sys::w!("STATIC"),
            &ui.error.borrow(),
            207,
            0x00004000,
            (24, 660, 392, 22),
        )?;
        Ok(())
    })();
    if result.is_err() {
        unsafe {
            DestroyWindow(ui.panel.replace(ptr::null_mut()));
        }
    }
    result?;
    sync(host);
    layout(&host._state);
    Ok(())
}

fn panel_height(ui: &State) -> i32 {
    if ui.expanded.get() { 690 } else { 450 }
}

/// Keep routine controls compact; detailed configuration is explicitly expanded.
fn layout(state: &super::State) {
    let ui = &state.ui;
    let panel = ui.panel.get();
    let expanded = ui.expanded.get();
    let scale = ui.scale.get();
    unsafe {
        for id in [
            201,
            202,
            208,
            WIDTH,
            HEIGHT,
            APPLY_AREA,
            RESET_AREA,
            204,
            LOOK,
            IDLE,
            WALK,
            REFERENCE,
            RESET_ANIMATIONS,
        ] {
            ShowWindow(item(panel, id), if expanded { SW_SHOW } else { SW_HIDE });
        }
        for (id, x, full_y, compact_y, width, height) in [
            (203, 24, 330, 220, 392, 24),
            (FRAME, 24, 356, 246, 392, 36),
            (205, 24, 480, 294, 392, if expanded { 22 } else { 42 }),
            (206, 24, 588, 342, 392, 24),
            (SETTINGS, 24, 614, 378, 190, 36),
            (EXIT, 326, 614, 378, 90, 36),
            (207, 24, 660, 420, 392, 22),
        ] {
            SetWindowPos(
                item(panel, id),
                ptr::null_mut(),
                (x as f32 * scale) as i32,
                (if expanded { full_y } else { compact_y } as f32 * scale) as i32,
                (width as f32 * scale) as i32,
                (height as f32 * scale) as i32,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        text(
            item(panel, SETTINGS),
            if expanded {
                "Fewer settings"
            } else {
                "More settings"
            },
        );
        let mut bounds = RECT::default();
        GetWindowRect(panel, &mut bounds);
        let height = (panel_height(ui) as f32 * scale) as i32;
        SetWindowPos(
            panel,
            ptr::null_mut(),
            bounds.left,
            bounds.bottom - height,
            (440.0 * scale) as i32,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        InvalidateRect(panel, ptr::null(), 1);
    }
}

pub(super) fn sync(host: &Host) {
    let ui = &host._state.ui;
    let previous = ui.controls.replace(host.controls);
    let panel = ui.panel.get();
    if panel.is_null() {
        return;
    }
    let controls = host.controls;
    for (id, title, on) in [
        (SHOW, "Companion", controls.running),
        (TRACK, "Follow cursor", controls.tracking),
        (IK, "Foot ground IK", controls.foot_ik),
        (ROAM, "Roaming", controls.roaming),
    ] {
        let value = format!("{title}\n{}", if on { "On" } else { "Off" });
        let mut buffer = [0u16; 128];
        let len =
            unsafe { GetWindowTextW(item(panel, id), buffer.as_mut_ptr(), buffer.len() as i32) };
        if String::from_utf16_lossy(&buffer[..len.max(0) as usize]) != value {
            text(item(panel, id), &value);
            unsafe {
                InvalidateRect(item(panel, id), ptr::null(), 0);
            }
        }
    }
    let area = controls.area.or_else(|| host.work_area().ok());
    if let Some(area) = area {
        text(
            item(panel, 201),
            &format!("Roaming area: {}, {}", area.x, area.y),
        );
        if previous.area != controls.area
            || unsafe { GetWindowTextLengthW(item(panel, WIDTH)) } == 0
        {
            text(item(panel, WIDTH), &area.width.to_string());
            text(item(panel, HEIGHT), &area.height.to_string());
        }
    }
    let limit = controls.frame_limit;
    text(
        item(panel, 203),
        &if limit == 0 {
            "Frame rate: Unlimited".into()
        } else {
            format!("Frame rate: {limit} FPS (0 = Unlimited)")
        },
    );
    text(
        item(panel, 204),
        &format!(
            "Look transition: {:.2} seconds",
            controls.look_transition_ms as f32 / 1000.0
        ),
    );
    unsafe {
        SendMessageW(item(panel, FRAME), TBM_SETPOS, 1, limit as isize);
        SendMessageW(
            item(panel, LOOK),
            TBM_SETPOS,
            1,
            controls.look_transition_ms as isize,
        );
        EnableWindow(item(panel, LOOK), controls.tracking as i32);
    }
    text(item(panel, 205), &ui.animations.borrow());
    text(item(panel, 206), &ui.model.borrow());
}

pub(super) fn error(host: &Host, message: &str) {
    *host._state.ui.error.borrow_mut() = message.into();
    let panel = host._state.ui.panel.get();
    if !panel.is_null() {
        text(item(panel, 207), message);
    }
}

pub(super) fn status(host: &Host, model: &str, animations: &str) {
    let ui = &host._state.ui;
    if *ui.model.borrow() != model || *ui.animations.borrow() != animations {
        *ui.model.borrow_mut() = model.into();
        *ui.animations.borrow_mut() = animations.into();
        sync(host);
    }
}

fn commit_sliders(state: &super::State) {
    let panel = state.ui.panel.get();
    if panel.is_null() {
        return;
    }
    let limit = unsafe { SendMessageW(item(panel, FRAME), WM_USER, 0, 0) } as u32;
    let look = unsafe { SendMessageW(item(panel, LOOK), WM_USER, 0, 0) } as u32;
    if state.ui.dirty_frame.replace(false) {
        state.events.borrow_mut().push(Event::FrameLimit {
            value: limit,
            commit: true,
        });
    }
    if state.ui.dirty_look.replace(false) {
        state.events.borrow_mut().push(Event::LookTransition {
            milliseconds: look,
            commit: true,
        });
    }
}

pub(super) fn dismiss(host: &Host) {
    if !host._state.ui.panel.get().is_null()
        && unsafe { IsWindowVisible(host._state.ui.panel.get()) } != 0
    {
        commit_sliders(&host._state);
    }
    unsafe {
        ShowWindow(host._state.ui.panel.get(), SW_HIDE);
    }
}

pub(super) fn toggle(host: &Host) -> Result<()> {
    ensure_panel(host)?;
    let panel = host._state.ui.panel.get();
    unsafe {
        if IsWindowVisible(panel) != 0 {
            dismiss(host);
            return Ok(());
        }
        let mut anchor = RECT::default();
        let identifier = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: host.owner,
            guidItem: ID,
            ..Default::default()
        };
        if Shell_NotifyIconGetRect(&identifier, &mut anchor) < 0 {
            let mut point = POINT::default();
            GetCursorPos(&mut point);
            anchor = RECT {
                left: point.x,
                top: point.y,
                right: point.x + 1,
                bottom: point.y + 1,
            };
        }
        let scale = host._state.ui.scale.get();
        let size = SIZE {
            cx: (440.0 * scale) as i32,
            cy: (panel_height(&host._state.ui) as f32 * scale) as i32,
        };
        let point = POINT {
            x: anchor.right,
            y: anchor.top,
        };
        let mut position = RECT::default();
        check(
            CalculatePopupWindowPosition(
                &point,
                &size,
                TPM_RIGHTALIGN | TPM_BOTTOMALIGN | TPM_WORKAREA,
                &anchor,
                &mut position,
            ),
            "positioning tray flyout",
        )?;
        SetWindowPos(
            panel,
            HWND_TOPMOST,
            position.left,
            position.top,
            size.cx,
            size.cy,
            SWP_NOACTIVATE,
        );
        ShowWindow(panel, SW_SHOWNORMAL);
        SetForegroundWindow(panel);
        SetFocus(item(panel, SHOW));
    }
    Ok(())
}

fn ensure_selector(host: &Host) -> Result<()> {
    register(SELECTOR)?;
    let ui = &host._state.ui;
    unsafe {
        if ui.selector.get().is_null() {
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED,
                SELECTOR,
                windows_sys::w!("Roaming area - resize or move, Enter applies, Escape cancels"),
                WS_POPUP | WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_CLIPCHILDREN,
                0,
                0,
                1,
                1,
                host.owner,
                ptr::null_mut(),
                GetModuleHandleW(ptr::null()),
                (&*host._state as *const super::State).cast(),
            );
            ensure!(!window.is_null(), "creating screen-area selector failed");
            ui.selector.set(window);
            check(
                SetLayeredWindowAttributes(window, 0, 190, LWA_ALPHA),
                "setting area selector opacity",
            )?;
        }
    }
    Ok(())
}

pub(super) fn select(host: &Host) -> Result<()> {
    dismiss(host);
    ensure_selector(host)?;
    let area = host
        .resolve_area(host.controls.area)
        .or_else(|_| host.work_area())?;
    let ui = &host._state.ui;
    unsafe {
        let window = ui.selector.get();
        // The outer frame is the selected screen rectangle, in physical pixels.
        // Windows owns resizing/moving, including keyboard sizing and cancellation.
        host.hide();
        SetWindowPos(
            window,
            HWND_TOPMOST,
            area.x,
            area.y,
            area.width as i32,
            area.height as i32,
            SWP_NOACTIVATE,
        );
        ShowWindow(window, SW_SHOWNORMAL);
        SetForegroundWindow(window);
        SetFocus(window);
    }
    Ok(())
}

pub(super) fn selecting(ui: &State) -> bool {
    !ui.selector.get().is_null() && unsafe { IsWindowVisible(ui.selector.get()) } != 0
}

fn close_selection(ui: &State) {
    unsafe {
        ShowWindow(ui.selector.get(), SW_HIDE);
    }
}

pub(super) fn keyboard(host: &Host, message: &MSG) -> bool {
    unsafe {
        let ui = &host._state.ui;
        if message.message == WM_KEYDOWN && message.wParam == VK_RETURN as usize && selecting(ui) {
            let mut bounds = RECT::default();
            if GetWindowRect(ui.selector.get(), &mut bounds) != 0 {
                close_selection(ui);
                host._state.events.borrow_mut().push(Event::Area(Rect {
                    x: bounds.left,
                    y: bounds.top,
                    width: bounds.right.abs_diff(bounds.left),
                    height: bounds.bottom.abs_diff(bounds.top),
                }));
            }
            return true;
        }
        if message.message == WM_KEYDOWN && message.wParam == VK_ESCAPE as usize {
            if IsWindowVisible(ui.selector.get()) != 0 {
                close_selection(ui);
                return true;
            }
            if IsWindowVisible(ui.panel.get()) != 0 {
                dismiss(host);
                return true;
            }
        }
        !ui.panel.get().is_null()
            && IsWindowVisible(ui.panel.get()) != 0
            && IsDialogMessageW(ui.panel.get(), message) != 0
    }
}

pub(super) fn message(
    state: &super::State,
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    let ui = &state.ui;
    if window == ui.selector.get() && !window.is_null() {
        match message {
            WM_CLOSE | WM_CANCELMODE => {
                close_selection(ui);
                return Some(0);
            }
            WM_SIZING | WM_MOVING => {
                let bounds = unsafe { &mut *(lparam as *mut RECT) };
                let monitor = unsafe { MonitorFromRect(bounds, MONITOR_DEFAULTTONEAREST) };
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if unsafe { GetMonitorInfoW(monitor, &mut info) } != 0 {
                    *bounds = constrain_region(*bounds, info.rcWork);
                }
                return Some(1);
            }
            WM_GETMINMAXINFO => {
                let info = unsafe { &mut *(lparam as *mut MINMAXINFO) };
                info.ptMinTrackSize = POINT { x: 160, y: 180 };
                info.ptMaxTrackSize = POINT { x: 8192, y: 8192 };
                return Some(0);
            }
            WM_ACTIVATE if wparam & 0xffff == WA_INACTIVE as usize => {
                close_selection(ui);
                return Some(0);
            }
            WM_ERASEBKGND => return Some(1),
            WM_PAINT => {
                unsafe {
                    let mut paint = PAINTSTRUCT::default();
                    let dc = BeginPaint(window, &mut paint);
                    let mut rect = RECT::default();
                    GetClientRect(window, &mut rect);
                    fill(dc, &rect, 0x00181818);
                    SetBkMode(dc, TRANSPARENT as i32);
                    SetTextColor(dc, 0x00ffffff);
                    let font = if ui.font.get().is_null() {
                        GetStockObject(DEFAULT_GUI_FONT)
                    } else {
                        ui.font.get()
                    };
                    let old_font = SelectObject(dc, font);
                    let help = wide("Move or resize this frame.\nEnter applies; Escape cancels.");
                    rect.top += 32;
                    DrawTextW(
                        dc,
                        help.as_ptr(),
                        help.len() as i32 - 1,
                        &mut rect,
                        DT_CENTER | DT_TOP | DT_WORDBREAK,
                    );
                    SelectObject(dc, old_font);
                    EndPaint(window, &paint);
                }
                return Some(0);
            }
            _ => {}
        }
        return None;
    }
    if window != ui.panel.get() || window.is_null() {
        return None;
    }
    match message {
        WM_ACTIVATE if wparam & 0xffff == WA_INACTIVE as usize => {
            commit_sliders(state);
            unsafe {
                ShowWindow(window, SW_HIDE);
            }
            Some(0)
        }
        WM_CLOSE => {
            commit_sliders(state);
            unsafe {
                ShowWindow(window, SW_HIDE);
            }
            Some(0)
        }
        WM_ERASEBKGND => {
            unsafe {
                let mut rect = RECT::default();
                GetClientRect(window, &mut rect);
                FillRect(wparam as HDC, &rect, ui.background.get());
            }
            Some(1)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN => {
            unsafe {
                SetTextColor(wparam as HDC, ui.foreground.get());
                SetBkColor(
                    wparam as HDC,
                    if ui.high_contrast.get() {
                        GetSysColor(COLOR_WINDOW)
                    } else {
                        0x00252525
                    },
                );
            }
            Some(ui.background.get() as isize)
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED => {
            palette(ui);
            unsafe {
                InvalidateRect(window, ptr::null(), 1);
            }
            Some(0)
        }
        WM_COMMAND if wparam >> 16 == BN_CLICKED as usize => {
            let event = match wparam & 0xffff {
                SETTINGS => {
                    ui.expanded.set(!ui.expanded.get());
                    layout(state);
                    None
                }
                SHOW => Some(Event::Toggle),
                TRACK => Some(Event::Tracking),
                IK => Some(Event::FootIk),
                ROAM => Some(Event::Roaming),
                AREA => Some(Event::ChooseArea),
                MODEL => Some(Event::ChooseModel),
                RESET_AREA => Some(Event::ResetArea),
                IDLE => Some(Event::ChooseIdle),
                WALK => Some(Event::ChooseWalk),
                REFERENCE => Some(Event::ChooseReference),
                RESET_ANIMATIONS => Some(Event::ResetAnimations),
                EXIT => Some(Event::Quit),
                APPLY_AREA => {
                    let mut valid = 0;
                    let width = unsafe { GetDlgItemInt(window, WIDTH as i32, &mut valid, 0) };
                    if valid == 0 {
                        return Some(0);
                    }
                    let height = unsafe { GetDlgItemInt(window, HEIGHT as i32, &mut valid, 0) };
                    if valid == 0 {
                        return Some(0);
                    }
                    Some(Event::ResizeArea { width, height })
                }
                2 => {
                    unsafe {
                        ShowWindow(window, SW_HIDE);
                    }
                    None
                }
                _ => None,
            };
            if let Some(event) = event {
                state.events.borrow_mut().push(event);
            }
            Some(0)
        }
        WM_HSCROLL => {
            let slider = lparam as HWND;
            let value = unsafe { SendMessageW(slider, WM_USER, 0, 0) } as u32;
            let commit = (wparam & 0xffff) as u32 == TB_ENDTRACK;
            let event = if slider == item(window, FRAME) {
                ui.dirty_frame.set(!commit);
                Event::FrameLimit { value, commit }
            } else if slider == item(window, LOOK) {
                ui.dirty_look.set(!commit);
                Event::LookTransition {
                    milliseconds: value,
                    commit,
                }
            } else {
                return None;
            };
            state.events.borrow_mut().push(event);
            Some(0)
        }
        WM_NOTIFY => {
            let header = unsafe { &*(lparam as *const NMHDR) };
            if header.code != NM_CUSTOMDRAW {
                return None;
            }
            let draw = unsafe { &*(lparam as *const NMCUSTOMDRAW) };
            if draw.dwDrawStage == CDDS_PREPAINT {
                return Some(CDRF_NOTIFYITEMDRAW as isize);
            }
            if draw.dwDrawStage == CDDS_ITEMPREPAINT
                && (draw.dwItemSpec == TBCD_CHANNEL as usize
                    || draw.dwItemSpec == TBCD_THUMB as usize)
            {
                unsafe {
                    let mut rect = draw.rc;
                    let thumb = draw.dwItemSpec == TBCD_THUMB as usize;
                    let color = if thumb {
                        ui.accent.get()
                    } else if ui.high_contrast.get() {
                        GetSysColor(COLOR_WINDOWTEXT)
                    } else {
                        0x00787878
                    };
                    if thumb {
                        let diameter = (18.0 * ui.scale.get()).round() as i32;
                        let center_x = (rect.left + rect.right) / 2;
                        let center_y = (rect.top + rect.bottom) / 2;
                        rect = RECT {
                            left: center_x - diameter / 2,
                            top: center_y - diameter / 2,
                            right: center_x + diameter / 2,
                            bottom: center_y + diameter / 2,
                        };
                    } else {
                        let center = (rect.top + rect.bottom) / 2;
                        rect.top = center - (2.0 * ui.scale.get()).max(1.0) as i32;
                        rect.bottom = center + (2.0 * ui.scale.get()).max(1.0) as i32;
                    }
                    let brush = CreateSolidBrush(color);
                    let old = SelectObject(draw.hdc, brush);
                    let pen = SelectObject(draw.hdc, GetStockObject(NULL_PEN));
                    let radius = if thumb {
                        (18.0 * ui.scale.get()) as i32
                    } else {
                        (8.0 * ui.scale.get()) as i32
                    };
                    RoundRect(
                        draw.hdc,
                        rect.left,
                        rect.top,
                        rect.right,
                        rect.bottom,
                        radius,
                        radius,
                    );
                    SelectObject(draw.hdc, pen);
                    SelectObject(draw.hdc, old);
                    DeleteObject(brush);
                }
                return Some(CDRF_SKIPDEFAULT as isize);
            }
            Some(CDRF_DODEFAULT as isize)
        }
        WM_DRAWITEM => {
            unsafe {
                let draw = &*(lparam as *const DRAWITEMSTRUCT);
                let id = draw.CtlID as usize;
                let c = ui.controls.get();
                let on = match id {
                    SHOW => c.running,
                    TRACK => c.tracking,
                    IK => c.foot_ik,
                    ROAM => c.roaming,
                    _ => false,
                };
                let pressed = draw.itemState & ODS_SELECTED != 0;
                let background = if on || pressed {
                    ui.accent.get()
                } else if ui.high_contrast.get() {
                    GetSysColor(COLOR_BTNFACE)
                } else {
                    0x00373737
                };
                FillRect(draw.hDC, &draw.rcItem, ui.background.get());
                let brush = CreateSolidBrush(background);
                let old_brush = SelectObject(draw.hDC, brush);
                let old_pen = SelectObject(draw.hDC, GetStockObject(NULL_PEN));
                let radius = (8.0 * ui.scale.get()) as i32;
                RoundRect(
                    draw.hDC,
                    draw.rcItem.left,
                    draw.rcItem.top,
                    draw.rcItem.right,
                    draw.rcItem.bottom,
                    radius,
                    radius,
                );
                SelectObject(draw.hDC, old_pen);
                SelectObject(draw.hDC, old_brush);
                DeleteObject(brush);
                let mut label = [0u16; 256];
                let len = GetWindowTextW(draw.hwndItem, label.as_mut_ptr(), 256);
                // Choose text contrast from the actual accent, not a fixed white label.
                let luminance = (background & 255) * 299
                    + ((background >> 8) & 255) * 587
                    + ((background >> 16) & 255) * 114;
                SetTextColor(
                    draw.hDC,
                    if on || pressed {
                        if luminance > 140000 {
                            0x00101010
                        } else {
                            0x00ffffff
                        }
                    } else {
                        ui.foreground.get()
                    },
                );
                SetBkMode(draw.hDC, TRANSPARENT as i32);
                let tile = (SHOW..=MODEL).contains(&id);
                let font = SelectObject(
                    draw.hDC,
                    if tile {
                        ui.tile_font.get()
                    } else {
                        ui.font.get()
                    },
                );
                let mut rect = draw.rcItem;
                rect.left += 4;
                rect.right -= 4;
                if tile {
                    // Segoe Fluent Icons is supplied by Windows 11, never bundled with the app.
                    let glyph = match id {
                        SHOW => 0xe7f4,
                        TRACK => 0xe962,
                        ROAM => 0xe805,
                        AREA => 0xe8b3,
                        MODEL => 0xe77b,
                        _ => 0,
                    };
                    let icon = if id == IK {
                        vec![73u16, 75u16]
                    } else {
                        vec![glyph as u16]
                    };
                    SelectObject(
                        draw.hDC,
                        if id == IK {
                            ui.font.get()
                        } else {
                            ui.icon_font.get()
                        },
                    );
                    rect.top += (8.0 * ui.scale.get()) as i32;
                    DrawTextW(
                        draw.hDC,
                        icon.as_ptr(),
                        icon.len() as i32,
                        &mut rect,
                        DT_CENTER | DT_SINGLELINE,
                    );
                    SelectObject(draw.hDC, ui.tile_font.get());
                    rect.top = draw.rcItem.top + (34.0 * ui.scale.get()) as i32;
                } else {
                    rect.top += (rect.bottom - rect.top - (18.0 * ui.scale.get()) as i32) / 2;
                }
                // Retain On/Off in the native accessible name, without clipping
                // a second visual line into the compact tile's bottom edge.
                let visible_len = if tile {
                    label[..len as usize]
                        .iter()
                        .position(|&c| c == 10)
                        .unwrap_or(len as usize) as i32
                } else {
                    len
                };
                DrawTextW(
                    draw.hDC,
                    label.as_ptr(),
                    visible_len,
                    &mut rect,
                    DT_CENTER | DT_WORDBREAK,
                );
                SelectObject(draw.hDC, font);
                if draw.itemState & ODS_FOCUS != 0 {
                    let mut focus = draw.rcItem;
                    InflateRect(&mut focus, -3, -3);
                    DrawFocusRect(draw.hDC, &focus);
                }
            }
            Some(1)
        }
        _ => None,
    }
}

fn constrain_region(bounds: RECT, work: RECT) -> RECT {
    let width = (bounds.right as i64 - bounds.left as i64)
        .clamp(160, 8192)
        .min((work.right as i64 - work.left as i64).max(0));
    let height = (bounds.bottom as i64 - bounds.top as i64)
        .clamp(180, 8192)
        .min((work.bottom as i64 - work.top as i64).max(0));
    let left = (bounds.left as i64).clamp(work.left as i64, work.right as i64 - width);
    let top = (bounds.top as i64).clamp(work.top as i64, work.bottom as i64 - height);
    RECT {
        left: left as i32,
        top: top as i32,
        right: (left + width) as i32,
        bottom: (top + height) as i32,
    }
}

pub(super) fn preview(host: &Host) -> Result<(u32, u32, Vec<u8>)> {
    let panel = host._state.ui.panel.get();
    let mut rect = RECT::default();
    unsafe {
        check(GetClientRect(panel, &mut rect), "reading flyout size")?;
    }
    let width = (rect.right - rect.left) as u32;
    let height = (rect.bottom - rect.top) as u32;
    let bitmap = Bitmap::new(width, height)?;
    unsafe {
        SendMessageW(
            panel,
            WM_PRINT,
            bitmap.dc as usize,
            (PRF_CLIENT | PRF_NONCLIENT | PRF_ERASEBKGND | PRF_CHILDREN) as isize,
        );
        for id in [WIDTH, HEIGHT] {
            let control = item(panel, id);
            let mut rect = RECT::default();
            GetWindowRect(control, &mut rect);
            let mut point = POINT {
                x: rect.left,
                y: rect.top,
            };
            ScreenToClient(panel, &mut point);
            let saved = SaveDC(bitmap.dc);
            SelectClipRgn(bitmap.dc, ptr::null_mut());
            SetViewportOrgEx(bitmap.dc, point.x, point.y, ptr::null_mut());
            SendMessageW(
                control,
                WM_PRINT,
                bitmap.dc as usize,
                (PRF_CLIENT | PRF_NONCLIENT | PRF_ERASEBKGND) as isize,
            );
            SendMessageW(
                control,
                WM_PRINTCLIENT,
                bitmap.dc as usize,
                (PRF_CLIENT | PRF_ERASEBKGND) as isize,
            );
            RestoreDC(bitmap.dc, saved);
        }
        let pixels = std::slice::from_raw_parts(bitmap.pixels, bitmap.length);
        let mut rgba = Vec::with_capacity(pixels.len());
        for pixel in pixels.as_chunks::<4>().0 {
            rgba.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
        }
        Ok((width, height, rgba))
    }
}

pub(super) unsafe fn destroy(host: &Host) {
    unsafe {
        let ui = &host._state.ui;
        for window in [
            ui.panel.replace(ptr::null_mut()),
            ui.selector.replace(ptr::null_mut()),
        ] {
            if !window.is_null() {
                DestroyWindow(window);
            }
        }
    }
}

impl Drop for State {
    fn drop(&mut self) {
        unsafe {
            for font in [self.font.get(), self.tile_font.get(), self.icon_font.get()] {
                if !font.is_null() {
                    DeleteObject(font);
                }
            }
            if !self.background.get().is_null() {
                DeleteObject(self.background.get());
            }
        }
    }
}

pub(super) fn probe(host: &mut Host, foreground: HWND) -> Result<()> {
    ensure_panel(host)?;
    ensure_selector(host)?;
    let selector = host._state.ui.selector.get();
    let mut area = host.work_area()?;
    let mut bounds = RECT {
        left: area.x,
        top: area.y,
        right: area.x + area.width as i32,
        bottom: area.y + area.height as i32 + 100,
    };
    unsafe {
        SendMessageW(
            selector,
            WM_SIZING,
            WMSZ_BOTTOM as usize,
            (&mut bounds as *mut RECT) as isize,
        );
    }
    area.x = bounds.left;
    area.y = bounds.top;
    area.width = bounds.right.abs_diff(bounds.left);
    area.height = bounds.bottom.abs_diff(bounds.top);
    host.validate_area(area)?;
    ensure!(
        !host.selecting_area(),
        "hidden selector suspended presentation"
    );
    unsafe {
        SendMessageW(selector, WM_CLOSE, 0, 0);
    }
    ensure!(
        host.pump()?.is_empty(),
        "cancelling selector changed controller state"
    );
    let panel = host._state.ui.panel.get();
    ensure!(
        unsafe { SendMessageW(item(panel, FRAME), WM_USER, 0, 0) } == 60,
        "flyout did not retain default FPS"
    );
    host.controls(Controls {
        frame_limit: 0,
        look_transition_ms: 1200,
        ..Default::default()
    });
    ensure!(
        unsafe { SendMessageW(item(panel, FRAME), WM_USER, 0, 0) } == 0,
        "flyout rejected Unlimited"
    );
    ensure!(
        unsafe { SendMessageW(item(panel, LOOK), WM_USER, 0, 0) } == 1200,
        "look transition did not synchronize"
    );
    let mut valid = 0;
    let width = unsafe { GetDlgItemInt(panel, WIDTH as i32, &mut valid, 0) };
    ensure!(valid != 0 && width > 0, "native region width is empty");
    let height = unsafe { GetDlgItemInt(panel, HEIGHT as i32, &mut valid, 0) };
    ensure!(valid != 0 && height > 0, "native region height is empty");
    // Exercise the real native command/notification path without showing UI or injecting input.
    ensure!(
        !host._state.ui.expanded.get(),
        "flyout should start with compact controls"
    );
    for expanded in [true, false] {
        unsafe {
            SendMessageW(panel, WM_COMMAND, SETTINGS, 0);
        }
        ensure!(
            host._state.ui.expanded.get() == expanded,
            "settings navigation failed"
        );
        let mut bounds = RECT::default();
        unsafe {
            GetWindowRect(panel, &mut bounds);
        }
        ensure!(
            bounds.bottom - bounds.top
                == (panel_height(&host._state.ui) as f32 * host._state.ui.scale.get()) as i32,
            "settings navigation did not resize the panel"
        );
    }
    unsafe {
        SendMessageW(panel, WM_COMMAND, ROAM, 0);
    }
    ensure!(
        host.pump()? == vec![Event::Roaming],
        "flyout command did not reach controller"
    );
    unsafe {
        SendMessageW(item(panel, FRAME), TBM_SETPOS, 1, 90);
        SendMessageW(
            panel,
            WM_HSCROLL,
            TB_ENDTRACK as usize,
            item(panel, FRAME) as isize,
        );
        SendMessageW(item(panel, LOOK), TBM_SETPOS, 1, 650);
        SendMessageW(
            panel,
            WM_HSCROLL,
            TB_ENDTRACK as usize,
            item(panel, LOOK) as isize,
        );
    }
    ensure!(
        host.pump()?
            == vec![
                Event::FrameLimit {
                    value: 90,
                    commit: true
                },
                Event::LookTransition {
                    milliseconds: 650,
                    commit: true
                }
            ],
        "native sliders did not reach controller with exact values"
    );
    let area = host.work_area()?;
    if area.width >= 160 && area.height >= 180 {
        host.validate_area(Rect {
            width: 160,
            height: 180,
            ..area
        })?;
    }
    ensure!(
        host.validate_area(Rect {
            x: i32::MAX,
            y: 0,
            width: 160,
            height: 180
        })
        .is_err(),
        "overflowing area accepted"
    );
    ensure!(
        host.validate_area(Rect {
            width: 1,
            height: 1,
            ..area
        })
        .is_err(),
        "undersized area accepted"
    );
    ensure!(
        unsafe { IsWindowVisible(panel) } == 0,
        "flyout probe unexpectedly became visible"
    );
    ensure!(
        unsafe { GetForegroundWindow() } == foreground,
        "flyout probe changed focus"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_sizing_stays_inside_work_area_and_preserves_negative_origins() {
        let work = RECT {
            left: -1920,
            top: -200,
            right: 0,
            bottom: 840,
        };
        for (input, expected) in [
            (
                RECT {
                    left: -2000,
                    top: -300,
                    right: -1400,
                    bottom: 0,
                },
                RECT {
                    left: -1920,
                    top: -200,
                    right: -1320,
                    bottom: 100,
                },
            ),
            (
                RECT {
                    left: -800,
                    top: 400,
                    right: 200,
                    bottom: 1080,
                },
                RECT {
                    left: -1000,
                    top: 160,
                    right: 0,
                    bottom: 840,
                },
            ),
            (
                RECT {
                    left: -1920,
                    top: -200,
                    right: 0,
                    bottom: 880,
                },
                work,
            ),
        ] {
            let actual = constrain_region(input, work);
            assert_eq!(
                (actual.left, actual.top, actual.right, actual.bottom),
                (expected.left, expected.top, expected.right, expected.bottom)
            );
        }
    }
}
