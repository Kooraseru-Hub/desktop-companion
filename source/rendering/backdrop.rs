//! Backdrop color sampling for ambient and rim lighting on Linux desktops.

use crate::app::rendering::BackdropSample;
use crate::management::{BackdropLightingSettings, BackdropSource};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

const GRID_SIZE: usize = 8;

pub(crate) struct BackdropSampler {
    cached_path: Option<PathBuf>,
    cached_mtime: Option<SystemTime>,
    grid: Vec<[f32; 3]>,
    fallback_color: [f32; 3],
    last_sample_at: Option<Instant>,
    current: Option<BackdropSample>,
}

impl Default for BackdropSampler {
    fn default() -> Self {
        Self {
            cached_path: None,
            cached_mtime: None,
            grid: Vec::new(),
            fallback_color: [0.72, 0.76, 0.84],
            last_sample_at: None,
            current: None,
        }
    }
}

impl BackdropSampler {
    /// Samples the backdrop color around `(norm_x, norm_y)` in `[0.0, 1.0]` screen space.
    pub(crate) fn sample(
        &mut self,
        settings: &BackdropLightingSettings,
        norm_x: f32,
        norm_y: f32,
    ) -> Option<BackdropSample> {
        if !settings.enabled || settings.source == BackdropSource::Off {
            self.current = None;
            return None;
        }

        let interval = Duration::from_millis(settings.sample_interval_ms.clamp(100, 10_000) as u64);
        let now = Instant::now();
        if let Some(prev) = self.last_sample_at
            && now.duration_since(prev) < interval
            && self.current.is_some()
        {
            return self.current;
        }
        self.last_sample_at = Some(now);

        self.refresh_wallpaper_cache();

        let target_rgb = if self.grid.len() == GRID_SIZE * GRID_SIZE {
            let gx = (norm_x.clamp(0.0, 0.999) * GRID_SIZE as f32) as usize;
            let gy = (norm_y.clamp(0.0, 0.999) * GRID_SIZE as f32) as usize;
            self.grid[gy * GRID_SIZE + gx]
        } else {
            self.fallback_color
        };

        let target_lum = (0.2126 * target_rgb[0] + 0.7152 * target_rgb[1] + 0.0722 * target_rgb[2])
            .clamp(0.0, 1.0);
        let smoothed = match self.current {
            Some(prev) => {
                let t = 0.25_f32;
                let color = [
                    prev.color[0] + (target_rgb[0] - prev.color[0]) * t,
                    prev.color[1] + (target_rgb[1] - prev.color[1]) * t,
                    prev.color[2] + (target_rgb[2] - prev.color[2]) * t,
                ];
                let luminance = prev.luminance + (target_lum - prev.luminance) * t;
                BackdropSample { color, luminance }
            }
            None => BackdropSample {
                color: target_rgb,
                luminance: target_lum,
            },
        };
        self.current = Some(smoothed);
        self.current
    }

    fn refresh_wallpaper_cache(&mut self) {
        let Some((wallpaper_path, solid_color)) = detect_plasma_wallpaper() else {
            return;
        };
        if let Some(color) = solid_color {
            self.fallback_color = color;
        }
        let Some(path) = wallpaper_path else {
            return;
        };
        let mtime = fs::metadata(&path).and_then(|m| m.modified()).ok();
        if self.cached_path.as_ref() == Some(&path)
            && self.cached_mtime == mtime
            && !self.grid.is_empty()
        {
            return;
        }
        if let Some(grid) = downsample_image(&path) {
            self.grid = grid;
            self.cached_path = Some(path);
            self.cached_mtime = mtime;
        }
    }
}

fn detect_plasma_wallpaper() -> Option<(Option<PathBuf>, Option<[f32; 3]>)> {
    let home = std::env::var_os("HOME")?;
    let config = PathBuf::from(home).join(".config/plasma-org.kde.plasma.desktop-appletsrc");
    let text = fs::read_to_string(config).ok()?;
    let mut image_path: Option<PathBuf> = None;
    let mut solid_color: Option<[f32; 3]> = None;

    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(val) = trimmed.strip_prefix("Image=") {
            let clean = val.strip_prefix("file://").unwrap_or(val).trim();
            if !clean.is_empty() {
                let p = PathBuf::from(clean);
                if p.is_file() {
                    image_path = Some(p);
                } else if p.is_dir() {
                    // Plasma wallpaper package directory: look for contents/images/
                    let contents = p.join("contents/images");
                    if let Ok(entries) = fs::read_dir(&contents) {
                        for entry in entries.flatten() {
                            if entry.path().is_file() {
                                image_path = Some(entry.path());
                                break;
                            }
                        }
                    }
                }
            }
        } else if let Some(val) = trimmed.strip_prefix("Color=") {
            let parts: Vec<f32> = val
                .split(',')
                .filter_map(|s| s.trim().parse::<f32>().ok())
                .collect();
            if parts.len() >= 3 {
                solid_color = Some([
                    (parts[0] / 255.0).clamp(0.0, 1.0),
                    (parts[1] / 255.0).clamp(0.0, 1.0),
                    (parts[2] / 255.0).clamp(0.0, 1.0),
                ]);
            }
        }
    }
    Some((image_path, solid_color))
}

fn downsample_image(path: &Path) -> Option<Vec<[f32; 3]>> {
    let img = image::open(path).ok()?.to_rgb8();
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let mut grid = Vec::with_capacity(GRID_SIZE * GRID_SIZE);
    for gy in 0..GRID_SIZE {
        let y0 = (gy as u32 * h) / GRID_SIZE as u32;
        let y1 = (((gy + 1) as u32 * h) / GRID_SIZE as u32)
            .max(y0 + 1)
            .min(h);
        for gx in 0..GRID_SIZE {
            let x0 = (gx as u32 * w) / GRID_SIZE as u32;
            let x1 = (((gx + 1) as u32 * w) / GRID_SIZE as u32)
                .max(x0 + 1)
                .min(w);
            let mut sum = [0.0_f32; 3];
            let mut count = 0.0_f32;
            for y in (y0..y1).step_by(4) {
                for x in (x0..x1).step_by(4) {
                    let p = img.get_pixel(x, y).0;
                    sum[0] += p[0] as f32 / 255.0;
                    sum[1] += p[1] as f32 / 255.0;
                    sum[2] += p[2] as f32 / 255.0;
                    count += 1.0;
                }
            }
            if count > 0.0 {
                grid.push([sum[0] / count, sum[1] / count, sum[2] / count]);
            } else {
                grid.push([0.72, 0.76, 0.84]);
            }
        }
    }
    Some(grid)
}
