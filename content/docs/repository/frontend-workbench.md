# Frontend workbench

Use Node.js 24 and npm. From the repository root, install the frontend's locked dependencies.

```sh
npm --prefix source/frontend ci --ignore-scripts
```

| VS Code task | Equivalent command | Where to work |
| --- | --- | --- |
| **Frontend: Browser** | `npm --prefix source/frontend run dev` | [Vite](http://127.0.0.1:1420) runs the application with a mock runtime and an empty roster. |
| **Frontend: Storybook** | `npm --prefix source/frontend run storybook` | [Storybook](http://127.0.0.1:6006) previews the application states and shared controls. |
| **Desktop: Tauri** | `npm --prefix source/frontend run desktop` | Opens the desktop management app and talks to the Rust runtime. |

Run tasks through **Tasks: Run Task**. Browser and Storybook sessions can run together and update on save. Stop the Browser task before starting the Tauri task, which starts its own Vite server on the same port.

Edit the application shell in `source/frontend/src/App.tsx`, shared theme tokens in `source/frontend/src/index.css`, and shadcn primitives in `source/frontend/src/components/ui/`. Stories live alongside the components. Open **Empty Roster** or **Scrollable Roster** to work on the same 420 × 440 panel used by the desktop shell. Each story can supply its own mock snapshot. Character settings use a compact list with separate **Behavior**, **Animations**, and **Rig & IK** pages. Set shared behavior and animation playlists under **Settings → Companion defaults**. Character settings show which values inherit and offer **Use defaults** to clear an override. The managed Linux renderer applies Idle and Movement playlists. Reaction, gesture, and dance assignments are UI and configuration groundwork for later runtime support. **Debug** contains the overlay switches, and **Character details** handles the name and model. The **Character Workflow** story exercises adding, changing settings, editing, and removing a demo character. Browser and Storybook changes live in memory and the mock uses the selected model’s filename. In Tauri, Rust owns setup and character configuration in its SQLite store. The native picker uses the enabled model provider’s extension filter, then the runtime validates the selected file before saving. The current model provider supports VRM. On KDE, the native shell reads the current palette from `kdeglobals` when the window opens. Browser previews and other hosts use WebView system colors.


## Animation imports

See the [Virtual Character Asset specification](virtual-character-asset.md) for the shared native format and the planned loader cutover.

The clip picker accepts VRMA and Desktop Companion motion files (`.dcmotion`). The first load converts a VRMA into validated canonical humanoid samples and stores it by source hash and compiler revision in the user motion cache. The canonical format uses a shared 60 Hz timeline with the exact final sample, humanoid rotation deltas, normalized hip offsets, and optional authored heading. Source files and playlist selections remain intact.

Use `--compile-animation INPUT OUTPUT.dcmotion [HEADING_DEGREES]` to convert a VRMA explicitly. For Unity clips, evaluate the source on its original humanoid in the [Unity reference project](../../../plugins/built-in/unity/development/unity-reference/README.md) and use `--compile-motion-reference MODEL POSES MOTION OUTPUT.dcmotion`. The original-rig route avoids rebuilding the source skeleton before sampling. `--compare-motion-reference MODEL POSES MOTION ASSET` reports rotation and foot-position differences against the Unity samples.

## Native management shell

Install the [Tauri desktop prerequisites](https://v2.tauri.app/start/prerequisites/) for your host. The shell uses the pinned Rust toolchain in `source/desktop/rust-toolchain.toml`. On Linux, its WebView uses WebKitGTK 4.1 and its tray uses an AppIndicator library. Tray visibility depends on the desktop session.

The management shell has an independent Cargo manifest and lockfile so the existing runtime’s workspace-wide tests can run without WebView libraries. Set `DESKTOP_COMPANION_RUNTIME` to the absolute path of a runtime executable built from this checkout, or place the runtime beside the shell. Set `DESKTOP_COMPANION_DATA` to an isolated directory when testing first-run setup and import.

The first-run flow saves the interface language. English is the available translation and the fallback for System default. The window and tray belong to Tauri. The runtime owns provider validation and saved configuration through a local request command that works without an open window. On Linux Wayland with layer-shell, the runtime starts the first enabled character. It uses a separate managed process that can continue with the window hidden. Character settings are read from the same store. The Animations page groups VRMA assignments into Idle, Movement, Reactions, Gestures, and Dance. The current renderer applies Idle and Movement clips using relative weights. Both playlists start with a bundled clip and require at least one entry. When none are enabled, the process waits without a GPU surface. Other platforms still use their existing native renderer entry points.

On the managed Wayland renderer, **Interactive** pauses wandering on hover and allows dragging anywhere on the current display. **Ambient** wanders less often and passes pointer input through. **Stationary** starts with travel off and still allows dragging. Cursor gaze is independent of the preset and uses the installed KDE cursor bridge. **Behavior → Choose area** uses Spectacle to select a wandering rectangle on one output. A character dropped outside that rectangle stays there until moved back inside. Browser and Storybook use a sample rectangle.

Use **Hide Window** in the tray to keep companions running in the background. **Open Desktop Companion** brings the window back. Closing the window or choosing **Quit** stops the managed Wayland renderer and exits the app. On Plasma, the legacy applet can be disabled under **System Tray Settings → Entries** while keeping the legacy package installed.

## Verification

```sh
node dependencies/packages/checks/testSuites/run.cjs frontend
node dependencies/packages/checks/testSuites/run.cjs frontend management-build
```

The first command runs the browser and Storybook builds used in repository validation. The opt-in native check builds the release management executable without an installer. Build outputs are under `build/`.

| Target | Management shell | Native character rendering |
| --- | --- | --- |
| Windows x64 | Untested | Existing Windows host retained |
| Windows ARM64 | Untested | Existing Windows host retained |
| Linux X11 | x64 Xvfb smoke passed with Vite and embedded assets, including the runtime probe and launcher reopening. Desktop tray untested. | No X11 renderer adapter |
| Linux Wayland | Untested | Existing layer-shell host retained |
| macOS Intel | Untested | No macOS renderer adapter |
| macOS Apple Silicon | Untested | No macOS renderer adapter |

Full desktop tray acceptance, resource measurements, and installer packaging are follow-up work.
