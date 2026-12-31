# Theme Package Specification (Schema Version 1)

Desktop Companion theme packages use standard JSON manifests (`theme.json` for imported QSS themes or embedded preset JSON files). Every section except `schemaVersion` is optional. Palette-only and QSS-only themes remain fully compatible.

## Top-Level Fields

- `schemaVersion` (integer, optional, defaults to `1`): manifest schema version. Unknown major versions are rejected.
- `family` (string): family name shown in the theme selector tree.
- `subcategory` (string, presets only): `"Color Schemes"`, `"Classic Desktop"`, or `"Experimental"`.
- `baseStyle` (string, optional): Qt widget style name (defaults to `"Fusion"` for presets and QSS themes).
- `widgetStyle` (string, optional): opt-in reusable widget chrome layer (`"native"` by default, or `"modern"` for VS Code-style `QSplitter` sashes, minimalist hit-test-verified scrollbars, and clean 1 px dividers). Material themes implicitly use `"modern"` as their base widget layer.
- `paletteSource` (string, optional): `"system"` leaves palette roles owned by the active platform and system color scheme.
- `upstream`: `{ "repository": "...", "license": "...", "attribution": "..." }`.
- `parameters` (array, optional): declarative user-configurable settings rendered as native Qt controls.
- `background` (object, optional): declarative background layer (`solid`, `linearGradient`, `radialGradient`, or `image`).
- `windowEffects` (object, optional): opt-in compositor effects (`blurBehind`, `translucentWindow`).

## Parameters (`parameters[]`)

Each entry supports:
- `id` (string, required): stable identifier matching `[A-Za-z_][A-Za-z0-9_]*`.
- `type` (string, required): `"bool"`, `"int"`, `"double"`, `"enum"`, `"color"`, or `"image"`.
- `label` (string, required): human-readable label.
- `description` (string, optional): tooltip/description.
- `group` (string, optional): customization section label. Sections follow the first occurrence of each visible group in the manifest.
- `scope` (string, optional): places this parameter in a material scope within its section, in manifest order.
- `enabledBy` (string, optional): ID of a boolean parameter whose effective true value enables this field.
- `activeWhenAny` (array of parameter IDs, optional): at least one referenced effective value must be above zero. This condition combines with `enabledBy`.
- `disabledReason` (string, optional): tooltip explanation when a parameter dependency is inactive.
- `invertToggle` (bool, optional): reverses the checkbox presentation while retaining the stored value and binding semantics.
- `compositorOwned` (bool, optional): disables the editor when the configured compositor material owns the window surface.
- `requiresOpticalWorker` (bool, optional): disables settings for GPU-only material operations when the preview worker is unavailable.
- `hidden` (bool, optional): keeps a bound implementation parameter available to imports/tests without adding it to the user-facing options page.
- `default` (typed value, required): validated against `type` and constraints.
- `min`, `max`, `step` (numbers, for `int`/`double`): finite numbers with `min <= max`.
- `unit` (string, optional): suffix such as `"%"` or `"px"`.
- `options` (array of `{ "value": "...", "label": "..." }`, required for `enum`).

## Binding Syntax

- **JSON properties** (`palette`, `background`, `windowEffects`): reference a parameter with `"$param:<id>"`.
- **System palette colors**: `"$system:window"`, `"$system:base"`, `"$system:button"`, `"$system:text"`, `"$system:accent"`, and `"$system:highlight"` resolve against the current Qt system palette.
- **QSS stylesheets (single canonical syntax):** `/*@param:<id>*/`
  - Values are strictly validated and formatted for their declared type before the final stylesheet sanitizer runs.
  - `int`/`double` must be finite and clamped to `[min, max]`.
  - `bool` serializes as `1` or `0`.
  - `color` must parse as a valid `#RRGGBB` or `#AARRGGBB` `QColor`.
  - `enum` must match a declared option `value` and contain only `[A-Za-z0-9_-]`.
  - `image` must resolve to a validated local regular file contained inside the theme directory (or a staged managed asset), never arbitrary external URLs.

## Background (`background`)

- `type`: `"solid"`, `"linearGradient"`, `"radialGradient"`, or `"image"`.
- `color`: hex color or `"$param:<id>"` (for `solid`).
- `angle`: degrees for `linearGradient`.
- `stops`: array of `{ "pos": 0.0..1.0, "color": "#RRGGBB" | "$param:<id>" }`.
- `image`: relative asset path or `"$param:<id>"` (for `image`).
- `opacity`: `0.0` to `1.0` (or percentage `0..100` when bound to a parameter whose unit is `"%"`).
- `blurRadius`: `0` to `32` px (cached internal image blur only).
- `scale`: `"cover"`, `"contain"`, `"stretch"`, or `"tile"`.
- `alignment`: `"center"`, `"top"`, `"bottom"`, `"left"`, `"right"`.
- `cornerRadius` and `controlOpacity` accept the same numeric or parameter-reference forms as `opacity`.
- `edgeMode` may be `"painted"` (legacy gradients) or `"transmitted"` (rounded material transmission and broad surface reflection, without Qt contour strokes).

## Window Effects (`windowEffects`)

- `translucentWindow` (bool or `"$param:<id>"`): opt-in `Qt::WA_TranslucentBackground`.
- `blurBehind` (bool or `"$param:<id>"`): opt-in compositor backdrop blur via `KWindowEffects::enableBlurBehind` when supported at runtime. Note: KWin controls blur strength globally, so `blurBehind` is boolean-only.

## Asset Safety Limits

- QSS stylesheet max size: 1 MB.
- Background image max compressed size: 16 MB.
- Background image max decoded dimensions: 8192 x 8192 px.
- Symlinks and path traversal (`../`) are rejected.
- Remote URLs (`http:`, `https:`, `ftp:`, `//`) are stripped.

## Element colors and responses

A material preset can add a color parameter to any Elements category using
`"default": "inherit"` and `"controlColor": { "role": "buttons", "slot": "fill" }`.
Use one parameter per role and slot. The shared role is `all`. The widget roles
match the material role names. The explicit action roles are `primary` and
`destructive` and inherit the `buttons` role. Supported slots are `fill`,
`text`, `selection`, and `focus`. Authors can give text parameters
`requiresThemeForeground` so the accessibility foreground takes priority.

An inherited color leaves the parameter unset. A category can override an
individual color without enabling that category's material geometry override.


An optional integer parameter can override one element's hover or press strength
with `"elementResponse": { "role": "buttons", "state": "hover" }`.
Use a range of −1 to 100 and a default of −1 so the element uses the shared
response until the user sets a local value. The buttons' actions use the Buttons
response when only that category overrides the shared value.


Element state colors use the existing theme-scoped override store. The key is
`element_<role>_<state>_<channel>`. The channels are `background`,
`foreground`, and `border`. A preset exposes a role by declaring a control
color for that role. The legacy color parameters still resolve as fallbacks.
