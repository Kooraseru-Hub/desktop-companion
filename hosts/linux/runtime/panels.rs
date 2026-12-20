//! KDE Plasma panel geometry used by the taskbar snap gesture.

use serde::Deserialize;
use std::{
    process::Command,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
pub(super) struct PanelRect {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) edge: PanelEdge,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(super) enum PanelEdge {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct WindowRect {
    pub id: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub visible: bool,
    pub snap_eligible: bool,
}

impl Default for WindowRect {
    fn default() -> Self {
        Self {
            id: String::new(),
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
            visible: true,
            snap_eligible: true,
        }
    }
}

pub(super) fn occlusion_rects(
    windows: &[WindowRect],
    attached_window: &str,
    origin: (i32, i32),
    size: (f32, f32),
) -> Vec<[f32; 4]> {
    let (width, height) = size;
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return Vec::new();
    }
    let Some(attached_index) = windows.iter().position(|window| window.id == attached_window) else {
        return Vec::new();
    };
    // KWin publishes stackingOrder from bottom to top. The overlay must hide
    // behind the attached window and anything stacked above it, but stay above
    // windows below the attachment target.
    windows.iter().skip(attached_index).filter(|window| window.visible).take(64).filter_map(|window| {
        let x0 = (window.x - origin.0 as f32).max(0.0);
        let y0 = (window.y - origin.1 as f32).max(0.0);
        let x1 = (window.x + window.width - origin.0 as f32).min(width);
        let y1 = (window.y + window.height - origin.1 as f32).min(height);
        (x1 > x0 && y1 > y0).then_some([
            x0 / width,
            y0 / height,
            (x1 - x0) / width,
            (y1 - y0) / height,
        ])
    }).collect()
}

use super::behavior::Placement;
use crate::management::TaskbarPlacement;

pub(super) fn snap_target(
    pointer: (f32, f32),
    origin: (i32, i32),
    placement: &Placement,
    windows: &[WindowRect],
    panels: &mut PanelSnapshot,
) -> Option<TaskbarPlacement> {
    let (x, y) = pointer;
    let origin = (origin.0 as f32, origin.1 as f32);
    let bottom = origin.1 + placement.screen.1 as f32;
    let right = origin.0 + placement.screen.0 as f32;
    let range = (placement.height * 0.22).clamp(30.0, 105.0);
    if !(origin.0..=right).contains(&x) {
        return None;
    }
    let screen_edge = panels.bottom_edge(x, bottom).unwrap_or(bottom);
    let screen_distance = (screen_edge - y).abs();
    let window = windows
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, w)| {
            w.visible
                && w.snap_eligible
                && w.y >= origin.1
                && w.y < bottom
                && w.width.is_finite()
                && w.height > 0.0
                && x >= w.x
                && x <= w.x + w.width
        })
        .filter(|(i, w)| {
            !windows[i + 1..].iter().any(|above| {
                x >= above.x
                    && x <= above.x + above.width
                    && w.y >= above.y
                    && w.y < above.y + above.height
            })
        })
        .map(|(_, w)| (w, (w.y - y).abs()))
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((window, distance)) = window
        && distance <= range
        && (screen_distance > range || distance <= screen_distance)
    {
        return Some(TaskbarPlacement {
            x: (x - placement.width * 0.5).round() as i32,
            y: window.y.round() as i32,
            window: Some(window.id.clone()),
            window_offset: Some((x - window.x).round() as i32),
            support_edge: true,
        });
    }
    (screen_distance <= range).then(|| TaskbarPlacement {
        x: (x - placement.width * 0.5).round() as i32,
        y: screen_edge.round() as i32,
        window: None,
        window_offset: None,
        support_edge: true,
    })
}

/// Returns the avatar origin and the support edge in output coordinates.
pub(super) fn resolve(
    snap: &TaskbarPlacement,
    windows: &[WindowRect],
    origin: (i32, i32),
    width: f32,
) -> Option<(f32, f32)> {
    let (x, y) = if let Some(id) = &snap.window {
        let window = windows.iter().find(|w| &w.id == id)?;
        let offset =
            (snap.window_offset.unwrap_or_default() as f32).clamp(0.0, window.width.max(0.0));
        (window.x + offset - width * 0.5, window.y)
    } else {
        (snap.x as f32, snap.y as f32)
    };
    Some((x - origin.0 as f32, y - origin.1 as f32))
}

/// Queries Plasma scripting outside the frame loop and caches a short-lived panel snapshot.
pub(super) struct PanelSnapshot {
    panels: Vec<PanelRect>,
    refreshed: Instant,
}

impl Default for PanelSnapshot {
    fn default() -> Self {
        Self {
            panels: Vec::new(),
            refreshed: Instant::now() - Duration::from_secs(5),
        }
    }
}

impl PanelSnapshot {
    fn bottom_edge(&mut self, x: f32, bottom: f32) -> Option<f32> {
        if self.refreshed.elapsed() >= Duration::from_secs(1) {
            self.refresh();
        }
        self.panels
            .iter()
            .filter(|p| {
                p.edge == PanelEdge::Bottom
                    && (p.y + p.height - bottom).abs() <= 2.0
                    && (p.x..=p.x + p.width).contains(&x)
            })
            .map(|p| p.y)
            .min_by(f32::total_cmp)
    }

    fn refresh(&mut self) {
        self.refreshed = Instant::now();
        let script = r#"print(JSON.stringify(panelIds.map(id => panelById(id)).filter(p => p && p.screen >= 0 && p.location !== 'floating').map(p => { const s=screenGeometry(p.screen), right=s.x+s.width, bottom=s.y+s.height, vertical=p.formFactor === 'vertical', len=p.length, thick=p.height, align=p.alignment, off=p.offset; if (!vertical) { const x=align==='center' ? s.x+(s.width-len)/2+off : align==='right' ? right-len-off : s.x+off; const y=p.location==='top' ? s.y : bottom-thick; return {x,y,width:len,height:thick,edge:p.location}; } const y=align==='center' ? s.y+(s.height-len)/2+off : align==='left' ? bottom-len-off : s.y+off; const x=p.location==='left' ? s.x : right-thick; return {x,y,width:thick,height:len,edge:p.location}; })))"#;
        let Ok(output) = Command::new("busctl")
            .args([
                "--user",
                "--no-pager",
                "--timeout=1s",
                "call",
                "org.kde.plasmashell",
                "/PlasmaShell",
                "org.kde.PlasmaShell",
                "evaluateScript",
                "s",
                script,
            ])
            .output()
        else {
            self.panels.clear();
            return;
        };
        if !output.status.success() {
            self.panels.clear();
            return;
        }
        let response = String::from_utf8_lossy(&output.stdout);
        let Some(encoded) = response.strip_prefix("s ").map(str::trim) else {
            self.panels.clear();
            return;
        };
        let Ok(json) = serde_json::from_str::<String>(encoded) else {
            self.panels.clear();
            return;
        };
        match serde_json::from_str::<Vec<PanelRect>>(&json) {
            Ok(panels)
                if panels.iter().all(|p| {
                    p.width > 0.0 && p.height > 0.0 && p.x.is_finite() && p.y.is_finite()
                }) =>
            {
                self.panels = panels
            }
            _ => self.panels.clear(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_prefers_visible_window_edges_and_tracks_window_movement() {
        let mut panels = PanelSnapshot {
            panels: Vec::new(),
            refreshed: Instant::now(),
        };
        let placement = Placement {
            width: 200.0,
            height: 400.0,
            ppm: 250.0,
            floor: 700.0,
            top: 20.0,
            screen: (1920, 1080),
        };
        let mut windows = vec![
            WindowRect {
                id: "under".into(),
                x: 100.0,
                y: 400.0,
                width: 500.0,
                height: 300.0,
                ..WindowRect::default()
            },
            WindowRect {
                id: "above".into(),
                x: 130.0,
                y: 395.0,
                width: 500.0,
                height: 300.0,
                ..WindowRect::default()
            },
        ];
        let snap = snap_target((250.0, 400.0), (0, 0), &placement, &windows, &mut panels).unwrap();
        assert_eq!(snap.window.as_deref(), Some("above"));
        windows[1].x += 50.0;
        windows[1].y += 20.0;
        assert_eq!(
            resolve(&snap, &windows, (0, 0), 200.0),
            Some((200.0, 415.0))
        );
        windows.pop();
        assert_eq!(resolve(&snap, &windows, (0, 0), 200.0), None);
        let floor =
            snap_target((250.0, 1070.0), (0, 0), &placement, &windows, &mut panels).unwrap();
        assert_eq!((floor.window, floor.y), (None, 1080));
        assert!(snap_target((250.0, 800.0), (0, 0), &placement, &windows, &mut panels).is_none());
    }

    #[test]
    fn minimized_windows_keep_follow_geometry_but_do_not_occlude() {
        let window = WindowRect {
            id: "minimized".into(),
            x: 120.0,
            y: 200.0,
            width: 600.0,
            height: 400.0,
            visible: false,
            snap_eligible: false,
        };
        let saved = TaskbarPlacement {
            x: 200,
            y: 200,
            window: Some(window.id.clone()),
            window_offset: Some(200),
            support_edge: true,
        };
        assert_eq!(resolve(&saved, std::slice::from_ref(&window), (0, 0), 200.0), Some((220.0, 200.0)));
        assert!(occlusion_rects(std::slice::from_ref(&window), &window.id, (0, 0), (1920.0, 1080.0)).is_empty());
    }

    #[test]
    fn window_pane_matches_the_attached_windows_stacking_level() {
        let windows = [
            WindowRect { id: "below".into(), x: 0.0, y: 0.0, width: 10.0, height: 10.0, ..WindowRect::default() },
            WindowRect { id: "attached".into(), x: 20.0, y: 30.0, width: 200.0, height: 100.0, ..WindowRect::default() },
            WindowRect { id: "above".into(), x: 300.0, y: 30.0, width: 200.0, height: 100.0, ..WindowRect::default() },
        ];
        assert_eq!(
            occlusion_rects(&windows, "attached", (0, 0), (1920.0, 1080.0)),
            vec![
                [20.0 / 1920.0, 30.0 / 1080.0, 200.0 / 1920.0, 100.0 / 1080.0],
                [300.0 / 1920.0, 30.0 / 1080.0, 200.0 / 1920.0, 100.0 / 1080.0],
            ],
        );
    }
}
