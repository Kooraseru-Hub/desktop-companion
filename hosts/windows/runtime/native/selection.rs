//! Borderless, transactional desktop area selection. One frozen desktop image and
//! one back buffer prevent the live avatar or background erase from competing with it.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Point {
    x: i32,
    y: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Bounds {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Bounds {
    fn from_rect(rect: Rect) -> Self {
        Self {
            left: rect.x,
            top: rect.y,
            right: rect.x + rect.width as i32,
            bottom: rect.y + rect.height as i32,
        }
    }
    fn rect(self) -> Rect {
        Rect {
            x: self.left,
            y: self.top,
            width: (self.right - self.left) as u32,
            height: (self.bottom - self.top) as u32,
        }
    }
    fn contains(self, p: Point) -> bool {
        p.x >= self.left && p.y >= self.top && p.x < self.right && p.y < self.bottom
    }
    fn point(self, p: Point) -> Point {
        Point {
            x: p.x.clamp(self.left, self.right),
            y: p.y.clamp(self.top, self.bottom),
        }
    }
    fn normalize(a: Point, b: Point) -> Self {
        Self {
            left: a.x.min(b.x),
            top: a.y.min(b.y),
            right: a.x.max(b.x),
            bottom: a.y.max(b.y),
        }
    }
    fn fit(self, work: Self) -> Self {
        let w = (self.right - self.left).min(work.right - work.left);
        let h = (self.bottom - self.top).min(work.bottom - work.top);
        let x = self.left.clamp(work.left, work.right - w);
        let y = self.top.clamp(work.top, work.bottom - h);
        Self {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        }
    }
    fn valid(self) -> bool {
        (160..=8192).contains(&(self.right - self.left))
            && (180..=8192).contains(&(self.bottom - self.top))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    New,
    Move,
    Resize { x: i32, y: i32 },
}

#[derive(Clone, Copy)]
struct Drag {
    at: Point,
    before: Option<Bounds>,
    before_work: Bounds,
    hit: Hit,
    work: Bounds,
}

struct Model {
    area: Option<Bounds>,
    work: Bounds,
    drag: Option<Drag>,
}

impl Model {
    fn new(work: Bounds) -> Self {
        Self {
            area: None,
            work,
            drag: None,
        }
    }
    fn hit(&self, p: Point, radius: i32) -> Hit {
        let Some(b) = self.area else {
            return Hit::New;
        };
        if p.x < b.left - radius
            || p.x > b.right + radius
            || p.y < b.top - radius
            || p.y > b.bottom + radius
        {
            return Hit::New;
        }
        let x = if (p.x - b.left).abs() <= radius {
            -1
        } else if (p.x - b.right).abs() <= radius {
            1
        } else {
            0
        };
        let y = if (p.y - b.top).abs() <= radius {
            -1
        } else if (p.y - b.bottom).abs() <= radius {
            1
        } else {
            0
        };
        if x != 0 || y != 0 {
            Hit::Resize { x, y }
        } else if b.contains(p) {
            Hit::Move
        } else {
            Hit::New
        }
    }
    fn begin(&mut self, p: Point, work: Bounds, radius: i32) {
        let hit = self.hit(p, radius);
        self.drag = Some(Drag {
            at: work.point(p),
            before: self.area,
            before_work: self.work,
            hit,
            work: if hit == Hit::New { work } else { self.work },
        });
        if hit == Hit::New {
            self.work = work;
            self.area = Some(Bounds::normalize(work.point(p), work.point(p)));
        }
    }
    fn update(&mut self, p: Point, work: Bounds) {
        let Some(drag) = self.drag else {
            return;
        };
        match drag.hit {
            Hit::New => self.area = Some(Bounds::normalize(drag.at, drag.work.point(p))),
            Hit::Move => {
                let before = drag.before.expect("move has selection");
                let dx = p.x - drag.at.x;
                let dy = p.y - drag.at.y;
                self.area = Some(
                    Bounds {
                        left: before.left + dx,
                        top: before.top + dy,
                        right: before.right + dx,
                        bottom: before.bottom + dy,
                    }
                    .fit(work),
                );
                self.work = work;
            }
            Hit::Resize { x, y } => {
                let before = drag.before.expect("resize has selection");
                let p = drag.work.point(p);
                let a = Point {
                    x: if x < 0 { p.x } else { before.left },
                    y: if y < 0 { p.y } else { before.top },
                };
                let b = Point {
                    x: if x > 0 { p.x } else { before.right },
                    y: if y > 0 { p.y } else { before.bottom },
                };
                self.area = Some(Bounds::normalize(a, b));
            }
        }
    }
    fn release(&mut self) {
        self.drag = None;
    }
    fn interrupt(&mut self) {
        if let Some(drag) = self.drag.take() {
            self.area = drag.before;
            self.work = drag.before_work;
        }
    }
    fn accepted(&self) -> Option<Rect> {
        self.area
            .filter(|area| area.valid() && self.drag.is_none())
            .map(Bounds::rect)
    }
}

struct Canvas {
    original: Bitmap,
    frame: Bitmap,
    shade: Bitmap,
    origin: Point,
}

/// Keeps one selection model and its optional captured canvas alive until dismissal.
/// Probes may omit the canvas; interactive selection owns the captured pixels.
pub(super) struct Session {
    model: Model,
    canvas: Option<Canvas>,
    scale: f32,
}

fn monitor(p: Point) -> Result<Bounds> {
    let handle = unsafe { MonitorFromPoint(POINT { x: p.x, y: p.y }, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    check(
        unsafe { GetMonitorInfoW(handle, &mut info) },
        "reading selection display",
    )?;
    Ok(Bounds {
        left: info.rcWork.left,
        top: info.rcWork.top,
        right: info.rcWork.right,
        bottom: info.rcWork.bottom,
    })
}

fn ensure_window(host: &Host) -> Result<()> {
    let ui = &host._state.ui;
    if !ui.selector.get().is_null() {
        return Ok(());
    }
    register(SELECTOR)?;
    let window = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            SELECTOR,
            windows_sys::w!("Choose roaming area"),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            1,
            1,
            host.owner,
            ptr::null_mut(),
            GetModuleHandleW(ptr::null()),
            (&*host._state as *const super::super::State).cast(),
        )
    };
    ensure!(
        !window.is_null(),
        "creating borderless area selector failed"
    );
    ui.selector.set(window);
    for (id, label) in [(1usize, "Apply"), (2, "Cancel")] {
        let button = unsafe {
            CreateWindowExW(
                0,
                windows_sys::w!("BUTTON"),
                wide(label).as_ptr(),
                WS_CHILD | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                1,
                1,
                window,
                id as HMENU,
                GetModuleHandleW(ptr::null()),
                ptr::null(),
            )
        };
        ensure!(!button.is_null(), "creating selection confirmation failed");
        unsafe {
            SendMessageW(button, WM_SETFONT, ui.font.get() as usize, 0);
        }
    }
    Ok(())
}

/// Starts explicit region selection using one in-memory desktop capture.
///
/// # Errors
/// Returns an error if the selector, display lookup, capture, or positioning fails.
pub(super) fn start(host: &Host) -> Result<()> {
    ensure_window(host)?;
    let ui = &host._state.ui;
    close(ui);
    host.hide();
    // Let DWM remove the flyout/avatar before capturing exactly once. No live
    // screenshot polling, clipboard access or image files are involved.
    unsafe {
        DwmFlush();
    }
    let origin = Point {
        x: unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) },
        y: unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) },
    };
    let width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) } as u32;
    let height = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) } as u32;
    let original = Bitmap::surface(width, height)?;
    let frame = Bitmap::surface(width, height)?;
    let mut shade = Bitmap::new(1, 1)?;
    shade.write_bgra(&[0, 0, 0, 255])?;
    unsafe {
        let screen = GetDC(ptr::null_mut());
        ensure!(!screen.is_null(), "reading desktop failed");
        let copied = BitBlt(
            original.dc,
            0,
            0,
            width as i32,
            height as i32,
            screen,
            origin.x,
            origin.y,
            SRCCOPY | CAPTUREBLT,
        );
        ReleaseDC(ptr::null_mut(), screen);
        check(copied, "capturing selector background")?;
    }
    *ui.selection.borrow_mut() = Some(Session {
        model: Model::new(Bounds::from_rect(host.work_area()?)),
        canvas: Some(Canvas {
            original,
            frame,
            shade,
            origin,
        }),
        scale: host.scale(),
    });
    unsafe {
        check(
            SetWindowPos(
                ui.selector.get(),
                HWND_TOPMOST,
                origin.x,
                origin.y,
                width as i32,
                height as i32,
                SWP_NOACTIVATE,
            ),
            "positioning area selector",
        )?;
        ShowWindow(ui.selector.get(), SW_SHOWNORMAL);
        SetForegroundWindow(ui.selector.get());
        SetFocus(ui.selector.get());
        InvalidateRect(ui.selector.get(), ptr::null(), 0);
    }
    sync_buttons(ui);
    Ok(())
}

/// Reports whether a retained selection session has a visible selector window.
pub(super) fn active(ui: &State) -> bool {
    ui.selection.borrow().is_some() && unsafe { IsWindowVisible(ui.selector.get()) } != 0
}

fn close(ui: &State) {
    // Take the session before sending any synchronous capture/activation messages.
    let session = ui.selection.borrow_mut().take();
    unsafe {
        if !ui.selector.get().is_null() {
            if GetCapture() == ui.selector.get() {
                ReleaseCapture();
            }
            ShowWindow(ui.selector.get(), SW_HIDE);
            ShowWindow(item(ui.selector.get(), 1), SW_HIDE);
            ShowWindow(item(ui.selector.get(), 2), SW_HIDE);
        }
    }
    drop(session);
}

fn accept(state: &super::super::State) {
    let area = state
        .ui
        .selection
        .borrow()
        .as_ref()
        .and_then(|session| session.model.accepted());
    if let Some(area) = area {
        close(&state.ui);
        state.events.borrow_mut().push(Event::Area(area));
    }
}

/// Consumes selection keyboard navigation, acceptance, or cancellation when active.
pub(super) fn keyboard(host: &Host, message: &MSG) -> bool {
    let ui = &host._state.ui;
    if !active(ui) {
        return false;
    }
    if message.message == WM_KEYDOWN {
        match message.wParam as u16 {
            VK_ESCAPE => {
                close(ui);
                return true;
            }
            VK_RETURN => {
                if unsafe { GetFocus() } == item(ui.selector.get(), 2) {
                    close(ui);
                } else {
                    accept(&host._state);
                }
                return true;
            }
            _ => {}
        }
    }
    unsafe { IsDialogMessageW(ui.selector.get(), message) != 0 }
}

fn button_bounds(session: &Session) -> Option<[Bounds; 2]> {
    let area = session.model.area?;
    if session.model.drag.is_some() {
        return None;
    }
    let scale = session.scale;
    let work = session.model.work;
    let w = (226.0 * scale) as i32;
    let h = (38.0 * scale) as i32;
    let pad = (12.0 * scale) as i32;
    let x = (area.right - w - pad).clamp(work.left, (work.right - w).max(work.left));
    let y = (area.bottom + pad).min(work.bottom - h - pad).max(work.top);
    Some([
        Bounds {
            left: x,
            top: y,
            right: x + (122.0 * scale) as i32,
            bottom: y + h,
        },
        Bounds {
            left: x + (130.0 * scale) as i32,
            top: y,
            right: x + w,
            bottom: y + h,
        },
    ])
}

fn sync_buttons(ui: &State) {
    let placement = ui.selection.borrow().as_ref().and_then(|session| {
        let origin = session
            .canvas
            .as_ref()
            .map_or(Point { x: 0, y: 0 }, |canvas| canvas.origin);
        button_bounds(session).map(|bounds| (bounds, origin, session.model.accepted().is_some()))
    });
    for id in 1..=2 {
        unsafe {
            let control = item(ui.selector.get(), id);
            if let Some((bounds, origin, valid)) = placement {
                let b = bounds[id - 1];
                SetWindowPos(
                    control,
                    ptr::null_mut(),
                    b.left - origin.x,
                    b.top - origin.y,
                    b.right - b.left,
                    b.bottom - b.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                EnableWindow(control, if id == 1 { valid as i32 } else { 1 });
                ShowWindow(control, SW_SHOWNOACTIVATE);
                InvalidateRect(control, ptr::null(), 0);
            } else {
                ShowWindow(control, SW_HIDE);
            }
        }
    }
}

fn refresh(ui: &State) {
    sync_buttons(ui);
    unsafe {
        InvalidateRect(ui.selector.get(), ptr::null(), 0);
    }
}

/// Handles messages for the selector window and leaves unrelated windows untouched.
/// Returns a native result only for consumed messages.
pub(super) fn message(
    state: &super::super::State,
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    let ui = &state.ui;
    if window.is_null() || window != ui.selector.get() {
        return None;
    }
    match message {
        WM_CLOSE | WM_CANCELMODE | WM_DISPLAYCHANGE => {
            close(ui);
            Some(0)
        }
        WM_ACTIVATE if wparam & 0xffff == WA_INACTIVE as usize => {
            close(ui);
            Some(0)
        }
        WM_ERASEBKGND => Some(1),
        WM_COMMAND if wparam >> 16 == BN_CLICKED as usize => {
            match wparam & 0xffff {
                1 => accept(state),
                2 => close(ui),
                _ => {}
            }
            Some(0)
        }
        WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP => {
            let mut point = POINT {
                x: lparam as u16 as i16 as i32,
                y: (lparam >> 16) as u16 as i16 as i32,
            };
            unsafe {
                ClientToScreen(window, &mut point);
            }
            let p = Point {
                x: point.x,
                y: point.y,
            };
            let work = monitor(p).ok();
            let mut changed = false;
            {
                let mut session = ui.selection.borrow_mut();
                if let Some(session) = session.as_mut() {
                    let work = work.unwrap_or(session.model.work);
                    if message == WM_LBUTTONDOWN {
                        session.model.begin(p, work, (8.0 * session.scale) as i32);
                        changed = true;
                    } else if session.model.drag.is_some() {
                        session.model.update(p, work);
                        if message == WM_LBUTTONUP {
                            session.model.release();
                        }
                        changed = true;
                    }
                    let cursor = match session.model.hit(p, (8.0 * session.scale) as i32) {
                        Hit::New => IDC_CROSS,
                        Hit::Move => IDC_SIZEALL,
                        Hit::Resize { x: 0, .. } => IDC_SIZENS,
                        Hit::Resize { y: 0, .. } => IDC_SIZEWE,
                        Hit::Resize { x, y } if x == y => IDC_SIZENWSE,
                        Hit::Resize { .. } => IDC_SIZENESW,
                    };
                    unsafe {
                        SetCursor(LoadCursorW(ptr::null_mut(), cursor));
                    }
                }
            }
            if message == WM_LBUTTONDOWN {
                unsafe {
                    SetFocus(window);
                    SetCapture(window);
                }
            }
            if message == WM_LBUTTONUP {
                unsafe {
                    ReleaseCapture();
                }
            }
            if changed {
                refresh(ui);
            }
            Some(0)
        }
        WM_CAPTURECHANGED => {
            if let Some(session) = ui.selection.borrow_mut().as_mut() {
                session.model.interrupt();
            }
            refresh(ui);
            Some(0)
        }
        WM_PAINT => {
            unsafe {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(window, &mut paint);
                if let Some(session) = ui.selection.borrow_mut().as_mut() {
                    paint_session(session, ui);
                    if let Some(canvas) = &session.canvas {
                        BitBlt(
                            dc,
                            0,
                            0,
                            canvas.frame.width as i32,
                            canvas.frame.height as i32,
                            canvas.frame.dc,
                            0,
                            0,
                            SRCCOPY,
                        );
                    }
                }
                EndPaint(window, &paint);
                // Child buttons paint independently. Repaint them after the new
                // composed background exists, not against the preceding drag frame.
                for id in 1..=2 {
                    InvalidateRect(item(window, id), ptr::null(), 0);
                }
            }
            Some(0)
        }
        WM_DRAWITEM => {
            let draw = unsafe { &*(lparam as *const DRAWITEMSTRUCT) };
            paint_button(ui, draw);
            Some(1)
        }
        _ => None,
    }
}

fn rounded(dc: HDC, bounds: RECT, color: u32, radius: i32) {
    unsafe {
        let brush = CreateSolidBrush(color);
        let old_brush = SelectObject(dc, brush);
        let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
        RoundRect(
            dc,
            bounds.left,
            bounds.top,
            bounds.right,
            bounds.bottom,
            radius,
            radius,
        );
        SelectObject(dc, old_pen);
        SelectObject(dc, old_brush);
        DeleteObject(brush);
    }
}

fn caption(dc: HDC, bounds: RECT, value: &str, color: u32) {
    unsafe {
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, color);
        let mut bounds = bounds;
        DrawTextW(
            dc,
            wide(value).as_ptr(),
            -1,
            &mut bounds,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
    }
}

fn paint_button(ui: &State, draw: &DRAWITEMSTRUCT) {
    unsafe {
        // WS_CLIPCHILDREN excludes the entire rectangular child from the parent
        // paint. Restore every pixel, including outside the rounded corners;
        // otherwise Windows' erased white background leaks through there.
        let mut restored = false;
        if let Some(session) = ui.selection.borrow().as_ref()
            && let Some(canvas) = &session.canvas
        {
            let mut origin = POINT::default();
            MapWindowPoints(draw.hwndItem, ui.selector.get(), &mut origin, 1);
            restored = BitBlt(
                draw.hDC,
                draw.rcItem.left,
                draw.rcItem.top,
                draw.rcItem.right - draw.rcItem.left,
                draw.rcItem.bottom - draw.rcItem.top,
                canvas.frame.dc,
                origin.x,
                origin.y,
                SRCCOPY,
            ) != 0;
        }
        if !restored {
            fill(draw.hDC, &draw.rcItem, 0x00292929);
        }
        let enabled = IsWindowEnabled(draw.hwndItem) != 0;
        let apply = draw.CtlID == 1;
        let background = if apply && enabled {
            ui.accent.get()
        } else {
            0x00373737
        };
        rounded(
            draw.hDC,
            draw.rcItem,
            background,
            (8.0 * ui.scale.get()) as i32,
        );
        let previous = SelectObject(draw.hDC, ui.font.get());
        let luminance = (background & 255) * 299
            + ((background >> 8) & 255) * 587
            + ((background >> 16) & 255) * 114;
        let foreground = if !enabled {
            0x008d8d8d
        } else if luminance > 140000 {
            0x00101010
        } else {
            0x00ffffff
        };
        if apply {
            // Windows' CheckMark icon, independent of the localized button text.
            // https://learn.microsoft.com/windows/apps/design/iconography/segoe-fluent-icons-font
            let scale = ui.scale.get();
            let mut label = draw.rcItem;
            label.left += (24.0 * scale) as i32;
            caption(draw.hDC, label, "Apply", foreground);
            let mut icon = draw.rcItem;
            icon.left += (19.0 * scale) as i32;
            icon.right = icon.left + (20.0 * scale) as i32;
            SelectObject(draw.hDC, ui.icon_font.get());
            caption(draw.hDC, icon, "\u{e73e}", foreground);
            SelectObject(draw.hDC, ui.font.get());
        } else {
            caption(draw.hDC, draw.rcItem, "Cancel", foreground);
        }
        SelectObject(draw.hDC, previous);
        if draw.itemState & ODS_FOCUS != 0 {
            let mut rect = draw.rcItem;
            InflateRect(&mut rect, -4, -4);
            DrawFocusRect(draw.hDC, &rect);
        }
    }
}

fn paint_session(session: &mut Session, ui: &State) {
    let Some(canvas) = &session.canvas else {
        return;
    };
    let dc = canvas.frame.dc;
    let w = canvas.frame.width as i32;
    let h = canvas.frame.height as i32;
    let local = |b: Bounds| RECT {
        left: b.left - canvas.origin.x,
        top: b.top - canvas.origin.y,
        right: b.right - canvas.origin.x,
        bottom: b.bottom - canvas.origin.y,
    };
    let scale = session.scale;
    let work = local(session.model.work);
    let help_width = ((430.0 * scale) as i32).min(work.right - work.left);
    let help_left = work.left + (work.right - work.left - help_width) / 2;
    let help_top = work.top + (18.0 * scale) as i32;
    let help = RECT {
        left: help_left,
        top: help_top,
        right: help_left + help_width,
        bottom: help_top + (38.0 * scale) as i32,
    };
    unsafe {
        BitBlt(dc, 0, 0, w, h, canvas.original.dc, 0, 0, SRCCOPY);
        AlphaBlend(
            dc,
            0,
            0,
            w,
            h,
            canvas.shade.dc,
            0,
            0,
            1,
            1,
            BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 145,
                AlphaFormat: 0,
            },
        );
        let old_font = SelectObject(dc, ui.font.get());
        if let Some(area) = session.model.area {
            let rect = local(area);
            BitBlt(
                dc,
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                canvas.original.dc,
                rect.left,
                rect.top,
                SRCCOPY,
            );
            let pen = CreatePen(PS_SOLID, (2.0 * scale).max(1.0) as i32, ui.accent.get());
            let old_pen = SelectObject(dc, pen);
            let old_brush = SelectObject(dc, GetStockObject(HOLLOW_BRUSH));
            Rectangle(dc, rect.left, rect.top, rect.right, rect.bottom);
            SelectObject(dc, old_brush);
            SelectObject(dc, old_pen);
            DeleteObject(pen);
            let radius = (4.0 * scale).max(3.0) as i32;
            for (x, y) in [
                (rect.left, rect.top),
                ((rect.left + rect.right) / 2, rect.top),
                (rect.right, rect.top),
                (rect.left, (rect.top + rect.bottom) / 2),
                (rect.right, (rect.top + rect.bottom) / 2),
                (rect.left, rect.bottom),
                ((rect.left + rect.right) / 2, rect.bottom),
                (rect.right, rect.bottom),
            ] {
                fill(
                    dc,
                    &RECT {
                        left: x - radius - 1,
                        top: y - radius - 1,
                        right: x + radius + 1,
                        bottom: y + radius + 1,
                    },
                    ui.accent.get(),
                );
                fill(
                    dc,
                    &RECT {
                        left: x - radius + 1,
                        top: y - radius + 1,
                        right: x + radius - 1,
                        bottom: y + radius - 1,
                    },
                    0x00ffffff,
                );
            }
            let label_width = (210.0 * scale) as i32;
            let label_height = (30.0 * scale) as i32;
            let left = rect.left.clamp(0, (w - label_width).max(0));
            let mut top = if rect.top > label_height + 12 {
                rect.top - label_height - 8
            } else {
                rect.top + 12
            };
            if left < help.right
                && left + label_width > help.left
                && top < help.bottom
                && top + label_height > help.top
            {
                top = (rect.top + 12).max(help.bottom + 8);
            }
            let label = RECT {
                left,
                top,
                right: left + label_width,
                bottom: top + label_height,
            };
            rounded(dc, label, 0x00292929, (8.0 * scale) as i32);
            caption(
                dc,
                label,
                &format!("{} × {} px", area.right - area.left, area.bottom - area.top),
                0x00ffffff,
            );
        }
        rounded(dc, help, 0x00292929, (10.0 * scale) as i32);
        let hint = match session.model.area {
            None => "Drag to select an area. Escape cancels.",
            Some(area) if !area.valid() => "Select at least 160 × 180 px. Escape cancels.",
            Some(_) => "Adjust the handles. Enter applies; Escape cancels.",
        };
        caption(dc, help, hint, 0x00ffffff);
        SelectObject(dc, old_font);
    }
}

/// Exercises region selection state and native commands without desktop capture.
///
/// # Errors
/// Returns an error if window preparation or selection invariants fail.
pub(super) fn probe(host: &Host) -> Result<()> {
    ensure_window(host)?;
    let ui = &host._state.ui;
    let style = unsafe { GetWindowLongPtrW(ui.selector.get(), GWL_STYLE) } as u32;
    ensure!(
        style & (WS_CAPTION | WS_THICKFRAME) == 0,
        "selector unexpectedly has window chrome"
    );
    let work = Bounds::from_rect(host.work_area()?);
    let mut model = Model::new(work);
    let a = Point {
        x: work.left + 10,
        y: work.top + 10,
    };
    model.begin(a, work, 8);
    model.update(
        Point {
            x: a.x + 200,
            y: a.y + 220,
        },
        work,
    );
    ensure!(
        model.accepted().is_none(),
        "selection committed before mouse release"
    );
    model.release();
    let expected = model.accepted().context("valid selection missing")?;
    *ui.selection.borrow_mut() = Some(Session {
        model,
        canvas: None,
        scale: 1.0,
    });
    unsafe {
        SendMessageW(ui.selector.get(), WM_COMMAND, 1, 0);
    }
    ensure!(
        *host._state.events.borrow() == [Event::Area(expected)],
        "selection confirmation did not emit exact screen bounds"
    );
    host._state.events.borrow_mut().clear();
    *ui.selection.borrow_mut() = Some(Session {
        model: Model::new(work),
        canvas: None,
        scale: 1.0,
    });
    unsafe {
        SendMessageW(ui.selector.get(), WM_CLOSE, 0, 0);
    }
    ensure!(
        host._state.events.borrow().is_empty() && ui.selection.borrow().is_none(),
        "selection cancellation changed controller state"
    );
    ensure!(!active(ui), "hidden selection suspended presentation");
    Ok(())
}

/// Exercise the real renderer/buttons with a synthetic desktop. Never reads the
/// user's screen, shows a window or changes foreground focus.
pub(super) fn preview(host: &Host) -> Result<(u32, u32, Vec<u8>)> {
    ensure_window(host)?;
    let ui = &host._state.ui;
    let mut original = Bitmap::surface(1600, 1000)?;
    let frame = Bitmap::surface(1600, 1000)?;
    let mut shade = Bitmap::new(1, 1)?;
    {
        let mut pixels = vec![0u8; 1600 * 1000 * 4];
        for (index, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = index % 1600;
            let y = index / 1600;
            let pattern = ((x / 100 + y / 100) % 2) as u8 * 16;
            pixel.copy_from_slice(&[105 + pattern, 94 + pattern, 86 + pattern, 255]);
        }
        original.write_bgra(&pixels)?;
    }
    shade.write_bgra(&[0, 0, 0, 255])?;
    let work = Bounds {
        left: 0,
        top: 0,
        right: 1600,
        bottom: 1000,
    };
    let mut model = Model::new(work);
    model.area = Some(Bounds {
        left: 300,
        // Near the top to exercise the dimensions/instruction collision case.
        top: 140,
        right: 1350,
        bottom: 760,
    });
    *ui.selection.borrow_mut() = Some(Session {
        model,
        scale: host.scale(),
        canvas: Some(Canvas {
            original,
            frame,
            shade,
            origin: Point { x: 0, y: 0 },
        }),
    });
    sync_buttons(ui);
    let (frame_dc, bounds) = {
        let mut session = ui.selection.borrow_mut();
        let session = session.as_mut().context("missing preview session")?;
        paint_session(session, ui);
        let canvas = session.canvas.as_ref().context("missing preview surface")?;
        unsafe {
            ensure!(
                GetPixel(canvas.frame.dc, 500, 400) == GetPixel(canvas.original.dc, 500, 400),
                "selected pixels were dimmed"
            );
            ensure!(
                GetPixel(canvas.frame.dc, 50, 400) != GetPixel(canvas.original.dc, 50, 400),
                "outside pixels were not dimmed"
            );
        }
        (canvas.frame.dc, button_bounds(session))
    };
    if let Some(bounds) = bounds {
        for (index, rect) in bounds.iter().enumerate() {
            let width = (rect.right - rect.left) as u32;
            let height = (rect.bottom - rect.top) as u32;
            let mut button = Bitmap::new(width, height)?;
            button.write_bgra(&vec![255; width as usize * height as usize * 4])?;
            unsafe {
                // Use the real native control paint path with a white, erased
                // destination, rather than drawing directly onto a prepared scene.
                SendMessageW(
                    item(ui.selector.get(), index + 1),
                    WM_PRINT,
                    button.dc as usize,
                    (PRF_CLIENT | PRF_NONCLIENT | PRF_ERASEBKGND) as isize,
                );
                GdiFlush();
                for (x, y) in [
                    (0, 0),
                    (width as i32 - 1, 0),
                    (0, height as i32 - 1),
                    (width as i32 - 1, height as i32 - 1),
                ] {
                    ensure!(
                        GetPixel(button.dc, x, y)
                            == GetPixel(frame_dc, rect.left + x, rect.top + y),
                        "native button left an unpainted corner"
                    );
                }
                BitBlt(
                    frame_dc,
                    rect.left,
                    rect.top,
                    width as i32,
                    height as i32,
                    button.dc,
                    0,
                    0,
                    SRCCOPY,
                );
            }
        }
    }
    let session = ui.selection.borrow();
    let canvas = session
        .as_ref()
        .and_then(|session| session.canvas.as_ref())
        .context("missing preview surface")?;
    Ok((1600, 1000, canvas.frame.rgba()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn work() -> Bounds {
        Bounds {
            left: -1920,
            top: -200,
            right: 0,
            bottom: 840,
        }
    }

    #[test]
    fn reverse_drag_and_adjustment_are_transactional_and_stay_out_of_taskbar() {
        let work = work();
        let mut model = Model::new(work);
        model.begin(Point { x: -500, y: 500 }, work, 8);
        model.update(Point { x: -1800, y: -100 }, work);
        assert!(model.accepted().is_none());
        model.release();
        assert_eq!(
            model.accepted(),
            Some(Rect {
                x: -1800,
                y: -100,
                width: 1300,
                height: 600
            })
        );
        model.begin(Point { x: -700, y: 300 }, work, 8);
        model.update(Point { x: 1000, y: 1200 }, work);
        model.release();
        assert_eq!(
            model.area.unwrap(),
            Bounds {
                left: -1300,
                top: 240,
                right: 0,
                bottom: 840
            }
        );
        model.begin(Point { x: -1300, y: 240 }, work, 8);
        model.update(Point { x: -2000, y: -400 }, work);
        model.release();
        assert_eq!(model.area.unwrap(), work);
    }

    #[test]
    fn handles_flip_and_interrupted_edits_restore_the_previous_area() {
        let work = work();
        let mut model = Model::new(work);
        model.area = Some(Bounds {
            left: -1000,
            top: 0,
            right: -500,
            bottom: 500,
        });
        let before = model.area;
        assert_eq!(
            model.hit(Point { x: -1000, y: 250 }, 8),
            Hit::Resize { x: -1, y: 0 }
        );
        model.begin(Point { x: -1000, y: 250 }, work, 8);
        model.update(Point { x: -100, y: 250 }, work);
        assert_eq!(model.area.unwrap().left, -500);
        assert_eq!(model.area.unwrap().right, -100);
        model.interrupt();
        assert_eq!(model.area, before);
        let other = Bounds {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        model.begin(Point { x: 100, y: 100 }, other, 8);
        model.update(Point { x: 900, y: 700 }, other);
        model.interrupt();
        assert_eq!(model.area, before);
        assert_eq!(model.work, work);
        model.begin(Point { x: -1850, y: -150 }, work, 8);
        model.update(Point { x: -1840, y: -140 }, work);
        model.release();
        assert!(model.accepted().is_none());
    }
}
