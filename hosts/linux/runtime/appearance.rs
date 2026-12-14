//! Read the colors KDE writes to the current user's active color scheme.

use std::{env, fs, path::PathBuf};

#[derive(Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Palette {
    background: Option<[u8; 3]>,
    foreground: Option<[u8; 3]>,
    button: Option<[u8; 3]>,
    button_text: Option<[u8; 3]>,
    muted_foreground: Option<[u8; 3]>,
    focus: Option<[u8; 3]>,
    selection: Option<[u8; 3]>,
    selection_text: Option<[u8; 3]>,
}

fn rgb(value: &str) -> Option<[u8; 3]> {
    let mut channels = value.split(',').map(|channel| channel.trim().parse().ok());
    let color = [channels.next()??, channels.next()??, channels.next()??];
    channels.next().is_none().then_some(color)
}

fn parse_palette(config: &str) -> Option<Palette> {
    let mut palette = Palette::default();
    let mut section = "";
    for line in config.lines().map(str::trim) {
        if let Some(group) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            section = group;
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let color = match (section, key.trim()) {
            ("Colors:Window", "BackgroundNormal") => &mut palette.background,
            ("Colors:Window", "ForegroundNormal") => &mut palette.foreground,
            ("Colors:Window", "ForegroundInactive") => &mut palette.muted_foreground,
            ("Colors:Button", "BackgroundNormal") => &mut palette.button,
            ("Colors:Button", "ForegroundNormal") => &mut palette.button_text,
            ("Colors:Button", "DecorationFocus") => &mut palette.focus,
            ("Colors:Selection", "BackgroundNormal") => &mut palette.selection,
            ("Colors:Selection", "ForegroundNormal") => &mut palette.selection_text,
            _ => continue,
        };
        *color = rgb(value);
    }
    palette.background?;
    palette.foreground?;
    if palette.selection.is_none() || palette.selection_text.is_none() {
        palette.selection = None;
        palette.selection_text = None;
    }
    Some(palette)
}

pub(crate) fn read() -> Option<Palette> {
    let desktops = env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if !desktops
        .split(':')
        .any(|name| name.eq_ignore_ascii_case("kde"))
        && env::var("KDE_FULL_SESSION").as_deref() != Ok("true")
    {
        return None;
    }
    let config_dir = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    parse_palette(&fs::read_to_string(config_dir.join("kdeglobals")).ok()?)
}

#[cfg(test)]
mod tests {
    use super::parse_palette;

    #[test]
    fn uses_selection_colors_only_as_a_pair() {
        let config = "[Colors:Window]\nBackgroundNormal=32,35,38\nForegroundNormal=239,240,241\n[Colors:Selection]\nBackgroundNormal=181,122,59\n";
        let incomplete = parse_palette(config).unwrap();
        assert_eq!(incomplete.selection, None);
        let complete = parse_palette(&format!("{config}ForegroundNormal=0,0,0")).unwrap();
        assert_eq!(complete.selection, Some([181, 122, 59]));
        assert_eq!(complete.selection_text, Some([0, 0, 0]));
    }

    #[test]
    fn reads_window_and_button_colors_without_accepting_invalid_channels() {
        let palette = parse_palette(
            "[Colors:Window]\nBackgroundNormal=32,35,38\nForegroundNormal=239,240,241\n\
             [Colors:Button]\nForegroundNormal=240,240,240\nDecorationFocus=256,2,3",
        )
        .unwrap();
        assert_eq!(palette.background, Some([32, 35, 38]));
        assert_eq!(palette.button_text, Some([240, 240, 240]));
        assert_eq!(palette.focus, None);
        assert!(parse_palette("[Colors:Window]\nBackgroundNormal=32,35,38").is_none());
    }
}
