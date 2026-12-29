//! Charts of many points as pictures. Thousands of points take longer to paint one by one than a frame lasts, so they are
//! drawn once, at the screen's own pixels, and the picture is painted until the chart, its size or its colours change.
use std::{cell::{Cell, RefCell}, sync::{Arc, Weak}};

use gpui::{Bounds, RenderImage, Window, point, px, size};
use lenz_content::image::Pixels;
use lenz_gpui::image::Uploads;
use sql_core::chart::Plot;

/// From this many points on, a chart's are a picture.
pub(crate) const MANY: usize = 500;

/// One chart's points where they were painted last.
struct Kept {
    /// Weak: a chart that goes takes its picture along. While this is here its address is no other's.
    plot: Weak<Plot>,
    size: (u32, u32),
    radius: f32,
    colors: Vec<u32>,
    image: Arc<RenderImage>,
    /// Painted in this frame.
    seen: Cell<bool>,
}

/// The pictures in the window.
#[derive(Default)]
pub(crate) struct Dots { kept: RefCell<Vec<Kept>>, uploads: RefCell<Uploads> }

impl Dots {
    /// Before a frame.
    pub(crate) fn begin(&self) { for k in self.kept.borrow().iter() { k.seen.set(false); } }

    /// After it: a picture it did not paint leaves memory and GPUI's atlas.
    pub(crate) fn end(&self, window: &mut Window) {
        let mut kept = self.kept.borrow_mut();
        kept.retain(|k| k.seen.get());
        self.uploads.borrow_mut().keep(kept.iter().map(|k| k.image.clone()).collect(), window);
    }

    #[cfg(test)]
    pub(crate) fn images(&self) -> Vec<Weak<RenderImage>> { self.kept.borrow().iter().map(|k| Arc::downgrade(&k.image)).collect() }

    /// Paints `plot`'s points at `at` from its left and top, in the room it has there, each series in its colour.
    pub(crate) fn paint(&self, window: &mut Window, plot: &Arc<Plot>, ((left, top), room): ((f32, f32), (f32, f32)), at: impl Fn(&(f64, f64)) -> (f32, f32), radius: f32, colors: Vec<u32>) {
        let scale = window.scale_factor();
        // A point on the plot's edge is whole, and the picture starts on a pixel of the screen, so nothing blurs it.
        let pad = (radius * scale).ceil() + 1.0;
        let radius = radius * scale;
        let wide = |v: f32| ((v * scale).ceil() + 2.0 * pad).clamp(1.0, 16_384.0) as u32;
        let across = (wide(room.0), wide(room.1));
        let mut kept = self.kept.borrow_mut();
        let found = kept.iter().position(|k| std::ptr::eq(k.plot.as_ptr(), Arc::as_ptr(plot)) && k.size == across && k.radius == radius && k.colors == colors);
        let n = found.unwrap_or_else(|| {
            let points = plot.series.iter().zip(&colors).flat_map(|(s, &c)| s.points.iter().map(move |p| (p, c)))
                .map(|(p, c)| { let (x, y) = at(p); (x * scale + pad, y * scale + pad, c) });
            let image = lenz_gpui::image::texture(drawn(across, radius, colors.first().copied().unwrap_or(0), points));
            kept.push(Kept { plot: Arc::downgrade(plot), size: across, radius, colors, image, seen: Cell::new(true) });
            kept.len() - 1
        });
        let k = &kept[n];
        k.seen.set(true);
        let origin = point(px(((left * scale).round() - pad) / scale), px(((top * scale).round() - pad) / scale));
        let bounds = Bounds { origin, size: size(px(across.0 as f32 / scale), px(across.1 as f32 / scale)) };
        let _ = window.paint_image(bounds, bounds, Default::default(), k.image.clone(), 0, false);
    }
}

/// Discs of `radius` at `points`, a later one over an earlier, on nothing. `base` colours what stays clear, which a
/// blurred edge would else darken.
fn drawn((w, h): (u32, u32), radius: f32, base: u32, points: impl Iterator<Item = (f32, f32, u32)>) -> Pixels {
    let rgb = |c: u32| [(c >> 16) as u8, (c >> 8) as u8, c as u8];
    let [r, g, b] = rgb(base);
    let mut pixels = Pixels::from_pixel(w, h, [r, g, b, 0].into());
    let reach = radius + 0.5;
    let inner = (radius - 0.5).max(0.0).powi(2);
    for (x, y, c) in points {
        if !x.is_finite() || !y.is_finite() { continue; }
        let c = rgb(c);
        let (from, to) = (((y - reach).floor().max(0.0)) as u32, ((y + reach).ceil().max(0.0) as u32).min(h));
        let (first, last) = (((x - reach).floor().max(0.0)) as u32, ((x + reach).ceil().max(0.0) as u32).min(w));
        if first >= last { continue; }
        for row in from..to {
            let dy = row as f32 + 0.5 - y;
            let line = (row as usize * w as usize + first as usize) * 4..(row as usize * w as usize + last as usize) * 4;
            let Some(line) = pixels.get_mut(line) else { continue };
            for (p, column) in line.as_chunks_mut::<4>().0.iter_mut().zip(first..) {
                // Under many points most of a pixel is there already.
                if p[3] == 255 && p[..3] == c { continue; }
                let dx = column as f32 + 0.5 - x;
                let far = dx * dx + dy * dy;
                if far >= reach * reach { continue; }
                if far <= inner { p[..3].copy_from_slice(&c); p[3] = 255; continue; }
                let cover = (reach - far.sqrt()).min(1.0);
                let under = f32::from(p[3]) / 255.0;
                let all = cover + under * (1.0 - cover);
                for (was, over) in p.iter_mut().zip(c) { *was = ((f32::from(over) * cover + f32::from(*was) * under * (1.0 - cover)) / all + 0.5) as u8; }
                p[3] = (all * 255.0 + 0.5) as u8;
            }
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discs_are_round_and_the_later_lies_over_the_earlier() {
        let p = drawn((20, 12), 4.0, 0x112233, [(6.0, 6.0, 0xFF0000), (10.0, 6.0, 0x0000FF)].into_iter());
        assert_eq!(p.get_pixel(8, 6).0, [0, 0, 255, 255], "in both: the later");
        assert_eq!(p.get_pixel(3, 6).0, [255, 0, 0, 255]);
        assert_eq!(p.get_pixel(12, 6).0, [0, 0, 255, 255]);
        assert_eq!(p.get_pixel(18, 1).0, [0x11, 0x22, 0x33, 0], "clear, in the first colour");
        assert!(p.get_pixel(3, 2).0[3] < 255, "a corner is not filled");
    }

    #[test]
    fn a_disc_outside_is_cut_and_one_that_is_nowhere_left_out() {
        let p = drawn((8, 8), 3.0, 0, [(-1.0, 4.0, 0xFFFFFF), (400.0, 4.0, 0xFFFFFF), (f32::NAN, 4.0, 0xFFFFFF)].into_iter());
        assert_eq!(p.get_pixel(0, 4).0[3], 255);
        assert_eq!(p.get_pixel(7, 4).0[3], 0);
    }
}
