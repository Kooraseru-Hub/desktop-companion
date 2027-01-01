//! Projects the avatar's alpha into surface-local Wayland input rectangles.

use image::RgbaImage;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub(super) fn clipped(
        [left, top, right, bottom]: [f32; 4],
        surface: (u32, u32),
    ) -> Option<Self> {
        let x = (left.round() as i32).clamp(0, surface.0 as i32);
        let y = (top.round() as i32).clamp(0, surface.1 as i32);
        let width = (right.round() as i32).clamp(0, surface.0 as i32) - x;
        let height = (bottom.round() as i32).clamp(0, surface.1 as i32) - y;
        (width > 0 && height > 0).then_some(Self {
            x,
            y,
            width,
            height,
        })
    }

    pub(super) fn contains(self, (x, y): (f64, f64)) -> bool {
        (f64::from(self.x)..f64::from(self.x + self.width)).contains(&x)
            && (f64::from(self.y)..f64::from(self.y + self.height)).contains(&y)
    }
}

#[derive(Default)]
pub(super) struct Silhouette {
    size: (u32, u32),
    runs: Vec<Rect>,
}

impl Silhouette {
    pub(super) fn from_image(image: &RgbaImage) -> Self {
        const MIN_ALPHA: u8 = 51;
        let mut runs = Vec::<Rect>::new();
        let mut previous = BTreeMap::new();
        for (y, row) in image.rows().enumerate() {
            let intervals = row.enumerate().map(|(x, pixel)| (x, pixel[3] >= MIN_ALPHA));
            let mut active = BTreeMap::new();
            let mut start = None;
            for (x, opaque) in intervals.chain([(image.width() as usize, false)]) {
                if opaque {
                    start.get_or_insert(x);
                } else if let Some(left) = start.take() {
                    let index = previous.get(&(left, x)).copied().unwrap_or_else(|| {
                        let index = runs.len();
                        runs.push(Rect {
                            x: left as i32,
                            y: y as i32,
                            width: (x - left) as i32,
                            height: 0,
                        });
                        index
                    });
                    runs[index].height += 1;
                    active.insert((left, x), index);
                }
            }
            previous = active;
        }
        Self {
            size: image.dimensions(),
            runs,
        }
    }

    pub(super) fn contains_normalized(&self, nx: f32, ny: f32) -> bool {
        if self.size.0 == 0 || self.size.1 == 0 {
            return false;
        }
        let px = nx.clamp(0.0, 1.0) * self.size.0 as f32;
        let py = ny.clamp(0.0, 1.0) * self.size.1 as f32;
        self.runs
            .iter()
            .any(|rect| rect.contains((f64::from(px), f64::from(py))))
    }

    pub(super) fn project(
        &self,
        (x, y): (f32, f32),
        (width, height): (f32, f32),
        surface: (u32, u32),
    ) -> Vec<Rect> {
        self.runs
            .iter()
            .filter_map(|rect| {
                let sx = width / self.size.0 as f32;
                let sy = height / self.size.1 as f32;
                Rect::clipped(
                    [
                        x + rect.x as f32 * sx,
                        y + rect.y as f32 * sy,
                        x + (rect.x + rect.width) as f32 * sx,
                        y + (rect.y + rect.height) as f32 * sy,
                    ],
                    surface,
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn silhouette_merges_runs_and_preserves_holes_after_scaling_and_clipping() {
        let image = RgbaImage::from_fn(3, 2, |x, _| Rgba([0, 0, 0, if x == 1 { 50 } else { 255 }]));
        let rects = Silhouette::from_image(&image).project((-2.0, 2.0), (12.0, 6.0), (9, 6));
        assert_eq!(
            rects,
            [
                Rect {
                    x: 0,
                    y: 2,
                    width: 2,
                    height: 4
                },
                Rect {
                    x: 6,
                    y: 2,
                    width: 3,
                    height: 4
                },
            ]
        );
        assert!(rects[0].contains((1.0, 2.0)));
        assert!(!rects.iter().any(|rect| rect.contains((4.0, 3.0))));
        assert!(!rects.iter().any(|rect| rect.contains((7.0, 6.0))));
    }

    #[test]
    fn missing_or_fully_transparent_mask_accepts_no_clicks() {
        let transparent = Silhouette::from_image(&RgbaImage::new(3, 2));
        for mask in [Silhouette::default(), transparent] {
            assert!(
                mask.project((0.0, 0.0), (15.0, 10.0), (100, 100))
                    .is_empty()
            );
        }
    }
}
