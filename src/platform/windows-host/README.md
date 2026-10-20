# Native Windows host

This platform crate owns Windows FFI. The application crate keeps its
`unsafe_code = "forbid"` policy and consumes safe events, rectangles and pixels.
`Host` is confined to its creating thread and owns its hidden controller window,
click-through overlay, GDI backing bitmap, icon, session mutex and DPI context.
Its drop order removes the notification icon and destroys HWNDs while callback
state remains alive, then releases native handles and restores the DPI context.

The native callback queues commands. Popup menus and file dialogs run outside
callback-state borrows, only after user interaction. The hidden probe does not
register a notification icon, show windows, activate a window or inject input.
An Explorer restart re-registers the real controller's notification icon.

The overlay uses `WS_EX_NOACTIVATE`, `WS_EX_TRANSPARENT`, `WS_EX_TOOLWINDOW` and
`WS_EX_LAYERED`. `UpdateLayeredWindow` receives top-down premultiplied BGRA in a
bounded 32-bit DIB. The caller owns animation and model validation; this crate
neither loads models nor grants plugin execution authority. The tray icon is
original procedural artwork, with no external asset dependency.

Windows SDK notification-interface selection (`NOTIFYICON_VERSION_4`) is an
external API requirement, not an application compatibility version or a legacy
adapter. Settings and plugin contracts remain structurally validated.

API references:

- [Notification area](https://learn.microsoft.com/en-us/windows/win32/shell/notification-area)
- [Notification icon structure](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/ns-shellapi-notifyicondataw)
- [Layered window presentation](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-updatelayeredwindow)
- [Window features and input behavior](https://learn.microsoft.com/en-us/windows/win32/winmsg/window-features)
