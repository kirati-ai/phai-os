//! The pointer on Wayland, apart from the window's loop so it is tested on every system: the wheel and the
//! touchpad as this crate counts them, and the pointer's shapes by cursor-shape-v1's numbers.

use phai_surface::Cursor;

/// A notch of a wheel, in the pixels a program is given.
const NOTCH: f32 = 48.0;

/// What a pointer scrolled since the last `wl_pointer.frame`: several events say one turn.
///
/// What if:
/// - a wheel: `axis_value120` (120 a notch, less on a fine wheel) or `axis_discrete` (whole notches) say how far, and
///   `axis` says it again in the compositor's own measure (15 a notch at phai-display, as libinput; others 10): the
///   notches are believed first, the measure (as 15) when there is nothing else;
/// - a touchpad (`axis_source` finger) or a stick: `axis` is pixels, given as they are;
/// - a turn less than a notch: kept (24 of 120 is 9.6 pixels), nothing rounded away;
/// - `axis_stop` alone, an empty frame, a frame of a button: nothing scrolled;
/// - a number that is no number, or huge: at most a hundred notches a frame.
#[derive(Debug, Default)]
pub struct Axes {
    source: Option<u32>,
    pixels: [f32; 2],
    notches: [Option<f32>; 2],
}

impl Axes {
    /// One event of the pointer's (`axis`, `axis_source`, `axis_value120`, `axis_discrete`): its name and arguments.
    pub fn said(&mut self, name: &str, first: u32, second: f32) {
        // wl_pointer.axis: vertical 0, horizontal 1
        let i = if name == "axis_source" { 0 } else { first as usize };
        if i > 1 || !second.is_finite() {
            return;
        }
        match name {
            "axis_source" => self.source = Some(first),
            "axis" => self.pixels[i] += second,
            "axis_value120" => *self.notches[i].get_or_insert(0.0) += second / 120.0,
            "axis_discrete" => *self.notches[i].get_or_insert(0.0) += second,
            _ => {}
        }
    }

    #[cfg(unix)]
    pub fn event(&mut self, e: &super::wl::Event) {
        let (first, second) = match e.name {
            "axis" => (e.uint(1), e.fixed(2) as f32),
            _ => (e.uint(0), e.int(1) as f32),
        };
        self.said(e.name, first, second);
    }

    /// The frame is whole: how far across and down, in a program's pixels; None when nothing scrolled.
    pub fn take(&mut self) -> Option<(f32, f32)> {
        let a = std::mem::take(self);
        // wl_pointer.axis_source: wheel 0, finger 1, continuous 2, wheel_tilt 3
        let smooth = matches!(a.source, Some(1 | 2));
        let of = |i: usize| {
            let v = match a.notches[i] {
                Some(n) if !smooth => n * NOTCH,
                _ if smooth => a.pixels[i],
                _ => a.pixels[i] * NOTCH / 15.0,
            };
            v.clamp(-100.0 * NOTCH, 100.0 * NOTCH)
        };
        let (dx, dy) = (of(1), of(0));
        (dx != 0.0 || dy != 0.0).then_some((dx, dy))
    }
}

/// `wp_cursor_shape_device_v1.shape` of a shape; None: no pointer shown.
pub fn shape(c: Cursor) -> Option<u32> {
    use Cursor::*;
    const SHAPES: [Cursor; 34] = [
        Default, ContextMenu, Help, Pointer, Progress, Wait, Cell, Crosshair, Text, VerticalText, Alias, Copy, Move, NoDrop, NotAllowed, Grab, Grabbing, EResize, NResize, NeResize, NwResize,
        SResize, SeResize, SwResize, WResize, EwResize, NsResize, NeswResize, NwseResize, ColResize, RowResize, AllScroll, ZoomIn, ZoomOut,
    ];
    SHAPES.iter().position(|s| *s == c).map(|i| i as u32 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(events: &[(&str, u32, f32)]) -> Option<(f32, f32)> {
        let mut a = Axes::default();
        for e in events {
            a.said(e.0, e.1, e.2);
        }
        a.take()
    }

    /// A display gives 15 to a notch (phai-display, as libinput does), a program is given 48. Told 15 as it
    /// came, a notch was a third of one (a computer far away scrolled by a third; 2026-12-19).
    #[test]
    fn a_notch_is_a_notch_whoever_says_it() {
        let notch = Some((0.0, 48.0));
        assert_eq!(frame(&[("axis_source", 0, 0.0), ("axis_value120", 0, 120.0), ("axis", 0, 15.0)]), notch);
        assert_eq!(frame(&[("axis_source", 0, 0.0), ("axis_discrete", 0, 1.0), ("axis", 0, 10.0)]), notch, "another measure of its own");
        assert_eq!(frame(&[("axis", 0, 15.0)]), notch, "an old compositor");
        assert_eq!(frame(&[("axis_value120", 0, -24.0), ("axis", 0, -3.0)]), Some((0.0, -9.6)), "a fifth of a notch");
        assert_eq!(frame(&[("axis_value120", 1, 240.0)]), Some((96.0, 0.0)));
    }

    #[test]
    fn a_touchpad_is_pixels_and_nothing_is_nothing() {
        assert_eq!(frame(&[("axis_source", 1, 0.0), ("axis", 0, 7.5), ("axis", 1, -2.0)]), Some((-2.0, 7.5)));
        assert_eq!(frame(&[("axis_source", 1, 0.0), ("axis_stop", 0, 0.0)]), None);
        assert_eq!(frame(&[]), None);
        assert_eq!(frame(&[("axis", 7, 15.0), ("axis", 0, f32::NAN)]), None);
        assert_eq!(frame(&[("axis_value120", 0, 1e30)]), Some((0.0, 4800.0)));
        let mut a = Axes::default();
        a.said("axis", 0, 15.0);
        a.take();
        assert_eq!(a.take(), None, "taken once");
    }

    #[test]
    fn every_shape_has_its_number() {
        assert_eq!((shape(Cursor::Default), shape(Cursor::Text), shape(Cursor::EwResize), shape(Cursor::ZoomOut)), (Some(1), Some(9), Some(26), Some(34)));
        let known: std::collections::HashSet<_> = Cursor::ALL.iter().filter_map(|c| shape(*c)).collect();
        assert_eq!((known.len(), shape(Cursor::None)), (34, None));
    }
}
