//! Where a legend's names go: in rows above or below the drawing, or in a column at its right;
//! as wide as each name (wrapping to another row when the room runs out) or in a set number of
//! columns of one width; the block at the start, the middle or the end of its side.

use crate::{Across, Dock, Rect};

/// Each entry's place (none where there is no more room) and the room the legend takes: its
/// height above or below the drawing, or its width at the right.
pub(crate) struct Laid {
    pub places: Vec<Option<Rect>>,
    pub room: f32,
}

/// `widths`: each entry's width, its mark and words; `area`: the room for it (the chart inside its
/// padding, from the top the drawing starts at); `columns` 0: as wide as each one.
pub(crate) fn lay(widths: &[f32], area: Rect, dock: Dock, align: Across, columns: usize, scale: f32) -> Laid {
    let px = |v: f32| (v * scale).round();
    let (row_h, gap_x, gap_y) = (px(18.0), px(18.0), px(4.0));
    let n = widths.len();
    let mut places = vec![None; n];
    if n == 0 || area.right <= area.left {
        return Laid { places, room: 0.0 };
    }
    let room_w = area.right - area.left;
    let shift = |free: f32| match align {
        Across::Left => 0.0,
        Across::Center => (free / 2.0).max(0.0).floor(),
        Across::Right => free.max(0.0),
    };
    match dock {
        Dock::Top | Dock::Bottom => {
            // rows: (first entry, entries, width)
            let mut rows: Vec<(usize, usize, f32)> = Vec::new();
            if columns > 0 {
                let cell = widths.iter().fold(0.0f32, |a, w| a.max(*w)).min(room_w);
                let cols = columns.min(((room_w + gap_x) / (cell + gap_x)).floor().max(1.0) as usize).max(1);
                for start in (0..n).step_by(cols) {
                    let m = cols.min(n - start);
                    rows.push((start, m, m as f32 * (cell + gap_x) - gap_x));
                }
                // at most a third of the chart's height in names
                let most = (((area.bottom - area.top) / 3.0 + gap_y) / (row_h + gap_y)).floor().max(1.0) as usize;
                rows.truncate(most);
                let block = rows.iter().map(|r| r.2).fold(0.0f32, f32::max);
                let room = rows.len() as f32 * (row_h + gap_y) - gap_y + px(8.0);
                let y0 = if dock == Dock::Top { area.top } else { area.bottom - room + px(8.0) };
                for (ri, &(start, m, _)) in rows.iter().enumerate() {
                    for j in 0..m {
                        let x = area.left + shift(room_w - block) + j as f32 * (cell + gap_x);
                        let y = y0 + ri as f32 * (row_h + gap_y);
                        places[start + j] = Some(Rect::new(x, y, x + cell.min(widths[start + j]), y + row_h));
                    }
                }
                return Laid { places, room };
            }
            let (mut start, mut w) = (0usize, 0.0f32);
            for (i, wi) in widths.iter().enumerate() {
                let wi = wi.min(room_w);
                let next = if i == start { wi } else { w + gap_x + wi };
                if i > start && next > room_w {
                    rows.push((start, i - start, w));
                    start = i;
                    w = wi;
                } else {
                    w = next;
                }
            }
            rows.push((start, n - start, w));
            let most = (((area.bottom - area.top) / 3.0 + gap_y) / (row_h + gap_y)).floor().max(1.0) as usize;
            rows.truncate(most);
            let room = rows.len() as f32 * (row_h + gap_y) - gap_y + px(8.0);
            let y0 = if dock == Dock::Top { area.top } else { area.bottom - room + px(8.0) };
            for (ri, &(start, m, w)) in rows.iter().enumerate() {
                let mut x = area.left + shift(room_w - w);
                let y = y0 + ri as f32 * (row_h + gap_y);
                for (j, wi) in widths[start..start + m].iter().enumerate() {
                    let wi = wi.min(room_w);
                    places[start + j] = Some(Rect::new(x, y, x + wi, y + row_h));
                    x += wi + gap_x;
                }
            }
            Laid { places, room }
        }
        Dock::Right => {
            let line = px(20.0);
            let cols = columns.max(1);
            let cell = widths.iter().fold(0.0f32, |a, w| a.max(*w));
            // no more than a third of the chart's width
            let cell = cell.min(((room_w / 3.0) - (cols - 1) as f32 * px(12.0)) / cols as f32).max(px(20.0));
            let block_w = cols as f32 * cell + (cols - 1) as f32 * px(12.0);
            let fits = (((area.bottom - area.top) - px(4.0)) / line).floor().max(1.0) as usize;
            let rows = n.div_ceil(cols).min(fits);
            let block_h = rows as f32 * line;
            let free = area.bottom - area.top - px(4.0) - block_h;
            // the block down the side: at its top, its middle or its end
            let y0 = area.top + px(4.0) + shift(free);
            let x0 = area.right - block_w;
            for (i, place) in places.iter_mut().enumerate() {
                let (row, col) = (i / cols, i % cols);
                if row >= rows {
                    break;
                }
                let x = x0 + col as f32 * (cell + px(12.0));
                let y = y0 + row as f32 * line;
                *place = Some(Rect::new(x, y, x + cell, y + px(18.0)));
            }
            Laid { places, room: block_w + px(4.0) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area() -> Rect {
        Rect::new(12.0, 40.0, 412.0, 300.0)
    }

    #[test]
    fn names_wrap_to_another_row_and_stand_where_they_are_told() {
        let w = vec![100.0; 6];
        let l = lay(&w, area(), Dock::Top, Across::Left, 0, 1.0);
        assert!(l.places.iter().all(|p| p.is_some()), "none dropped: they wrap");
        let rows: std::collections::BTreeSet<i32> = l.places.iter().map(|p| p.unwrap().top as i32).collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(l.places[0].unwrap().left, 12.0);
        let c = lay(&[100.0, 100.0], area(), Dock::Top, Across::Center, 0, 1.0);
        let (a, b) = (c.places[0].unwrap(), c.places[1].unwrap());
        assert!(((a.left - 12.0) - (412.0 - b.right)).abs() <= 1.0, "in the middle: {a:?} {b:?}");
        let e = lay(&[100.0], area(), Dock::Bottom, Across::Right, 0, 1.0);
        let r = e.places[0].unwrap();
        assert_eq!(r.right, 412.0);
        assert!(r.bottom <= 300.0 && r.bottom > 270.0, "{r:?}");
    }

    #[test]
    fn columns_line_up_and_the_right_side_has_as_many_as_asked() {
        let w = [60.0, 120.0, 80.0, 90.0, 70.0];
        let l = lay(&w, area(), Dock::Top, Across::Left, 2, 1.0);
        let p: Vec<Rect> = l.places.iter().map(|p| p.unwrap()).collect();
        assert_eq!(p[0].left, p[2].left, "one width for every column");
        assert_eq!(p[1].left, p[3].left);
        assert_eq!(p[0].top, p[1].top);
        assert!(p[2].top > p[0].top);
        let r = lay(&w, area(), Dock::Right, Across::Center, 2, 1.0);
        let q: Vec<Rect> = r.places.iter().map(|p| p.unwrap()).collect();
        assert_eq!(q[0].top, q[1].top);
        assert!(q[1].left > q[0].left);
        assert!(q[0].top > 50.0, "down to the middle: {:?}", q[0]);
        assert!(r.room > 0.0 && r.room <= 400.0 / 3.0 + 4.0);
    }

    #[test]
    fn thousands_of_names_take_no_more_than_their_room() {
        let w = vec![80.0; 5000];
        let l = lay(&w, area(), Dock::Top, Across::Left, 0, 1.0);
        assert!(l.room <= (300.0 - 40.0) / 3.0 + 9.0, "{}", l.room);
        let r = lay(&w, area(), Dock::Right, Across::Left, 0, 1.0);
        assert!(r.places.iter().flatten().all(|p| p.bottom <= 300.0));
    }
}
