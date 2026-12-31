# Liquid Glass element audit

Open **Settings > Appearance > Application Theme > Elements** in the Qt management application. Select an element and expand a state to see its colors, sample, contrast reading, and reset controls. The isolated appearance probe also exposes the diagnostic gallery for exercising individual widgets.

## Rendering checks

The inspection used Qt 6.12.1 with Liquid Glass in a separate KWin 6.8.4 Wayland session and a fresh settings profile. Each of the 15 lab categories was captured independently. The probe switched each sample between enabled and disabled. Focus, hover, and pressed states also have focused painter checks in `style_tests.cpp`.

- **Buttons, Primary Actions, Destructive Actions, Navigation Buttons, and Tool Buttons.** Checked distinct action colors, button text through hover and press, disabled text, and independent keyboard focus color. Shared colors and response settings resolve before local overrides are applied to the sample.
- **Selection Indicators and Tabs.** Checked an idle row, a selected row, a separate hovered row, and a disabled tab. The sidebar and list selection coat paints synchronously and stays visible when the pointer moves away. Hover and selection paint once and remain visually distinct.
- **Text Inputs.** Checked editable and placeholder text, the combo disclosure, and both spin arrows. Framed line edits now use the material panel path. They retain a visible boundary while the optical tile is pending.
- **Slider Thumbs and Slider Tracks.** Checked the thumb, progress segment, unfilled track, and ticks independently.
- **Checkboxes and Radio Buttons.** Checked unchecked, checked, and mixed checkbox states, plus selected and unselected radio states.
- **Menu Selection, Scrollbars and Splitters, and Tables and Containers.** Inspected the menu trigger and disclosure, scrollbar thumb, splitter, table header, selected cell, and container frame. Tested actual sidebar divider movement in both directions. Scrollbar, splitter, and table header checks were visual.

Both settings sidebars use standalone chevrons. Hovering one row leaves the other chevrons alone. The hierarchy inside the rig data tree keeps its own rendering.

## Contrast checks

The inspector uses sRGB relative luminance and composites transparency over the estimated backing before calculating the ratio. It reports the two colors used in each comparison, uses full precision at the threshold, and displays a below-target value without rounding it up. Tests cover black on white, identical colors, the two nearest opaque grays on either side of the white-background text threshold, and alpha composition against a Qt-rendered pixel. The targets are 4.5:1 for ordinary text and 3:1 for meaningful non-text indicators. [W3C text contrast](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html) and [W3C non-text contrast](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html).

The default selected text in the isolated Liquid Glass palette measured 3.11:1 on its gray highlight. The shared input painter now selects a readable foreground for the default highlight. The same pair measured 6.57:1 after the fix. Custom colors remain editable and receive advisory warnings when a measured pair falls below its target.

Glass readings are estimates against the app backing. Compositor effects and the desktop behind the window can change the final pixels. Disabled controls are available for visual inspection.
