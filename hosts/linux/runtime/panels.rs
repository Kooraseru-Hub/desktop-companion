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

impl PanelRect {
    pub(super) fn closest_point(self, point: (f32, f32)) -> (f32, f32) {
        (
            point.0.clamp(self.x, self.x + self.width),
            point.1.clamp(self.y, self.y + self.height),
        )
    }

    pub(super) fn distance_to(self, point: (f32, f32)) -> f32 {
        let (x, y) = self.closest_point(point);
        (x - point.0).hypot(y - point.1)
    }

    pub(super) fn avatar_position(self, contact: (f32, f32), size: (f32, f32)) -> (f32, f32) {
        match self.edge {
            PanelEdge::Top => (
                contact.0 - size.0 * 0.5,
                self.y + self.height - size.1 * 0.2,
            ),
            PanelEdge::Left => (self.x + self.width - size.0 * 0.2, contact.1 - size.1 * 0.5),
            PanelEdge::Right => (self.x - size.0 * 0.8, contact.1 - size.1 * 0.5),
            PanelEdge::Bottom => (contact.0 - size.0 * 0.5, self.y - size.1 * 0.8),
        }
    }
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
    pub(super) fn nearest(&mut self, point: (f32, f32)) -> Option<(PanelRect, (f32, f32))> {
        if self.refreshed.elapsed() >= Duration::from_secs(1) {
            self.refresh();
        }
        self.panels
            .iter()
            .copied()
            .map(|panel| (panel, panel.closest_point(point)))
            .min_by(|a, b| a.0.distance_to(point).total_cmp(&b.0.distance_to(point)))
    }

    fn refresh(&mut self) {
        self.refreshed = Instant::now();
        let script = r#"JSON.stringify(panelIds.map(id => panelById(id)).filter(p => p && p.screen >= 0 && p.location !== 'floating').map(p => { const s=screenGeometry(p.screen), right=s.x+s.width, bottom=s.y+s.height, vertical=p.formFactor === 'vertical', len=p.length, thick=p.height, align=p.alignment, off=p.offset; if (!vertical) { const x=align==='center' ? s.x+(s.width-len)/2+off : align==='right' ? right-len-off : s.x+off; const y=p.location==='top' ? s.y : bottom-thick; return {x,y,width:len,height:thick,edge:p.location}; } const y=align==='center' ? s.y+(s.height-len)/2+off : align==='left' ? bottom-len-off : s.y+off; const x=p.location==='left' ? s.x : right-thick; return {x,y,width:thick,height:len,edge:p.location}; }))"#;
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

pub(super) fn close_enough(panel: PanelRect, pointer: (f32, f32), avatar_height: f32) -> bool {
    panel.distance_to(pointer) <= avatar_height.max(1.0)
}

#[cfg(test)]
mod tests {
    use super::{PanelEdge, PanelRect, close_enough};

    #[test]
    fn panel_distance_uses_nearest_edge_and_avatar_height_threshold() {
        let panel = PanelRect {
            x: 0.0,
            y: 100.0,
            width: 200.0,
            height: 20.0,
            edge: super::PanelEdge::Bottom,
        };
        assert_eq!(panel.closest_point((50.0, 80.0)), (50.0, 100.0));
        assert!(close_enough(panel, (50.0, 80.0), 100.0));
        assert!(!close_enough(panel, (50.0, -1.0), 100.0));
    }

    #[test]
    fn avatar_position_respects_each_panel_edge() {
        let size = (100.0, 200.0);
        let contact = (300.0, 400.0);
        let make = |edge| PanelRect {
            x: 10.0,
            y: 20.0,
            width: 40.0,
            height: 30.0,
            edge,
        };
        assert_eq!(
            make(PanelEdge::Top).avatar_position(contact, size),
            (250.0, 10.0)
        );
        assert_eq!(
            make(PanelEdge::Bottom).avatar_position(contact, size),
            (250.0, -140.0)
        );
        assert_eq!(
            make(PanelEdge::Left).avatar_position(contact, size),
            (30.0, 300.0)
        );
        assert_eq!(
            make(PanelEdge::Right).avatar_position(contact, size),
            (-70.0, 300.0)
        );
    }
}
