# Plasma controller and bounded walking — October 18, 2026

Verified locally on Nyarch, KDE Plasma/KWin Wayland, the `eDP-1` output, and the supplied personal Mambo model. This supersedes the static presentation behavior described in VALIDATION.md.

## Working behavior

The per-user Plasma applet is installed and enabled in the existing system tray. Its icon comes from the system's `user-identity` icon theme entry. The popup uses Plasma Components and Kirigami for its switch, area button, spin boxes, messages, and spacing. The temporary desktop-container experiment was removed; the tray control and roaming surface are separate.

Spectacle's native rectangular selector was exercised and returned a logical rectangle at (1000, 480), 801 × 521. Its isolated configuration and temporary screenshot were removed afterward. The implementation reads `GuiConfig/selectionRect` from Spectacle's own configuration schema and retains the prior area when selection is cancelled. This is an integration with the installed Spectacle version, not a stable rectangle-selection D-Bus API.

A live width update from 1920 to 1840 was applied and restored without changing the renderer PID. The Rust host observed the atomic frame update and resized its GPU surface. Output-local geometry is checked against the connected output before application. One rectangular area on one connected output is supported; cross-output selection and hotplug recovery have not been validated.

The native Qt backend was exercised directly through its QML type: stop removed the running process, start launched a different PID, startup reached `Desktop ready`, and the new process's working directory was `/run/user/1000/desktop-companion`. The applet retains its helper path in `~/.config/desktop-companionrc`, so login-session runtime cleanup does not erase the launcher setting. It does not install an autostart service.

## Peek at Desktop regression

A custom layer-shell namespace was interpreted by KWin as a normal window and hidden by Peek at Desktop. The host now uses KWin's recognized `dock` scope while retaining the overlay layer, keyboard interactivity `none`, empty input region, and exclusive zone `-1`. This reserves no panel space and creates no conventional application window. The user confirmed that Peek now works with Mambo remaining visible.

A KWin scripting inspection after the fix reported exactly one surface for the renderer PID: `dock=true`, `normalWindow=false`, `active=false`, `skipTaskbar=true`, and `skipSwitcher=true`. Its geometry matched the selected 1920 × 1080 area at (0, 0). That whole-output area was selected explicitly during interaction; the application does not choose a full desktop frame automatically.

## Motion and build checks

Six Rust tests pass. Declarative fixtures cover idle playback, walking foot target reach through 600 samples and direction reversals, travel confinement across changing frame widths, analytic limb reach/lengths, retargeting, skin compaction, and alpha conversion. The synthetic walking rig stays within 1 mm of its requested stance/swing targets. These are solver tests, not measurements of physical foot sliding in desktop pixels.

Rust formatting and Clippy with warnings denied pass. The Qt adapter builds with `-Wall -Wextra -Wpedantic -Werror`. A raw standalone QML lint run cannot resolve the locally built native plugin type or Plasma's injected translation context; live loading in plasmashell and backend execution were used to verify integration instead. No new full click-through or resource-use benchmark was recorded for this milestone; earlier static utilization numbers do not describe live walking.

Local, ignored evidence: `build/plasma-frame-results.json`, `build/plasma-control-results.json`, `build/plasma-install.log`, `build/tray-popup.png`, and the per-user runtime process log. The source model and desktop screenshots remain untracked.

## References

- [KDE Plasma widget setup](https://develop.kde.org/docs/plasma/widget/setup/): package structure and Plasma 6 QML host.
- [KWin layer-shell window implementation](https://github.com/KDE/kwin/blob/master/src/layershellv1window.cpp): recognized scope-to-window-type mapping and overlay stacking.
- [KWin workspace implementation](https://github.com/KDE/kwin/blob/master/src/workspace.cpp): dock/desktop exclusions from Show Desktop hiding.
- [Spectacle configuration schema](https://github.com/KDE/spectacle/blob/master/src/Gui/SettingsDialog/spectacle.kcfg): remembered rectangle and clipboard settings.
- [Spectacle selection editor](https://github.com/KDE/spectacle/blob/master/src/Gui/SelectionEditor.cpp): accepted logical rectangle persistence.
