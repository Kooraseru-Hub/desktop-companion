import { invoke } from "@tauri-apps/api/core";

const paletteTokens = {
  background: "--background",
  foreground: "--foreground",
  button: "--button",
  buttonText: "--button-text",
  mutedForeground: "--muted-foreground",
  focus: "--focus",
  selection: "--selection",
  selectionText: "--selection-text",
} as const;

export type Palette = Partial<Record<keyof typeof paletteTokens, [number, number, number] | null>>;

export async function applyHostAppearance() {
  const palette = await invoke<Palette | null>("management_palette");
  applyPalette(palette);
}

export function applyPalette(palette: Palette | null) {
  if (!palette) return;

  for (const key of Object.keys(paletteTokens) as Array<keyof Palette>) {
    const color = palette[key];
    if (color) document.documentElement.style.setProperty(paletteTokens[key], `rgb(${color.join(", ")})`);
  }
}
