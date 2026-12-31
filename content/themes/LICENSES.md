# Preset Theme Upstream Attribution & Licenses

Every preset palette JSON file in this directory separates:
1. `tokens`: exact hex values from the upstream project palette specification.
2. `mapping`: Desktop Companion's semantic mapping from those tokens to Qt's `QPalette` roles via the shared `PaletteBuilder`.

| Family | Upstream Repository | License | Notes |
| --- | --- | --- | --- |
| Ayu | https://github.com/ayu-theme/ayu-colors | MIT | Light, Mirage, Dark |
| Catppuccin | https://github.com/catppuccin/palette | MIT | Latte, Frappé, Macchiato, Mocha |
| Dracula | https://github.com/dracula/dracula-theme | MIT | Dracula |
| Everforest | https://github.com/sainnhe/everforest | MIT | Dark Medium, Light Medium |
| GitHub | https://github.com/primer/primitives | MIT | Dark Default, Light Default |
| Gruvbox | https://github.com/morhetz/gruvbox | MIT | Dark Hard, Dark Medium, Dark Soft, Light Medium |
| Kanagawa | https://github.com/rebelot/kanagawa.nvim | MIT | Wave, Dragon, Lotus |
| Material | https://github.com/marko-cerovac/material.nvim | MIT | Oceanic, Darker, Palenight, Lighter |
| Monokai | https://github.com/tanvirtin/monokai.nvim | MIT | Classic (open MIT community definition, not proprietary Sublime Text files) |
| Night Owl | https://github.com/sdras/night-owl-vscode-theme | MIT | Night Owl, Light Owl |
| Nord | https://github.com/nordtheme/nord | MIT | Nord |
| One Dark | https://github.com/atom/one-dark-ui | MIT | One Dark |
| Rosé Pine | https://github.com/rose-pine/rose-pine-theme | MIT | Main, Moon, Dawn |
| Solarized | https://github.com/altercation/solarized | MIT | Dark, Light |
| Tokyo Night | https://github.com/folke/tokyonight.nvim | Apache-2.0 | Night, Storm, Moon, Day |

## Classic Desktop & Experimental Palettes

The `classic-*.json` and `exp-*.json` presets are original color-scheme adaptations inspired by classic operating systems, desktop environments, and aesthetics. They contain hex color values only and do not redistribute any proprietary OS assets, icons, bitmaps, or textures.

Liquid Glass contains original theme values and renderer bindings. Its preview uses [the Glass HQ optical model and MIT notices](https://github.com/rookasrudzianskas/liquid-glass-mac-windows-ios-android/blob/4a8a352419716f851d09d054c843a26c67fb8e99/NOTICE.md) for cached raster controls. The optional renderer uses [liquid-rust under MIT or Apache 2.0](https://github.com/al1h3n/liquid-rust/tree/e5558cea5c52d5c73ab4a3e01056868ab4a0d1f4). These dependencies do not supply theme assets.

- **Windows** (`95`, `98`, `2000` use Qt's built-in `Windows` style for classic beveled controls; `XP (Luna)`, `XP (Royale)`, `XP (Zune)`, `Vista`, `7 (Aero)`, `8 (Metro)`, `10`, `11` use `Fusion`)
- **Macintosh** (`Mac OS 9 (Platinum)`, `Mac OS X (Aqua)`, `macOS (Big Sur)`)
- **KDE** (`KDE 2 (Klassik)`, `KDE 3 (Plastik)`, `KDE 4 (Oxygen)`)
- **GNOME** (`GNOME 2 (Clearlooks)`, `GNOME (Adwaita)`)
- **Ubuntu** (`Human`, `Ambiance`, `Radiance`, `Yaru`)
- **Other Desktops / OS**: `Linux Mint (Mint-Y)`, `elementary OS`, `BeOS`, `Haiku`, `CDE (Motif)`, `NeXTSTEP`, `Amiga Workbench`, `OS/2 Warp`
- **Experimental**: `Frutiger Aero`, `Frutiger Metro`, `Vaporwave`, `Synthwave`, `Retro Terminal (Amber)`, `Retro Terminal (Green)`, `Steam (Classic)`, `Steam (Modern)`
