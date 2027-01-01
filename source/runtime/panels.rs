//! KDE Plasma panel geometry used by the taskbar snap gesture.

use serde::Deserialize;
use std::collections::{HashMap, HashSet};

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
    pub panel_edge: Option<PanelEdge>,
    pub updated_at: Option<u64>,
    pub received_at: Option<u64>,
}

impl WindowRect {
    pub(super) fn same_desktop_state(&self, other: &Self) -> bool {
        self.id == other.id
            && [self.x, self.y, self.width, self.height]
                == [other.x, other.y, other.width, other.height]
            && self.visible == other.visible
            && self.snap_eligible == other.snap_eligible
            && self.panel_edge == other.panel_edge
    }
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
            panel_edge: None,
            updated_at: None,
            received_at: None,
        }
    }
}

pub(super) fn occlusion_rects(
    windows: &[WindowRect],
    attached_window: &str,
    origin: (i32, i32),
    size: (f32, f32),
) -> Vec<[f32; 4]> {
    let Some(attached_index) = windows
        .iter()
        .position(|window| window.id == attached_window)
    else {
        return Vec::new();
    };
    // KWin publishes stackingOrder from bottom to top. The overlay must hide
    // behind the attached window and anything stacked above it, but stay above
    // windows below the attachment target.
    windows
        .iter()
        .skip(attached_index)
        .filter_map(|window| {
            let (width, height) = size;
            if !window.visible
                || !width.is_finite()
                || !height.is_finite()
                || width <= 0.0
                || height <= 0.0
            {
                return None;
            }
            let x = window.x - origin.0 as f32;
            let y = window.y - origin.1 as f32;
            let x0 = x.max(0.0);
            let y0 = y.max(0.0);
            let x1 = (x + window.width).min(width);
            let y1 = (y + window.height).min(height);
            (x1 > x0 && y1 > y0).then_some([
                x0 / width,
                y0 / height,
                (x1 - x0) / width,
                (y1 - y0) / height,
            ])
        })
        .collect()
}

pub(super) fn visible_rect(
    window: &WindowRect,
    origin: (i32, i32),
    size: (f32, f32),
) -> Option<[f32; 4]> {
    let (width, height) = size;
    if !window.visible || !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0
    {
        return None;
    }
    let x = window.x - origin.0 as f32;
    let y = window.y - origin.1 as f32;
    let x0 = x.max(0.0);
    let y0 = y.max(0.0);
    let x1 = (x + window.width).min(width);
    let y1 = (y + window.height).min(height);
    (x1 > x0 && y1 > y0).then_some([x0 / width, y0 / height, x1 / width, y1 / height])
}

pub(super) fn xywh([x0, y0, x1, y1]: [f32; 4]) -> [f32; 4] {
    [x0, y0, x1 - x0, y1 - y0]
}

/// Normalized window rectangles in top-to-bottom order, shared by every actor on the view.
pub(super) struct WindowPanes<'a> {
    pub(super) rectangles: Vec<[f32; 4]>,
    by_id: HashMap<&'a str, ([f32; 4], usize)>,
}

impl<'a> WindowPanes<'a> {
    pub(super) fn new(windows: &'a [WindowRect], origin: (i32, i32), size: (f32, f32)) -> Self {
        let mut rectangles = Vec::new();
        let mut by_id = HashMap::with_capacity(windows.len());
        let mut seen = HashSet::with_capacity(windows.len());
        for window in windows.iter().rev() {
            let rect = visible_rect(window, origin, size);
            by_id.insert(
                window.id.as_str(),
                (rect.unwrap_or([0.0; 4]), rectangles.len()),
            );
            if let Some(rect) = rect
                && seen.insert(rect.map(f32::to_bits))
            {
                rectangles.push(rect);
            }
        }
        Self { rectangles, by_id }
    }

    pub(super) fn for_actor(
        &self,
        id: &str,
        depth: f32,
    ) -> Option<crate::app::rendering::attachment::ActorPane> {
        let &(pane, higher_count) = self.by_id.get(id)?;
        Some(crate::app::rendering::attachment::ActorPane {
            pane,
            higher_count,
            depth,
        })
    }
}

use super::behavior::Placement;
use crate::management::{PanelAttachment, TaskbarPlacement};

pub(super) fn snap_target(
    pointer: (f32, f32),
    origin: (i32, i32),
    placement: &Placement,
    windows: &[WindowRect],
) -> Option<TaskbarPlacement> {
    let (x, y) = pointer;
    let origin = (origin.0 as f32, origin.1 as f32);
    let bottom = origin.1 + placement.screen.1 as f32;
    let right = origin.0 + placement.screen.0 as f32;
    let range = (placement.height * 0.22).clamp(30.0, 105.0);
    if !(origin.0..=right).contains(&x) {
        return None;
    }
    let panel = windows
        .iter()
        .rev()
        .filter_map(|panel| {
            if !panel.visible || panel.width <= 0.0 || panel.height <= 0.0 {
                return None;
            }
            let edge = panel.panel_edge?;
            let (offset, distance) = match edge {
                PanelEdge::Bottom => ((x - panel.x) / panel.width, (y - panel.y).abs()),
                PanelEdge::Top => (
                    (x - panel.x) / panel.width,
                    (y - panel.y - panel.height).abs(),
                ),
                PanelEdge::Left => (
                    (y - panel.y) / panel.height,
                    (x - panel.x - panel.width).abs(),
                ),
                PanelEdge::Right => ((y - panel.y) / panel.height, (x - panel.x).abs()),
            };
            ((0.0..=1.0).contains(&offset) && distance <= range)
                .then_some((panel, offset, distance))
        })
        .min_by(|a, b| a.2.total_cmp(&b.2));
    let screen_distance = (bottom - y).abs();
    let alternative_distance = panel.map_or(screen_distance, |(_, _, distance)| distance);
    let window = windows
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, w)| {
            w.visible
                && w.snap_eligible
                && w.panel_edge.is_none()
                && w.y >= origin.1
                && w.y < bottom
                && w.width.is_finite()
                && w.height > 0.0
                && x >= w.x
                && x <= w.x + w.width
        })
        .filter(|(i, w)| {
            !windows[i + 1..].iter().any(|above| {
                above.visible
                    && x >= above.x
                    && x <= above.x + above.width
                    && w.y >= above.y
                    && w.y < above.y + above.height
            })
        })
        .map(|(_, w)| (w, (w.y - y).abs()))
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((window, distance)) = window
        && distance <= range
        && (alternative_distance > range || distance <= alternative_distance)
    {
        return Some(TaskbarPlacement {
            x: (x - placement.width * 0.5).round() as i32,
            y: window.y.round() as i32,
            window: Some(window.id.clone()),
            window_offset: Some((x - window.x).round() as i32),
            panel: None,
            support_edge: true,
        });
    }
    if let Some((panel, along, _)) = panel {
        return Some(TaskbarPlacement {
            x: (x - placement.width * 0.5).round() as i32,
            y: y.round() as i32,
            window: None,
            window_offset: None,
            panel: Some(PanelAttachment {
                id: panel.id.clone(),
                along,
            }),
            support_edge: true,
        });
    }
    (screen_distance <= range).then(|| TaskbarPlacement {
        x: (x - placement.width * 0.5).round() as i32,
        y: bottom.round() as i32,
        window: None,
        window_offset: None,
        panel: None,
        support_edge: true,
    })
}

/// Legacy bottom-edge records represent the desktop floor, not a seat.
pub(super) fn is_floor(snap: &TaskbarPlacement) -> bool {
    snap.support_edge && snap.window.is_none() && snap.panel.is_none()
}

/// Returns the avatar origin and the support edge in output coordinates.
pub(super) fn resolve(
    snap: &TaskbarPlacement,
    windows: &[WindowRect],
    origin: (i32, i32),
    width: f32,
) -> Option<(f32, f32)> {
    let (x, y) = if let Some(attachment) = &snap.panel {
        let panel = windows.iter().find(|panel| panel.id == attachment.id)?;
        let along = attachment.along.clamp(0.0, 1.0);
        let x = panel.x + along * panel.width - width * 0.5;
        let y = panel.y + along * panel.height;
        match panel.panel_edge? {
            PanelEdge::Top => (x, panel.y + panel.height),
            PanelEdge::Bottom => (x, panel.y),
            PanelEdge::Left => (panel.x + panel.width, y),
            PanelEdge::Right => (panel.x - width, y),
        }
    } else if let Some(id) = &snap.window {
        let window = windows.iter().find(|w| &w.id == id)?;
        let offset =
            (snap.window_offset.unwrap_or_default() as f32).clamp(0.0, window.width.max(0.0));
        (window.x + offset - width * 0.5, window.y)
    } else {
        (snap.x as f32, snap.y as f32)
    };
    Some((x - origin.0 as f32, y - origin.1 as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_prefers_visible_window_edges_and_tracks_window_movement() {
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
        let snap = snap_target((250.0, 400.0), (0, 0), &placement, &windows).unwrap();
        assert_eq!(snap.window.as_deref(), Some("above"));
        windows[1].x += 50.0;
        windows[1].y += 20.0;
        assert_eq!(
            resolve(&snap, &windows, (0, 0), 200.0),
            Some((200.0, 415.0))
        );
        windows.pop();
        assert_eq!(resolve(&snap, &windows, (0, 0), 200.0), None);
        let floor = snap_target((250.0, 1070.0), (0, 0), &placement, &windows).unwrap();
        assert_eq!((floor.window, floor.y), (None, 1080));
        assert!(snap_target((250.0, 800.0), (0, 0), &placement, &windows).is_none());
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
            panel_edge: None,
            updated_at: None,
            received_at: None,
        };
        let saved = TaskbarPlacement {
            x: 200,
            y: 200,
            window: Some(window.id.clone()),
            window_offset: Some(200),
            panel: None,
            support_edge: true,
        };
        assert_eq!(
            resolve(&saved, std::slice::from_ref(&window), (0, 0), 200.0),
            Some((220.0, 200.0))
        );
        assert!(
            occlusion_rects(
                std::slice::from_ref(&window),
                &window.id,
                (0, 0),
                (1920.0, 1080.0)
            )
            .is_empty()
        );
    }

    #[test]
    fn panel_snap_tracks_live_size_position_and_orientation() {
        let placement = Placement {
            width: 200.0,
            height: 400.0,
            ppm: 250.0,
            floor: 700.0,
            top: 20.0,
            screen: (1920, 1080),
        };
        let mut panel = WindowRect {
            id: "panel".into(),
            x: 100.0,
            y: 1040.0,
            width: 1000.0,
            height: 40.0,
            snap_eligible: false,
            panel_edge: Some(PanelEdge::Bottom),
            ..WindowRect::default()
        };
        let saved = snap_target(
            (350.0, 1040.0),
            (0, 0),
            &placement,
            std::slice::from_ref(&panel),
        )
        .unwrap();
        assert!(saved.window.is_none());
        assert_eq!(saved.panel.as_ref().unwrap().along, 0.25);
        assert_eq!(
            resolve(
                &saved,
                std::slice::from_ref(&panel),
                (0, 0),
                placement.width
            ),
            Some((250.0, 1040.0))
        );
        panel.x = 0.0;
        panel.y = 80.0;
        panel.width = 48.0;
        panel.height = 800.0;
        panel.panel_edge = Some(PanelEdge::Left);
        assert_eq!(
            resolve(
                &saved,
                std::slice::from_ref(&panel),
                (0, 0),
                placement.width
            ),
            Some((48.0, 280.0))
        );
        assert!(resolve(&saved, &[], (0, 0), placement.width).is_none());
    }

    #[test]
    fn actor_pane_preserves_higher_windows_past_legacy_capacity() {
        let mut windows = vec![
            WindowRect {
                id: "below".into(),
                width: 100.0,
                height: 100.0,
                ..WindowRect::default()
            },
            WindowRect {
                id: "attached".into(),
                x: -200.0,
                y: 50.0,
                width: 200.0,
                height: 50.0,
                ..WindowRect::default()
            },
            WindowRect {
                id: "hidden".into(),
                visible: false,
                width: 100.0,
                height: 100.0,
                ..WindowRect::default()
            },
        ];
        for n in 0..70 {
            windows.push(WindowRect {
                id: n.to_string(),
                x: n as f32,
                width: 1.0,
                height: 100.0,
                ..WindowRect::default()
            });
        }
        let desktop = WindowPanes::new(&windows, (-100, 0), (200.0, 100.0));
        let pane = desktop.for_actor("attached", 39.0).unwrap();
        assert_eq!(pane.pane, [0.0, 0.5, 0.5, 1.0]);
        assert_eq!(pane.depth, 39.0);
        assert_eq!(pane.higher_count, 70);
        assert_eq!(desktop.rectangles[0], [0.845, 0.0, 0.85, 1.0]);
        assert_eq!(desktop.for_actor("69", 39.0).unwrap().higher_count, 0);
    }

    #[test]
    fn per_character_occlusion_keeps_higher_windows_past_legacy_capacity() {
        let mut windows = vec![WindowRect {
            id: "attached".into(),
            x: 100.0,
            y: 100.0,
            width: 500.0,
            height: 400.0,
            visible: true,
            ..WindowRect::default()
        }];
        windows.extend((0..70).map(|index| WindowRect {
            id: format!("higher-{index}"),
            x: 200.0,
            y: 200.0,
            width: 100.0,
            height: 100.0,
            visible: true,
            ..WindowRect::default()
        }));
        let occlusion = occlusion_rects(&windows, "attached", (0, 0), (1920.0, 1080.0));
        assert_eq!(occlusion.len(), 71);
    }

    #[test]
    fn window_pane_matches_the_attached_windows_stacking_level() {
        let windows = [
            WindowRect {
                id: "below".into(),
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
                ..WindowRect::default()
            },
            WindowRect {
                id: "attached".into(),
                x: 20.0,
                y: 30.0,
                width: 200.0,
                height: 100.0,
                ..WindowRect::default()
            },
            WindowRect {
                id: "above".into(),
                x: 300.0,
                y: 30.0,
                width: 200.0,
                height: 100.0,
                ..WindowRect::default()
            },
        ];
        assert_eq!(
            occlusion_rects(&windows, "attached", (0, 0), (1920.0, 1080.0)),
            vec![
                [20.0 / 1920.0, 30.0 / 1080.0, 200.0 / 1920.0, 100.0 / 1080.0],
                [
                    300.0 / 1920.0,
                    30.0 / 1080.0,
                    200.0 / 1920.0,
                    100.0 / 1080.0
                ],
            ],
        );
    }
}
