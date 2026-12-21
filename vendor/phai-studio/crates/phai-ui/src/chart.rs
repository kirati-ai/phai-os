//! A chart on a window, as WinForms' Chart control: columns, bars, lines, areas, a pie, a doughnut
//! or candlesticks, drawn with Windows' GDI+ so lines and circles are smooth. Its data is a table:
//! the first row names the columns - what the categories are, then each series - and each row
//! after it is a category and its values (`Month, Sales, Cost` / `Jan, 120, 80`). Candlesticks
//! take `Day, Open, High, Low, Close`. Points can be added while the program runs ([`add_point`]),
//! the oldest dropped past [`set_max_points`] - prices as they come in.
//!
//! How a chart is laid out and drawn is phai-chart's, the same for the web's `<canvas>`: here
//! is its surface on Windows (GDI+ shapes, GDI words) and its window.
//!
//! The mouse over it shows the values there: a line down the chart and a box with each series.
//! At run time a drag across it zooms in (the wheel too), the middle button or Ctrl with a drag
//! moves along, a double-click shows all again, a click on a name in the legend hides or shows its
//! series, and a right-click opens its menu: copy the picture or the data, save as PNG, SVG or
//! CSV, print, show all. Code does the same: [`zoom_to`], [`reset_zoom`], [`export_png`],
//! [`export_svg`], [`export_csv`], [`copy`], [`print`]. Every setting is [`set`] by its `.phf`
//! name, each series' own by [`set_series`].

use std::path::Path;
use std::sync::OnceLock;

use crate::events;
use phai_chart::{Across, Down, Rect, Rgba, Surface};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{self, HDC, HFONT};
use windows::Win32::Graphics::GdiPlus as gp;
use windows::Win32::UI::Input::KeyboardAndMouse as km;
use windows::Win32::UI::WindowsAndMessaging as wm;

use crate::text::t;
use crate::theme::{self, Color};
use crate::win;

pub use phai_chart::{nice_step, show_number, Data, Type};
/// The settings a series has of its own ([`set_series`]), each with what it takes.
pub use phai_chart::style::STYLE_NAMES as SERIES_NAMES;
/// The chart's settings [`set`] knows, and each axis' after its letter (`x_`, `y_`, `y2_`).
pub use phai_chart::{AXIS_NAMES, NAMES};

struct Chart {
    chart: phai_chart::Chart,
    font: HFONT,
    bold: HFONT,
    tracking: bool,
    /// Drawn on the screen once: a table given after this grows in.
    painted: bool,
    /// When its growing in began; none while it stands still.
    growing: Option<std::time::Instant>,
    /// It never grows in: in the designer, which builds it again at every change.
    still: bool,
    /// Pixels it has grown down by under the mouse (`hover_grow`), and the height that made it.
    grown: i32,
    grown_to: i32,
    /// The fingers' distance at the last step of a pinch; 0 when none goes on.
    pinch: f32,
    /// A finger's pan of a zoomed chart goes on (pressed as a middle-button drag).
    panning: bool,
}

/// A step of a gesture of fingers on a chart, at (x, y) in its own pixels (Windows' WM_GESTURE).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Touch {
    /// Two fingers: the first step, the next ones, with the distance between them.
    PinchBegin(f32, f32, f32),
    Pinch(f32, f32, f32),
    /// One finger dragged: begins, moves, ends.
    PanBegin(f32, f32),
    Pan(f32, f32),
    PanEnd(f32, f32),
}

/// A gesture's step on chart `h`; true when the chart took it (else Windows does its own: the
/// form scrolls under a finger when the chart is not zoomed in). What if: a pinch's distance is
/// 0 (one finger lifted) - the step is skipped; a pan begins on a chart shown whole - left to
/// Windows, so the page under it still scrolls; fingers move fast - the steps add as the wheel's.
fn touch(h: HWND, t: Touch) -> bool {
    let Some(c) = state(h) else { return false };
    match t {
        Touch::PinchBegin(_, _, d) => {
            c.pinch = d;
            c.chart.zoom != phai_chart::Zoom::None
        }
        Touch::Pinch(x, y, d) => {
            if c.pinch <= 0.0 || d <= 0.0 {
                c.pinch = d;
                return c.chart.zoom != phai_chart::Zoom::None;
            }
            // as the wheel: a step is 0.8 of the view, so the steps are how far the fingers spread in 1/0.8s
            let steps = (d / c.pinch).ln() / (1.0f32 / 0.8).ln();
            c.pinch = d;
            let mut used = false;
            with(h, |c| {
                used = c.wheel(x, y, steps);
                used
            });
            used
        }
        Touch::PanBegin(x, y) => {
            if !c.chart.zoomed() {
                return false;
            }
            c.panning = true;
            with(h, |c| c.press(x, y, true));
            true
        }
        Touch::Pan(x, y) => {
            if !c.panning {
                return false;
            }
            with(h, |c| c.hover(x, y));
            true
        }
        Touch::PanEnd(x, y) => {
            if !std::mem::take(&mut c.panning) {
                return false;
            }
            with(h, |c| c.release(x, y));
            true
        }
    }
}

/// WM_GESTURE on a chart: a pinch zooms about the fingers, a finger drags a zoomed chart along.
fn gesture(h: HWND, w: WPARAM, l: LPARAM) -> LRESULT {
    use windows::Win32::UI::Input::Touch::{CloseGestureInfoHandle, GetGestureInfo, GESTUREINFO, HGESTUREINFO};
    const GID_ZOOM: u32 = 3;
    const GID_PAN: u32 = 4;
    const GF_BEGIN: u32 = 1;
    const GF_END: u32 = 4;
    let handle = HGESTUREINFO(l.0 as *mut _);
    let mut g = GESTUREINFO { cbSize: std::mem::size_of::<GESTUREINFO>() as u32, ..Default::default() };
    if unsafe { GetGestureInfo(handle, &mut g) }.is_err() {
        return win::def(h, wm::WM_GESTURE, w, l);
    }
    let mut pt = windows::Win32::Foundation::POINT { x: g.ptsLocation.x as i32, y: g.ptsLocation.y as i32 };
    unsafe {
        let _ = Gdi::ScreenToClient(h, &mut pt);
    }
    let (x, y) = (pt.x as f32, pt.y as f32);
    let step = match (g.dwID, g.dwFlags) {
        (GID_ZOOM, f) if f & GF_BEGIN != 0 => Some(Touch::PinchBegin(x, y, g.ullArguments as f32)),
        (GID_ZOOM, _) => Some(Touch::Pinch(x, y, g.ullArguments as f32)),
        (GID_PAN, f) if f & GF_BEGIN != 0 => Some(Touch::PanBegin(x, y)),
        (GID_PAN, f) if f & GF_END != 0 => Some(Touch::PanEnd(x, y)),
        (GID_PAN, _) => Some(Touch::Pan(x, y)),
        _ => None,
    };
    if step.is_some_and(|s| touch(h, s)) {
        unsafe {
            let _ = CloseGestureInfoHandle(handle);
        }
        LRESULT(0)
    } else {
        // Windows' own: it closes the handle
        win::def(h, wm::WM_GESTURE, w, l)
    }
}

/// Grown down by `hover_grow` while the mouse is over it, over its neighbours (raised to the top),
/// and back. What if: the window's layout set its size meanwhile (the window resized) - the
/// height is then the layout's and is left as it is; the mouse leaves mid-drag - it stays open
/// till the button is let go; the designer - never (it is still).
fn grow(h: HWND, open: bool) {
    let Some(c) = state(h) else { return };
    let want = if open && !c.still { (c.chart.hover_grow * win::dpi(h) as f32 / 96.0).round() as i32 } else { 0 };
    let mut r = RECT::default();
    unsafe {
        let _ = wm::GetWindowRect(h, &mut r);
    }
    let now_h = r.bottom - r.top;
    let base = if c.grown > 0 && now_h == c.grown_to { now_h - c.grown } else { now_h };
    if base + want == now_h {
        c.grown = want;
        c.grown_to = now_h;
        return;
    }
    c.grown = want;
    c.grown_to = base + want;
    let flags = wm::SWP_NOMOVE | wm::SWP_NOACTIVATE | if want > 0 { wm::SET_WINDOW_POS_FLAGS(0) } else { wm::SWP_NOZORDER };
    unsafe {
        let _ = wm::SetWindowPos(h, Some(wm::HWND_TOP), 0, 0, r.right - r.left, base + want, flags);
    }
}

/// Whether the mouse is over it now.
fn mouse_in(h: HWND) -> bool {
    let mut p = windows::Win32::Foundation::POINT::default();
    let mut r = RECT::default();
    unsafe {
        let _ = wm::GetCursorPos(&mut p);
        let _ = wm::GetWindowRect(h, &mut r);
    }
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

fn state<'a>(h: HWND) -> Option<&'a mut Chart> {
    unsafe { win::state::<Chart>(h) }
}

fn repaint(h: HWND) {
    unsafe {
        let _ = Gdi::InvalidateRect(Some(h), None, false);
    }
}

/// A chart control, empty until [`set_data`] (or [`set_data_text`]) gives it a table.
pub fn chart(parent: HWND, id: i32, font: HFONT) -> HWND {
    startup();
    let class = win::register_with(win::ClassStyle::DoubleClicks, "PhaiChart", Some(proc_), None);
    let h = unsafe {
        wm::CreateWindowExW(Default::default(), PCWSTR(class.as_ptr()), PCWSTR::null(), wm::WS_CHILD | wm::WS_VISIBLE | wm::WS_CLIPSIBLINGS, 0, 0, 10, 10, Some(parent), Some(wm::HMENU(id as isize as *mut _)), Some(win::instance()), None).unwrap_or_default()
    };
    let bold = win::font(h, 0, true);
    win::set_state(h, Box::new(Chart { chart: phai_chart::Chart::new(), font, bold, tracking: false, painted: false, growing: None, still: false, grown: 0, grown_to: 0, pinch: 0.0, panning: false }));
    // the sheet knows it as `chart` (its .class and #id from the form): `chart { background; color;
    // border-color; accent-color }`
    win::register_kind(h, win::Kind::Chart);
    h
}

/// Whether it ever grows in (true, as made): false keeps it still whatever the theme says - the
/// designer, which builds the chart again at every change.
pub fn set_growing(h: HWND, on: bool) {
    if let Some(c) = state(h) {
        c.still = !on;
        if !on {
            stop_growing(h, c);
        }
    }
}

/// Its marks grow in from nothing over the theme's `transition` for `chart` (`chart { transition:
/// 400ms ease-out }`): as it is first shown with a table, and when a new table or kind is given.
/// Not when it says no transition, when Windows' "Animation effects" are off, nor for a point
/// added ([`add_point`]: the chart moves along as it is). The axes stand still; only the marks grow.
fn grow_in(h: HWND) {
    let Some(c) = state(h) else { return };
    let ms = win::style_of(h, win::Kind::Chart, theme::State::default()).transition.map_or(0, |t| t.0);
    if c.still || ms <= 0 || c.chart.data.labels.is_empty() || !motion_on() {
        stop_growing(h, c);
        return;
    }
    c.chart.grow = 0.0;
    c.growing = Some(std::time::Instant::now());
    unsafe {
        wm::SetTimer(Some(h), GROW_TIMER, 15, None);
    }
}

fn stop_growing(h: HWND, c: &mut Chart) {
    c.chart.grow = 1.0;
    if c.growing.take().is_some() {
        unsafe {
            let _ = wm::KillTimer(Some(h), GROW_TIMER);
        }
    }
}

/// One step of its growing in, on its timer.
fn grow_step(h: HWND) {
    let Some(c) = state(h) else { return };
    let Some(start) = c.growing else {
        unsafe {
            let _ = wm::KillTimer(Some(h), GROW_TIMER);
        }
        return;
    };
    let (ms, easing) = win::style_of(h, win::Kind::Chart, theme::State::default()).transition.unwrap_or((0, theme::Easing::Ease));
    match grown_at(start.elapsed().as_millis(), ms, easing) {
        Some(g) => c.chart.grow = g,
        None => stop_growing(h, c),
    }
    repaint(h);
}

/// How far its marks have grown `elapsed` ms into a transition of `ms` ms, or none once it is over
/// (no transition: over at once). Apart from the clock, so it is tested without waiting.
fn grown_at(elapsed: u128, ms: i32, easing: theme::Easing) -> Option<f32> {
    if ms <= 0 || elapsed >= ms as u128 {
        return None;
    }
    Some(easing.at(elapsed as f32 / ms as f32))
}

const GROW_TIMER: usize = 0x6C52;

/// Whether Windows shows animations (Settings > Accessibility > Visual effects > Animation effects).
fn motion_on() -> bool {
    let mut on = windows::core::BOOL(1);
    unsafe {
        let _ = wm::SystemParametersInfoW(wm::SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as *mut _), Default::default());
    }
    on.as_bool()
}

/// After a new table or kind: it grows in again, once it has been on the screen.
fn grow_again(h: HWND) {
    if state(h).is_some_and(|c| c.painted) {
        grow_in(h);
    }
}

fn change(h: HWND, f: impl FnOnce(&mut phai_chart::Chart)) {
    if let Some(c) = state(h) {
        f(&mut c.chart);
        repaint(h);
    }
}

/// One setting by its `.phf` name and its value as words (`y_min`, `"0"`; `palette`, `"pastel"`;
/// `zoom`, `"xy"`...): the same names on the form, in Studio's Properties, in code and on the web.
/// False for a name it does not know.
pub fn set(h: HWND, name: &str, value: &str) -> bool {
    let mut known = false;
    change(h, |c| known = c.set(name, value));
    if known && matches!(name, "chart_type" | "data") {
        grow_again(h);
    }
    known
}

/// Whether `name` is a setting [`set`] knows.
pub fn knows(name: &str) -> bool {
    phai_chart::Chart::new().set(name, "")
}

/// Series `k`'s own setting (`color`, `width`, `dash`, `marker`, `axis`, `type`, `values`...):
/// see `phai_chart::style::STYLE_NAMES`. False for a name it does not know.
pub fn set_series(h: HWND, k: usize, name: &str, value: &str) -> bool {
    let mut known = false;
    change(h, |c| known = c.set_series(k, name, value));
    known
}

/// What it draws - see [`Type::from_name`] for the names.
pub fn set_type(h: HWND, kind: &str) {
    set(h, "chart_type", kind);
}

/// The words over it; empty for none.
pub fn set_title(h: HWND, title: &str) {
    set(h, "text", title);
}

/// Whether each series' colour and name shows over it (the slices' beside a pie).
pub fn set_legend(h: HWND, on: bool) {
    change(h, |c| c.legend = on);
}

/// Its table, as rows of cells - the first row the headings.
pub fn set_data(h: HWND, rows: &[Vec<String>]) {
    set_data_text(h, &Data::text_of(rows));
}

/// Its table as text: a line a row, commas (or tabs) between the cells, the first line the
/// headings.
pub fn set_data_text(h: HWND, text: &str) {
    change(h, |c| {
        c.data = Data::parse(text);
        c.hot = None;
        // a new table: the part zoomed into may no longer be there
        c.reset_zoom();
    });
    grow_again(h);
}

/// Its table as text (as [`set_data_text`]) with its headings `heads` in place of the text's first
/// line: Studio's code gives them translated, one name at a time (each heading through the program's `t`).
pub fn set_data_heads(h: HWND, heads: &[&str], text: &str) {
    set_data_text(h, &Data::with_heads(text, heads));
}

/// A compass's shaded bearings, as words: `120-200` (more after commas; a range may cross north,
/// `350-10`); empty for none.
pub fn set_sectors(h: HWND, bearings: &str) {
    set(h, "sectors", bearings);
}

/// A wind rose's speed bands' upper edges, as words: `5, 10, 20` (the last band above 20); empty:
/// those.
pub fn set_bins(h: HWND, edges: &str) {
    set(h, "speed_bins", edges);
}

/// A wind rose's calm speed (below it, calm): `1`; empty: 1, `0`: never calm.
pub fn set_calm(h: HWND, speed: &str) {
    set(h, "calm", speed);
}

/// How a helideck's H is turned on a wind sock chart, degrees clockwise.
pub fn set_heading(h: HWND, degrees: &str) {
    set(h, "heading", degrees);
}

/// A wind rose's sectors: 16 or 36 (4 to 72).
pub fn set_directions(h: HWND, n: &str) {
    set(h, "directions", n);
}

/// The value axis' lowest (`YMin`, once `ValueMin`), as words: `0`; empty: from the values.
pub fn set_value_min(h: HWND, v: &str) {
    set(h, "y_min", v);
}

/// The value axis' highest (`YMax`), as words: `360`; empty: from the values.
pub fn set_value_max(h: HWND, v: &str) {
    set(h, "y_max", v);
}

/// The value axis' step between its lines (`YStep`), as words: `90`; empty: as many as fit.
pub fn set_value_step(h: HWND, v: &str) {
    set(h, "y_step", v);
}

/// Values that go round (`Wrap`), as words: `360` for directions - a line crossing north goes off
/// one edge and on at the other; empty: none.
pub fn set_wrap(h: HWND, v: &str) {
    set(h, "wrap", v);
}

/// Each point of a line marked, each series its own shape (`Markers`).
pub fn set_markers(h: HWND, on: bool) {
    change(h, |c| c.markers = on);
}

/// Where the legend is (`LegendDocking`): `top`, `right` or `bottom`.
pub fn set_legend_docking(h: HWND, at: &str) {
    set(h, "legend_docking", at);
}

/// Zoomed into categories `from` to `to` (their places from 0; a scatter chart's X values).
pub fn zoom_to(h: HWND, from: f64, to: f64) {
    change(h, |c| c.zoom_to(from, to));
}

/// The whole shown again.
pub fn reset_zoom(h: HWND) {
    change(h, |c| c.reset_zoom());
}

/// Whether a part is zoomed into.
pub fn zoomed(h: HWND) -> bool {
    state(h).is_some_and(|c| c.chart.zoomed())
}

/// Whether series `k` is shown: a click on its name in the legend hides it.
pub fn series_shown(h: HWND, k: usize) -> bool {
    state(h).is_some_and(|c| !c.chart.off.get(k).copied().unwrap_or(false) && !c.chart.styles.get(k).is_some_and(|s| s.hidden))
}

/// Category `index`'s value in series `series` (both from 0): NaN where there is none.
pub fn value(h: HWND, index: usize, series: usize) -> f64 {
    state(h).map_or(f64::NAN, |c| c.chart.data.value(index, series))
}

/// Category `index`'s name - its time, its month.
pub fn label(h: HWND, index: usize) -> String {
    state(h).and_then(|c| c.chart.data.labels.get(index).cloned()).unwrap_or_default()
}

/// Series `k`'s name, as in the table's first line.
pub fn series_name(h: HWND, k: usize) -> String {
    state(h).and_then(|c| c.chart.data.series().get(k).cloned()).unwrap_or_default()
}

/// Series `k` shown or hidden, as a click on its name in the legend does.
pub fn show_series(h: HWND, k: usize, on: bool) {
    change(h, |c| {
        if c.off.len() <= k {
            c.off.resize(k + 1, false);
        }
        c.off[k] = !on;
    });
}

/// The table it shows now.
pub fn data(h: HWND) -> Data {
    state(h).map(|c| c.chart.data.clone()).unwrap_or_default()
}

/// One more category at the end - a day, a second - with its values; the first dropped when there
/// are more than [`set_max_points`] allows.
pub fn add_point(h: HWND, label: &str, values: &[f64]) {
    change(h, |c| c.add_point(label, values));
}

/// How many categories it keeps as points are added; 0 keeps them all.
pub fn set_max_points(h: HWND, n: usize) {
    if let Some(c) = state(h) {
        c.chart.max_points = n;
    }
}

/// Category `k` shown as the mouse over it would - its values in a box; `None` for none. A
/// program can point at the row chosen in a grid, say.
pub fn highlight(h: HWND, k: Option<usize>) {
    change(h, |c| c.hot = k.filter(|k| *k < c.data.labels.len()));
}

/// A states strip's cursor (`chart_type = "states"`): the time it is at, as the table's times are -
/// moved by the user's click or drag (the program hears `point_clicked` each time) or by
/// [`set_cursor_time`]; `None` when none is shown.
pub fn cursor_time(h: HWND) -> Option<f64> {
    state(h).and_then(|c| c.chart.cursor)
}

/// Puts a states strip's cursor at time `t` (`None`: takes it away), as the program wants it -
/// back at the end when it goes live again.
pub fn set_cursor_time(h: HWND, t: Option<f64>) {
    if let Some(c) = state(h) {
        if c.chart.cursor != t {
            c.chart.cursor = t;
            repaint(h);
        }
    }
}

/// Every category taken out; the headings stay.
pub fn clear(h: HWND) {
    change(h, |c| c.clear());
}

// --- GDI+ ----------------------------------------------------------------------------------------

/// GDI+ started once for the program.
fn startup() {
    static TOKEN: OnceLock<usize> = OnceLock::new();
    TOKEN.get_or_init(|| {
        let mut token = 0usize;
        let input = gp::GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
        unsafe {
            let _ = gp::GdiplusStartup(&mut token, &input, std::ptr::null_mut());
        }
        token
    });
}

fn argb(c: Rgba) -> u32 {
    ((c.a as u32) << 24) | ((c.r as u32) << 16) | ((c.g as u32) << 8) | c.b as u32
}

fn rgba(c: Color) -> Rgba {
    Rgba { r: c.r, g: c.g, b: c.b, a: 255 }
}

/// A chart's surface on Windows: shapes smooth with GDI+, words with GDI as every control's are.
struct Canvas {
    g: *mut gp::GpGraphics,
    dc: HDC,
    font: HFONT,
    bold: HFONT,
    /// The device context's state saved before a clip, to be put back.
    saved: Option<i32>,
}

impl Canvas {
    fn on(dc: HDC, font: HFONT, bold: HFONT) -> Canvas {
        let mut g = std::ptr::null_mut();
        unsafe {
            gp::GdipCreateFromHDC(dc, &mut g);
            gp::GdipSetSmoothingMode(g, gp::SmoothingModeAntiAlias);
        }
        Canvas { g, dc, font, bold, saved: None }
    }

    fn brush(&self, c: Rgba, f: impl FnOnce(*mut gp::GpBrush)) {
        unsafe {
            let mut b = std::ptr::null_mut();
            gp::GdipCreateSolidFill(argb(c), &mut b);
            f(b as *mut gp::GpBrush);
            gp::GdipDeleteBrush(b as *mut gp::GpBrush);
        }
    }

    fn words(&self, s: &str, r: &mut RECT, c: Rgba, bold: bool, flags: Gdi::DRAW_TEXT_FORMAT) {
        unsafe {
            let old = Gdi::SelectObject(self.dc, if bold { self.bold } else { self.font }.into());
            Gdi::SetBkMode(self.dc, Gdi::TRANSPARENT);
            Gdi::SetTextColor(self.dc, COLORREF(Color::rgb(c.r, c.g, c.b).colorref()));
            let mut w: Vec<u16> = s.encode_utf16().collect();
            win::draw_text_w(self.dc, &mut w, r, flags | Gdi::DT_NOPREFIX);
            Gdi::SelectObject(self.dc, old);
        }
    }
}

impl Surface for Canvas {
    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
        // On whole pixels and solid - the background, the lines across: GDI's, crisp (GDI+'s
        // smoothing would blur their edges into the pixels beside them).
        if c.a == 255 && [x, y, w, h].iter().all(|v| v.fract() == 0.0) {
            let r = RECT { left: x as i32, top: y as i32, right: (x + w) as i32, bottom: (y + h) as i32 };
            win::fill(self.dc, &r, Color::rgb(c.r, c.g, c.b));
            return;
        }
        self.brush(c, |b| unsafe {
            gp::GdipFillRectangle(self.g, b, x, y, w, h);
        });
    }

    fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgba, top_only: bool) {
        let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
        if r < 0.5 {
            return self.fill_rect(x, y, w, h, c);
        }
        unsafe {
            let mut p = std::ptr::null_mut();
            gp::GdipCreatePath(gp::FillModeAlternate, &mut p);
            let d = r * 2.0;
            gp::GdipAddPathArc(p, x, y, d, d, 180.0, 90.0);
            gp::GdipAddPathArc(p, x + w - d, y, d, d, 270.0, 90.0);
            if top_only {
                gp::GdipAddPathLine(p, x + w, y + r, x + w, y + h);
                gp::GdipAddPathLine(p, x + w, y + h, x, y + h);
            } else {
                gp::GdipAddPathArc(p, x + w - d, y + h - d, d, d, 0.0, 90.0);
                gp::GdipAddPathArc(p, x, y + h - d, d, d, 90.0, 90.0);
            }
            gp::GdipClosePathFigure(p);
            self.brush(c, |b| {
                gp::GdipFillPath(self.g, b, p);
            });
            gp::GdipDeletePath(p);
        }
    }

    fn line(&mut self, pts: &[(f32, f32)], c: Rgba, width: f32) {
        if pts.len() < 2 {
            return;
        }
        let pts: Vec<gp::PointF> = pts.iter().map(|p| gp::PointF { X: p.0, Y: p.1 }).collect();
        unsafe {
            let mut pen = std::ptr::null_mut();
            gp::GdipCreatePen1(argb(c), width, gp::UnitPixel, &mut pen);
            gp::GdipSetPenLineJoin(pen, gp::LineJoinRound);
            gp::GdipDrawLines(self.g, pen, pts.as_ptr(), pts.len() as i32);
            gp::GdipDeletePen(pen);
        }
    }

    fn area(&mut self, pts: &[(f32, f32)], base: f32, top: f32, c: Rgba, faint: u8) {
        if pts.len() < 2 {
            return;
        }
        let mut poly: Vec<gp::PointF> = pts.iter().map(|p| gp::PointF { X: p.0, Y: p.1 }).collect();
        poly.push(gp::PointF { X: pts[pts.len() - 1].0, Y: base });
        poly.push(gp::PointF { X: pts[0].0, Y: base });
        unsafe {
            let rect = gp::RectF { X: pts[0].0, Y: top - 1.0, Width: (pts[pts.len() - 1].0 - pts[0].0).max(1.0), Height: (base - top).max(1.0) + 2.0 };
            let mut b = std::ptr::null_mut();
            gp::GdipCreateLineBrushFromRect(&rect, argb(c), argb(c.alpha(faint)), gp::LinearGradientModeVertical, gp::WrapModeTile, &mut b);
            gp::GdipFillPolygon(self.g, b as *mut gp::GpBrush, poly.as_ptr(), poly.len() as i32, gp::FillModeAlternate);
            gp::GdipDeleteBrush(b as *mut gp::GpBrush);
        }
    }

    fn polygon(&mut self, pts: &[(f32, f32)], c: Rgba) {
        if pts.len() < 3 {
            return;
        }
        let poly: Vec<gp::PointF> = pts.iter().map(|p| gp::PointF { X: p.0, Y: p.1 }).collect();
        self.brush(c, |b| unsafe {
            gp::GdipFillPolygon(self.g, b, poly.as_ptr(), poly.len() as i32, gp::FillModeAlternate);
        });
    }

    fn dot(&mut self, x: f32, y: f32, r: f32, c: Rgba) {
        self.brush(c, |b| unsafe {
            gp::GdipFillEllipse(self.g, b, x - r, y - r, r * 2.0, r * 2.0);
        });
    }

    fn pie(&mut self, x: f32, y: f32, d: f32, start: f32, sweep: f32, c: Rgba, edge: Rgba, edge_w: f32) {
        self.brush(c, |b| unsafe {
            gp::GdipFillPie(self.g, b, x, y, d, d, start, sweep);
        });
        if edge_w > 0.0 {
            unsafe {
                let mut pen = std::ptr::null_mut();
                gp::GdipCreatePen1(argb(edge), edge_w, gp::UnitPixel, &mut pen);
                gp::GdipSetPenLineJoin(pen, gp::LineJoinRound);
                gp::GdipDrawPie(self.g, pen, x, y, d, d, start, sweep);
                gp::GdipDeletePen(pen);
            }
        }
    }

    fn text(&mut self, s: &str, r: Rect, c: Rgba, bold: bool, across: Across, down: Down) {
        if s.is_empty() {
            return;
        }
        let mut rc = RECT { left: r.left.round() as i32, top: r.top.round() as i32, right: r.right.round() as i32, bottom: r.bottom.round() as i32 };
        let a = match across {
            Across::Left => Gdi::DT_LEFT,
            Across::Center => Gdi::DT_CENTER,
            Across::Right => Gdi::DT_RIGHT,
        };
        let d = match down {
            Down::Top => Gdi::DT_TOP,
            Down::Middle => Gdi::DT_VCENTER,
            Down::Bottom => Gdi::DT_BOTTOM,
        };
        self.words(s, &mut rc, c, bold, a | d | Gdi::DT_SINGLELINE | Gdi::DT_END_ELLIPSIS);
    }

    fn big_text(&mut self, s: &str, r: Rect, c: Rgba, bold: bool, size: f32) {
        if s.is_empty() || size < 1.0 {
            return;
        }
        // the chart's own typeface at `size` pixels, made for these words and let go after
        unsafe {
            let mut lf = Gdi::LOGFONTW::default();
            Gdi::GetObjectW(self.font.into(), std::mem::size_of::<Gdi::LOGFONTW>() as i32, Some(&mut lf as *mut _ as *mut _));
            lf.lfHeight = -(size.round() as i32);
            lf.lfWidth = 0;
            lf.lfWeight = if bold { 700 } else { 400 };
            let big = Gdi::CreateFontIndirectW(&lf);
            let old = Gdi::SelectObject(self.dc, big.into());
            Gdi::SetBkMode(self.dc, Gdi::TRANSPARENT);
            Gdi::SetTextColor(self.dc, COLORREF(Color::rgb(c.r, c.g, c.b).colorref()));
            let mut rc = RECT { left: r.left.round() as i32, top: r.top.round() as i32, right: r.right.round() as i32, bottom: r.bottom.round() as i32 };
            let mut w: Vec<u16> = s.encode_utf16().collect();
            win::draw_text_w(self.dc, &mut w, &mut rc, Gdi::DT_CENTER | Gdi::DT_VCENTER | Gdi::DT_SINGLELINE | Gdi::DT_NOPREFIX);
            Gdi::SelectObject(self.dc, old);
            let _ = Gdi::DeleteObject(big.into());
        }
    }

    fn text_turned(&mut self, s: &str, x: f32, y: f32, degrees: f32, c: Rgba, bold: bool) {
        if s.is_empty() {
            return;
        }
        // the chart's typeface turned: Windows counts tenths of a degree, the other way round
        unsafe {
            let mut lf = Gdi::LOGFONTW::default();
            Gdi::GetObjectW(if bold { self.bold } else { self.font }.into(), std::mem::size_of::<Gdi::LOGFONTW>() as i32, Some(&mut lf as *mut _ as *mut _));
            let tenths = (-degrees * 10.0).round() as i32;
            lf.lfEscapement = tenths;
            lf.lfOrientation = tenths;
            let turned = Gdi::CreateFontIndirectW(&lf);
            let old = Gdi::SelectObject(self.dc, turned.into());
            Gdi::SetBkMode(self.dc, Gdi::TRANSPARENT);
            Gdi::SetTextColor(self.dc, COLORREF(Color::rgb(c.r, c.g, c.b).colorref()));
            // across the axis: centred on the point; along it at a slant: ending there
            let align = if degrees.abs() > 89.0 { Gdi::TA_CENTER | Gdi::TA_TOP } else { Gdi::TA_RIGHT | Gdi::TA_TOP };
            let before = Gdi::SetTextAlign(self.dc, align);
            let w: Vec<u16> = s.encode_utf16().collect();
            let _ = Gdi::TextOutW(self.dc, x.round() as i32, y.round() as i32, &w);
            Gdi::SetTextAlign(self.dc, Gdi::TEXT_ALIGN_OPTIONS(before));
            Gdi::SelectObject(self.dc, old);
            let _ = Gdi::DeleteObject(turned.into());
        }
    }

    fn clip(&mut self, r: Option<Rect>) {
        unsafe {
            // GDI's (the crisp rectangles, the words) and GDI+'s (the smooth shapes) both
            if let Some(saved) = self.saved.take() {
                let _ = Gdi::RestoreDC(self.dc, saved);
            }
            gp::GdipResetClip(self.g);
            if let Some(r) = r {
                self.saved = Some(Gdi::SaveDC(self.dc));
                let _ = Gdi::IntersectClipRect(self.dc, r.left.floor() as i32, r.top.floor() as i32, r.right.ceil() as i32, r.bottom.ceil() as i32);
                gp::GdipSetClipRect(self.g, r.left, r.top, r.right - r.left, r.bottom - r.top, gp::CombineModeReplace);
            }
        }
    }

    fn text_width(&mut self, s: &str, bold: bool) -> f32 {
        let mut r = RECT::default();
        self.words(s, &mut r, Rgba::default(), bold, Gdi::DT_CALCRECT | Gdi::DT_SINGLELINE);
        (r.right - r.left) as f32
    }

    fn text_height(&mut self) -> f32 {
        let mut r = RECT::default();
        self.words("Ag", &mut r, Rgba::default(), false, Gdi::DT_CALCRECT | Gdi::DT_SINGLELINE);
        (r.bottom - r.top) as f32
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            if let Some(saved) = self.saved.take() {
                let _ = Gdi::RestoreDC(self.dc, saved);
            }
            gp::GdipDeleteGraphics(self.g);
        }
    }
}

// --- drawing -------------------------------------------------------------------------------------

/// The series' colours: the theme's accent first, then colours apart from it and each other.
pub fn palette() -> Vec<Color> {
    phai_chart::palette(theme::current().var_color("--accent").map(rgba)).into_iter().map(|c| Color::rgb(c.r, c.g, c.b)).collect()
}

/// The colours for a chart on `h`: what the sheet says of it (`chart`, its class, its id: its
/// `background`, `color`, `border-color` for its lines, `accent-color` for its first series), the
/// window's and the theme's for the rest.
fn look(h: HWND) -> phai_chart::Look {
    let cur = theme::current();
    let v = |name: &str| cur.var_color(name).map(rgba);
    // `chart:hover`: the mouse on it (a chart card that lights up under the mouse)
    let hot = state(h).is_some_and(|c| c.tracking);
    let st = win::style_of(h, win::Kind::Chart, theme::State { hover: hot, ..theme::State::default() });
    let back = st.background.map(rgba).unwrap_or_else(|| rgba(win::window_background_for(h)));
    let text = st.color.map(rgba).unwrap_or_else(|| rgba(win::window_text_for(h)));
    let dark = st.background.map_or(cur.is_dark(), |b| b.is_dark());
    let mut lk = phai_chart::Look::from_theme(back, text, v("--muted").filter(|_| st.color.is_none()), st.border_color.map(rgba).or(v("--border")), st.accent_color.map(rgba).or(v("--accent")), dark);
    // its box as CSS says it (`chart { padding: 16px; border-width: 1px; border-radius: 8px }`):
    // the room inside, a line round it in `border-color`, round corners on the window behind it
    // (0 as none: the usual room, as on the web, where every box has a padding)
    lk.pad = st.padding.filter(|p| *p > 0).map(|p| p.min(400) as f32);
    lk.frame = st.border_width.unwrap_or(0).clamp(0, 40) as f32;
    lk.radius = st.border_radius.unwrap_or(0).clamp(0, 400) as f32;
    lk.outside = Some(rgba(win::window_background_for(h)));
    lk
}

/// The chart's words and its titles' bold: the fonts its CSS asks for (`chart { font-family;
/// font-size; font-weight }`, its class's, its id's: the form's Font, Bold and FontFamily), else
/// the form's.
fn fonts(h: HWND, c: &Chart) -> (HFONT, HFONT) {
    let st = win::style_of(h, win::Kind::Chart, theme::State::default());
    match win::css_font(h, &st) {
        Some(font) => {
            let heavy = theme::Style { font_weight: Some(st.font_weight.unwrap_or(400).max(700)), ..st.clone() };
            (font, win::css_font(h, &heavy).unwrap_or(c.bold))
        }
        None => (c.font, c.bold),
    }
}

fn words(w: &str) -> String {
    crate::text::lines(w)
}

fn paint(h: HWND, dc: HDC, r: RECT) {
    let Some(c) = state(h) else { return };
    if !c.painted {
        // first on the screen: it grows in, if the theme asks
        c.painted = true;
        grow_in(h);
    }
    let Some(c) = state(h) else { return };
    let lk = look(h);
    let (font, bold) = fonts(h, c);
    let mut canvas = Canvas::on(dc, font, bold);
    let scale = win::dpi(h) as f32 / 96.0;
    c.chart.draw(&mut canvas, Rect::new(r.left as f32, r.top as f32, r.right as f32, r.bottom as f32), scale, &lk, &words);
}

fn size_of(h: HWND) -> (i32, i32) {
    let mut r = RECT::default();
    unsafe {
        let _ = wm::GetClientRect(h, &mut r);
    }
    (r.right.max(1), r.bottom.max(1))
}

/// What the chart shows, with nothing the mouse is doing (no box of values, no drag), drawn by
/// `draw` - for a picture to keep.
fn still<R>(c: &mut Chart, draw: impl FnOnce(&mut Chart) -> R) -> R {
    let keep = (c.chart.hot.take(), c.chart.pointer.take(), c.chart.drag.take(), std::mem::replace(&mut c.chart.grow, 1.0));
    let out = draw(c);
    (c.chart.hot, c.chart.pointer, c.chart.drag, c.chart.grow) = keep;
    out
}

/// The chart as a picture `w` by `hh` pixels: red, green, blue and alpha, top row first.
pub fn pixels(h: HWND, w: i32, hh: i32) -> Vec<u8> {
    let Some(c) = state(h) else { return vec![255; (w.max(1) * hh.max(1) * 4) as usize] };
    let lk = look(h);
    let scale = win::dpi(h) as f32 / 96.0;
    let back = lk.back.css();
    let (font, bold) = fonts(h, c);
    still(c, |c| {
        crate::paint::picture(Some(h), w, hh, &back, |e| {
            let mut canvas = Canvas::on(e.hdc(), font, bold);
            c.chart.draw(&mut canvas, Rect::new(0.0, 0.0, w as f32, hh as f32), scale, &lk, &words);
        })
    })
}

/// The chart saved as a PNG picture at `path`, as large as it is on the screen.
/// PNG is written by phai-ui's feature `shot` (on by default); a program built without it is told so
/// (`ErrorKind::Unsupported`) and no file is made: SVG and CSV still work.
pub fn export_png(h: HWND, path: &Path) -> std::io::Result<()> {
    #[cfg(feature = "shot")]
    {
        let (w, hh) = size_of(h);
        crate::shot::save_png(path, &pixels(h, w, hh), w as u32, hh as u32)
    }
    #[cfg(not(feature = "shot"))]
    {
        let _ = (h, path);
        Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "PNG needs phai-ui's feature \"shot\"; SVG and CSV can be saved"))
    }
}

/// The chart as an SVG picture: the same drawing as shapes and words, sharp at any size.
pub fn svg(h: HWND) -> String {
    let Some(c) = state(h) else { return String::new() };
    let (w, hh) = size_of(h);
    let lk = look(h);
    let scale = win::dpi(h) as f32 / 96.0;
    unsafe {
        // the words measured with the chart's own fonts, as on the screen
        let screen = Gdi::GetDC(None);
        let dc = Gdi::CreateCompatibleDC(Some(screen));
        Gdi::ReleaseDC(None, screen);
        let (font, bold) = fonts(h, c);
        let mut lf = Gdi::LOGFONTW::default();
        Gdi::GetObjectW(font.into(), std::mem::size_of::<Gdi::LOGFONTW>() as i32, Some(&mut lf as *mut _ as *mut _));
        let face = String::from_utf16_lossy(&lf.lfFaceName[..lf.lfFaceName.iter().position(|x| *x == 0).unwrap_or(32)]);
        let out = {
            let mut m = Canvas::on(dc, font, bold);
            let line_h = m.text_height();
            let family = format!("'{face}', 'Leelawadee UI', 'Segoe UI', sans-serif");
            still(c, |c| c.chart.svg(w as f32, hh as f32, scale, &lk, &words, line_h, &family, |s, b| m.text_width(s, b)))
        };
        let _ = Gdi::DeleteDC(dc);
        out
    }
}

/// The chart saved as an SVG picture at `path`.
pub fn export_svg(h: HWND, path: &Path) -> std::io::Result<()> {
    std::fs::write(path, svg(h))
}

/// Its table as CSV text: the headings, then each category and its values.
pub fn csv(h: HWND) -> String {
    state(h).map(|c| c.chart.csv()).unwrap_or_default()
}

/// Its table saved as a CSV file at `path` (UTF-8 marked as such, so Excel reads Thai right).
pub fn export_csv(h: HWND, path: &Path) -> std::io::Result<()> {
    std::fs::write(path, format!("\u{feff}{}", csv(h)))
}

/// The chart's picture on the clipboard, to paste into a document.
pub fn copy(h: HWND) {
    let (w, hh) = size_of(h);
    let px = pixels(h, w, hh);
    // a DIB: its header, then the rows bottom first, blue, green, red
    let mut dib = Vec::with_capacity(40 + px.len());
    let head = Gdi::BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: hh, biPlanes: 1, biBitCount: 32, biCompression: Gdi::BI_RGB.0, biSizeImage: (w * hh * 4) as u32, ..Default::default() };
    dib.extend_from_slice(unsafe { std::slice::from_raw_parts(&head as *const _ as *const u8, 40) });
    for row in px.chunks_exact(w as usize * 4).rev() {
        for p in row.chunks_exact(4) {
            dib.extend_from_slice(&[p[2], p[1], p[0], 255]);
        }
    }
    to_clipboard(h, 8 /* CF_DIB */, &dib);
}

/// Its table on the clipboard as text, tabs between the cells (to paste into a spreadsheet).
pub fn copy_data(h: HWND) {
    let text = csv_to_tabs(&csv(h));
    let w: Vec<u8> = text.encode_utf16().chain(Some(0)).flat_map(|u| u.to_le_bytes()).collect();
    to_clipboard(h, 13 /* CF_UNICODETEXT */, &w);
}

fn csv_to_tabs(csv: &str) -> String {
    let d = Data::parse(csv);
    let mut out = d.headers.join("\t");
    for (i, l) in d.labels.iter().enumerate() {
        out.push_str("\r\n");
        out.push_str(l);
        for v in &d.values[i] {
            out.push('\t');
            if v.is_finite() {
                out.push_str(&v.to_string());
            }
        }
    }
    out
}

fn to_clipboard(h: HWND, format: u32, bytes: &[u8]) {
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    unsafe {
        if OpenClipboard(Some(h)).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) {
            let p = GlobalLock(mem) as *mut u8;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
                let _ = GlobalUnlock(mem);
                let _ = SetClipboardData(format, Some(windows::Win32::Foundation::HANDLE(mem.0)));
            }
        }
        let _ = CloseClipboard();
    }
}

/// The chart printed: the print preview first, its Print button to the printer. On the page it
/// is as wide as the margins allow, its shape kept.
pub fn print(h: HWND) {
    let (w, hh) = size_of(h);
    let title = state(h).map(|c| c.chart.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Chart".into());
    let owner = unsafe { wm::GetAncestor(h, wm::GA_ROOT) };
    let doc = crate::print::PrintDocument::new(owner, 0, &title, w > hh);
    doc.set_painter(Box::new(move |e| {
        e.draw_picture(e.margin_bounds, w, hh, Some(h), |pe| {
            let Some(c) = state(h) else { return };
            let lk = look(h);
            let (font, bold) = fonts(h, c);
            still(c, |c| {
                let mut canvas = Canvas::on(pe.hdc(), font, bold);
                c.chart.draw(&mut canvas, Rect::new(0.0, 0.0, w as f32, hh as f32), 1.0, &lk, &words);
            });
        });
    }));
    doc.print_preview();
}

// --- the menu ------------------------------------------------------------------------------------

const ID_COPY: i32 = 1;
const ID_COPY_DATA: i32 = 2;
const ID_PNG: i32 = 3;
const ID_SVG: i32 = 4;
const ID_CSV: i32 = 5;
const ID_PRINT: i32 = 6;
const ID_ALL: i32 = 7;

fn menu(h: HWND, x: i32, y: i32) {
    use crate::popup::Item;
    let zoomed = zoomed(h);
    let item = |id: i32, label: &'static str| Item { name: label, id, label: t(label), ..Default::default() };
    let mut items = vec![item(ID_COPY, "Copy picture"), item(ID_COPY_DATA, "Copy data"), Item::separator(), item(ID_PNG, "Save as PNG..."), item(ID_SVG, "Save as SVG..."), item(ID_CSV, "Save data as CSV..."), Item::separator(), item(ID_PRINT, "Print...")];
    if zoomed {
        items.push(Item::separator());
        items.push(item(ID_ALL, "Show all"));
    }
    crate::popup::show(h, x, y, &items);
}

fn save_as(h: HWND, filter: &'static str, ext: &str, write: impl FnOnce(&Path) -> std::io::Result<()>) {
    let name = state(h).map(|c| c.chart.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| "chart".into());
    let name: String = name.chars().map(|ch| if r#"\/:*?"<>|"#.contains(ch) { '_' } else { ch }).collect();
    let owner = unsafe { wm::GetAncestor(h, wm::GA_ROOT) };
    let Some(path) = crate::components::file_dialog(owner, true, "", t(filter), "", ext, &format!("{name}.{ext}"), false).into_iter().next() else { return };
    if let Err(e) = write(&path) {
        crate::form::message_box(owner, &format!("{}\n{e}", path.display()), "", crate::form::MessageBoxButtons::Ok, crate::form::MessageBoxIcon::Error);
    }
}

fn command(h: HWND, id: i32) {
    match id {
        ID_COPY => copy(h),
        ID_COPY_DATA => copy_data(h),
        ID_PNG => save_as(h, "PNG picture|*.png", "png", |p| export_png(h, p)),
        ID_SVG => save_as(h, "SVG picture|*.svg", "svg", |p| export_svg(h, p)),
        ID_CSV => save_as(h, "CSV file|*.csv", "csv", |p| export_csv(h, p)),
        ID_PRINT => print(h),
        ID_ALL => with(h, |c| c.reset_by_user()),
        _ => {}
    }
}

// --- the mouse -----------------------------------------------------------------------------------

fn ctrl_down() -> bool {
    unsafe { km::GetKeyState(km::VK_CONTROL.0 as i32) < 0 }
}

fn with(h: HWND, f: impl FnOnce(&mut phai_chart::Chart) -> bool) {
    let Some(c) = state(h) else { return };
    let again = f(&mut c.chart);
    let told = c.chart.take_happened();
    if again {
        repaint(h);
    }
    // the program's events last: its handler may change the chart again
    for t in told {
        match t {
            phai_chart::Happened::PointClicked { series, index } => events::fire_with(h, events::POINT_CLICKED, &events::PointEventArgs { series, index }),
            phai_chart::Happened::ZoomChanged => events::fire(h, events::ZOOM_CHANGED),
            phai_chart::Happened::SeriesToggled(k) => events::fire_with(h, events::SERIES_TOGGLED, &events::ItemEventArgs { index: k }),
        }
    }
}

extern "system" fn proc_(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        wm::WM_ERASEBKGND => LRESULT(1),
        wm::WM_TIMER if w.0 == GROW_TIMER => {
            grow_step(h);
            LRESULT(0)
        }
        wm::WM_SIZE => {
            repaint(h);
            LRESULT(0)
        }
        wm::WM_PAINT => unsafe {
            let mut ps = Gdi::PAINTSTRUCT::default();
            let screen = Gdi::BeginPaint(h, &mut ps);
            let buf = win::off_screen(h, screen);
            let mut r = RECT::default();
            let _ = wm::GetClientRect(h, &mut r);
            paint(h, buf.dc, r);
            drop(buf);
            let _ = Gdi::EndPaint(h, &ps);
            LRESULT(0)
        },
        wm::WM_MOUSEMOVE => {
            let (x, y) = win::point_of(l);
            if let Some(c) = state(h) {
                if !c.tracking {
                    let mut tme = km::TRACKMOUSEEVENT { cbSize: std::mem::size_of::<km::TRACKMOUSEEVENT>() as u32, dwFlags: km::TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                    unsafe {
                        let _ = km::TrackMouseEvent(&mut tme);
                    }
                    c.tracking = true;
                    // its `:hover` look, if the sheet gives one
                    repaint(h);
                    grow(h, true);
                }
                if c.chart.hover(x as f32, y as f32) {
                    repaint(h);
                }
            }
            LRESULT(0)
        }
        0x02A3 /* WM_MOUSELEAVE */ => {
            if let Some(c) = state(h) {
                c.tracking = false;
                c.chart.leave();
                repaint(h);
                if !c.chart.scrubbing() && c.chart.drag.is_none() {
                    grow(h, false);
                }
            }
            LRESULT(0)
        }
        wm::WM_LBUTTONDOWN | wm::WM_MBUTTONDOWN => {
            let (x, y) = win::point_of(l);
            let pan = msg == wm::WM_MBUTTONDOWN || ctrl_down();
            unsafe {
                let _ = km::SetFocus(Some(h));
            }
            with(h, |c| c.press(x as f32, y as f32, pan));
            // the drag goes on outside the chart until the button is let go
            if state(h).is_some_and(|c| c.chart.drag.is_some() || c.chart.scrubbing()) {
                unsafe {
                    km::SetCapture(h);
                }
            }
            LRESULT(0)
        }
        wm::WM_LBUTTONUP | wm::WM_MBUTTONUP => {
            let (x, y) = win::point_of(l);
            with(h, |c| c.release(x as f32, y as f32));
            unsafe {
                let _ = km::ReleaseCapture();
            }
            // let go away from it: no leave comes after a drag that went out, so it closes here
            if !mouse_in(h) {
                if let Some(c) = state(h) {
                    c.tracking = false;
                }
                grow(h, false);
            }
            LRESULT(0)
        }
        wm::WM_CAPTURECHANGED => {
            // the capture taken away mid-drag (a window popped up): the drag ends where it was
            with(h, |c| c.drag.take().is_some() | c.stop_scrubbing());
            LRESULT(0)
        }
        wm::WM_LBUTTONDBLCLK => {
            with(h, |c| c.reset_by_user());
            LRESULT(0)
        }
        wm::WM_GESTURE => gesture(h, w, l),
        wm::WM_MOUSEWHEEL => {
            // the wheel's place comes on the screen; turns of 120 a notch, finer on a touchpad
            let mut pt = windows::Win32::Foundation::POINT { x: (l.0 & 0xFFFF) as i16 as i32, y: ((l.0 >> 16) & 0xFFFF) as i16 as i32 };
            unsafe {
                let _ = Gdi::ScreenToClient(h, &mut pt);
            }
            let turn = ((w.0 >> 16) & 0xFFFF) as i16 as f32 / 120.0;
            let mut used = false;
            with(h, |c| {
                used = c.wheel(pt.x as f32, pt.y as f32, turn);
                used
            });
            if used {
                LRESULT(0)
            } else {
                // not over the drawing: the window under it scrolls as it would
                win::def(h, msg, w, l)
            }
        }
        wm::WM_CONTEXTMENU => {
            if !state(h).is_some_and(|c| c.chart.menu) {
                return win::def(h, msg, w, l);
            }
            let (mut x, mut y) = ((l.0 & 0xFFFF) as i16 as i32, ((l.0 >> 16) & 0xFFFF) as i16 as i32);
            if x == -1 && y == -1 {
                // from the keyboard: at the chart's top-left corner
                let mut pt = windows::Win32::Foundation::POINT { x: win::px(h, 12), y: win::px(h, 12) };
                unsafe {
                    let _ = Gdi::ClientToScreen(h, &mut pt);
                }
                (x, y) = (pt.x, pt.y);
            }
            with(h, |c| c.leave());
            menu(h, x, y);
            LRESULT(0)
        }
        wm::WM_COMMAND => {
            command(h, (w.0 & 0xFFFF) as i32);
            LRESULT(0)
        }
        wm::WM_KEYDOWN => {
            let key = w.0 as u16;
            if key == km::VK_ESCAPE.0 {
                with(h, |c| {
                    let dragging = c.drag.take().is_some();
                    c.reset_by_user() || dragging
                });
            } else if key == b'C' as u16 && ctrl_down() {
                copy(h);
            }
            LRESULT(0)
        }
        wm::WM_NCDESTROY => {
            if let Some(c) = unsafe { win::take_state::<Chart>(h) } {
                let _ = unsafe { Gdi::DeleteObject(c.bold.into()) };
            }
            // its entry in the sheet's map goes with it (a window made and closed again and again)
            win::forget_kind(h);
            win::def(h, msg, w, l)
        }
        _ => win::def(h, msg, w, l),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lp(x: i32, y: i32) -> LPARAM {
        LPARAM(((y as u16 as isize) << 16) | x as u16 as isize)
    }

    fn send(h: HWND, msg: u32, w: usize, l: LPARAM) {
        unsafe {
            wm::SendMessageW(h, msg, Some(WPARAM(w)), Some(l));
        }
    }

    /// A chart in a window of its own (never shown), 600 by 300, a line of `n` points.
    fn a_chart(n: usize) -> (HWND, HWND) {
        win::init();
        extern "system" fn host_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            win::def(h, msg, w, l)
        }
        let class = win::register("PhaiChartTestHost", Some(host_proc), None);
        let host = unsafe { wm::CreateWindowExW(Default::default(), PCWSTR(class.as_ptr()), PCWSTR::null(), wm::WS_OVERLAPPEDWINDOW, 0, 0, 700, 400, None, None, Some(win::instance()), None).unwrap_or_default() };
        let font = win::font(host, 0, false);
        let h = chart(host, 7, font);
        win::move_to(h, 0, 0, 600, 300);
        let mut t = String::from("Time, Speed, Gust\n");
        for i in 0..n {
            t.push_str(&format!("{:02}:{:02}, {}, {}\n", i / 60, i % 60, i % 17, i % 23));
        }
        set_type(h, "line");
        set_data_text(h, &t);
        // drawn once: where things are is known
        let _ = pixels(h, 600, 300);
        (host, h)
    }


    fn height(h: HWND) -> i32 {
        let mut r = RECT::default();
        unsafe {
            let _ = wm::GetWindowRect(h, &mut r);
        }
        r.bottom - r.top
    }

    /// `hover_grow`: the mouse over it opens it down, leaving closes it; leaving mid-drag keeps
    /// it open; a size the window's layout gave meanwhile is left as it is; 0 never grows.
    #[test]
    fn it_grows_under_the_mouse_and_back() {
        let (host, h) = a_chart(30);
        let grow_px = (40.0 * win::dpi(h) as f32 / 96.0).round() as i32;
        let leave = 0x02A3;
        send(h, wm::WM_MOUSEMOVE, 0, lp(50, 50));
        assert_eq!(height(h), 300, "no hover_grow: it stays");
        send(h, leave, 0, LPARAM(0));
        assert!(set(h, "hover_grow", "40"));
        send(h, wm::WM_MOUSEMOVE, 0, lp(50, 50));
        assert_eq!(height(h), 300 + grow_px, "the mouse in: open");
        send(h, wm::WM_MOUSEMOVE, 0, lp(60, 50));
        assert_eq!(height(h), 300 + grow_px, "moving inside: once only");
        send(h, leave, 0, LPARAM(0));
        assert_eq!(height(h), 300, "the mouse out: back");
        // the window laid out again while it was open: its size is the layout's
        send(h, wm::WM_MOUSEMOVE, 0, lp(50, 50));
        win::move_to(h, 0, 0, 500, 260);
        send(h, leave, 0, LPARAM(0));
        assert_eq!(height(h), 260);
        // a states strip dragged out of it stays open till the button is let go
        set_type(h, "states");
        set_data_text(h, "Time, State
100, 0
200, 1
300, 2
");
        let _ = pixels(h, 500, 260);
        send(h, wm::WM_MOUSEMOVE, 0, lp(50, 50));
        send(h, wm::WM_LBUTTONDOWN, 1, lp(100, 40));
        assert!(state(h).unwrap().chart.scrubbing());
        send(h, leave, 0, LPARAM(0));
        assert_eq!(height(h), 260 + grow_px, "mid-drag: still open");
        assert!(cursor_time(h).is_some());
        unsafe {
            let _ = km::ReleaseCapture();
            let _ = wm::DestroyWindow(host);
        }
    }

    /// Growing in by the transition's time and easing, worked out apart from the clock: no test waits.
    #[test]
    fn growing_in_follows_the_transitions_time_and_easing() {
        let e = theme::Easing::Ease;
        assert_eq!(grown_at(0, 300, e), Some(0.0), "from nothing");
        let mut last = 0.0;
        for ms in [30, 75, 150, 225, 299] {
            let g = grown_at(ms, 300, e).unwrap();
            assert!(g > last && g < 1.0, "{ms} ms: {g}");
            last = g;
        }
        assert_eq!(grown_at(300, 300, e), None, "over at its time");
        assert_eq!(grown_at(u128::MAX, 300, e), None, "a stalled clock or a long sleep ends it");
        assert_eq!(grown_at(0, 0, e), None, "no transition: over at once");
        assert_eq!(grown_at(5, -1, e), None);
    }

    /// The mouse on the window: a drag zooms in, the wheel out goes back to all of it, a
    /// double-click shows all, Escape too; a click on a legend's name hides its series.
    #[test]
    fn its_box_fonts_and_growing_in_come_from_the_css() {
        let (host, h) = a_chart(30);
        let plain = look(h);
        assert!(plain.pad.is_none() && plain.frame == 0.0 && plain.radius == 0.0, "no CSS: no room, no frame");
        let before = fonts(h, state(h).unwrap());
        // the window's own sheet, as Studio's designer gives a form its theme (not the program's,
        // which the other tests draw with)
        let sheet = "chart { padding: 20px; border-width: 2px; border-radius: 6px; font-size: 14pt; font-family: Tahoma; transition: 300ms ease-out }";
        theme::set_for_window(host.0 as isize, Some(theme::Theme::parse(sheet).unwrap()));
        let lk = look(h);
        assert_eq!((lk.pad, lk.frame, lk.radius), (Some(20.0), 2.0, 6.0));
        let (font, bold) = fonts(h, state(h).unwrap());
        assert!(font != before.0 && bold != before.1 && font != bold, "its own fonts, the title's bold");
        let height = |f: HFONT| unsafe {
            let mut lf = Gdi::LOGFONTW::default();
            Gdi::GetObjectW(f.into(), std::mem::size_of::<Gdi::LOGFONTW>() as i32, Some(&mut lf as *mut _ as *mut _));
            (lf.lfHeight.abs(), lf.lfWeight)
        };
        assert_eq!(height(font).0, 14 * win::dpi(h) / 72, "14 pt at the window's scale");
        assert!(height(bold).1 >= 700);
        // a new table after it was on the screen grows in, if Windows shows animations
        state(h).unwrap().painted = true;
        set_data_text(h, "Day, Rain
Mon, 4
Tue, 9
");
        if motion_on() {
            let c = state(h).unwrap();
            assert!(c.growing.is_some() && c.chart.grow == 0.0, "it starts from nothing");
            // a picture is the whole chart, never a moment of its growing
            let _ = pixels(h, 300, 200);
            assert_eq!(state(h).unwrap().chart.grow, 0.0, "the picture left it where it was");
            // its timer's step once the transition's time is past (as if it were: no waiting on the clock)
            let c = state(h).unwrap();
            c.growing = c.growing.and_then(|s| s.checked_sub(std::time::Duration::from_secs(10)));
            assert!(c.growing.is_some());
            grow_step(h);
            let c = state(h).unwrap();
            assert!(c.growing.is_none() && c.chart.grow == 1.0, "grown in");
        }
        // adding a point moves it along as it is
        add_point(h, "Wed", &[3.0]);
        assert!(state(h).unwrap().growing.is_none());
        // the designer keeps it still
        set_growing(h, false);
        set_data_text(h, "Day, Rain
Mon, 1
");
        assert!(state(h).unwrap().growing.is_none() && state(h).unwrap().chart.grow == 1.0);
        theme::set_for_window(host.0 as isize, None);
        unsafe {
            let _ = wm::DestroyWindow(host);
        }
    }

    /// Fingers on a chart (docs/events.md "Fingers"): two spread apart zoom in about them, drawn
    /// together zoom out; one drags a zoomed chart along; a finger on a chart shown whole is left
    /// to Windows (the form scrolls).
    #[test]
    fn fingers_pinch_and_drag_the_chart() {
        let (host, h) = a_chart(100);
        let _ = pixels(h, 600, 300);
        let y = 150.0;
        assert!(!touch(h, Touch::PanBegin(300.0, y)), "shown whole: Windows' pan");
        assert!(touch(h, Touch::PinchBegin(300.0, y, 100.0)));
        assert!(touch(h, Touch::Pinch(300.0, y, 150.0)));
        assert!(touch(h, Touch::Pinch(300.0, y, 200.0)));
        assert!(zoomed(h), "spread apart: in");
        let (a, b) = state(h).unwrap().chart.view.unwrap();
        assert!(b - a < 60.0, "two fingers spread to twice the distance show about 0.8^3.1 of it: {a} {b}");
        assert!(touch(h, Touch::PanBegin(300.0, y)));
        assert!(touch(h, Touch::Pan(200.0, y)));
        assert!(touch(h, Touch::PanEnd(200.0, y)));
        let (a2, b2) = state(h).unwrap().chart.view.unwrap();
        assert!(a2 > a && ((b2 - a2) - (b - a)).abs() < 1e-6, "dragged left: later values, the same width: {a} {b} -> {a2} {b2}");
        assert!(!touch(h, Touch::Pan(100.0, y)), "after the end, nothing");
        assert!(touch(h, Touch::PinchBegin(300.0, y, 200.0)));
        assert!(touch(h, Touch::Pinch(300.0, y, 0.0)), "a finger lifted: skipped");
        for d in [150.0, 100.0, 50.0, 25.0] {
            touch(h, Touch::Pinch(300.0, y, d));
        }
        assert!(!zoomed(h), "drawn together: all again");
        assert!(set(h, "zoom", "none"));
        assert!(!touch(h, Touch::PinchBegin(300.0, y, 100.0)), "zoom off: Windows' own");
        unsafe {
            let _ = wm::DestroyWindow(host);
        }
    }

    #[test]
    fn the_mouse_zooms_moves_and_shows_all_again() {
        let (host, h) = a_chart(100);
        // the middle of the chart is on its drawing
        let y = 150;
        assert!(state(h).unwrap().chart.hit(300.0, y as f32).is_some());
        send(h, wm::WM_LBUTTONDOWN, 1, lp(150, y));
        send(h, wm::WM_MOUSEMOVE, 1, lp(300, y));
        send(h, wm::WM_LBUTTONUP, 0, lp(300, y));
        assert!(zoomed(h), "a drag across a quarter zooms in");
        let (a, b) = state(h).unwrap().chart.view.unwrap();
        assert!(b - a < 50.0, "{a} {b}");
        send(h, wm::WM_LBUTTONDBLCLK, 1, lp(300, y));
        assert!(!zoomed(h), "a double-click shows all");
        // the wheel: in, about the mouse; the place comes in screen pixels
        let _ = pixels(h, 600, 300);
        let mut pt = windows::Win32::Foundation::POINT { x: 300, y };
        unsafe {
            let _ = Gdi::ClientToScreen(h, &mut pt);
        }
        send(h, wm::WM_MOUSEWHEEL, (120usize) << 16, lp(pt.x, pt.y));
        assert!(zoomed(h), "the wheel zooms in");
        send(h, wm::WM_KEYDOWN, km::VK_ESCAPE.0 as usize, LPARAM(0));
        assert!(!zoomed(h), "Escape shows all");
        // code does the same
        zoom_to(h, 10.0, 20.0);
        assert!(zoomed(h));
        reset_zoom(h);
        assert!(!zoomed(h));
        // off: nothing zooms
        assert!(set(h, "zoom", "none"));
        send(h, wm::WM_LBUTTONDOWN, 1, lp(150, y));
        send(h, wm::WM_LBUTTONUP, 0, lp(300, y));
        assert!(!zoomed(h));
        assert!(!set(h, "nonsense", "1"));
        // a series hidden and shown again by code
        show_series(h, 1, false);
        assert!(!series_shown(h, 1) && series_shown(h, 0));
        show_series(h, 1, true);
        assert!(series_shown(h, 1));
        unsafe {
            let _ = wm::DestroyWindow(host);
        }
    }

    /// The user's click on a column, a drag, a name in the legend and a double-click reach the
    /// form as its events, with the point and the series they were about.
    #[test]
    fn a_click_a_zoom_and_a_legend_name_reach_the_form() {
        use std::cell::RefCell;
        thread_local! {
            static HEARD: RefCell<Vec<(i32, u16, usize, usize)>> = const { RefCell::new(Vec::new()) };
        }
        extern "system" fn form_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            if msg == events::WM_EVENT {
                let (id, e) = events::decode(w);
                let (a, b) = match e {
                    events::POINT_CLICKED => {
                        let p = unsafe { events::args::<events::PointEventArgs>(l) };
                        (p.series, p.index)
                    }
                    events::SERIES_TOGGLED => (unsafe { events::args::<events::ItemEventArgs>(l) }.index, 0),
                    _ => (0, 0),
                };
                HEARD.with(|v| v.borrow_mut().push((id, e, a, b)));
                return LRESULT(0);
            }
            win::def(h, msg, w, l)
        }
        win::init();
        let class = win::register("PhaiChartEventHost", Some(form_proc), None);
        let form = unsafe { wm::CreateWindowExW(Default::default(), PCWSTR(class.as_ptr()), PCWSTR::null(), wm::WS_OVERLAPPEDWINDOW, 0, 0, 700, 400, None, None, Some(win::instance()), None).unwrap_or_default() };
        let h = chart(form, 9, win::font(form, 0, false));
        win::move_to(h, 0, 0, 600, 300);
        set_data_text(h, "Month, Sales, Cost
Jan, 120, 80
Feb, 150, 95
Mar, 135, 90");
        let _ = pixels(h, 600, 300);
        events::hook(h, form, 9, events::bit(events::POINT_CLICKED) | events::bit(events::ZOOM_CHANGED) | events::bit(events::SERIES_TOGGLED), false);
        let take = || HEARD.with(|v| std::mem::take(&mut *v.borrow_mut()));
        // February's Cost column
        let (r, k, i) = *state(h).unwrap().chart.spots().iter().find(|(_, k, i)| (*k, *i) == (1, 1)).unwrap();
        let (x, y) = (((r.left + r.right) / 2.0) as i32, ((r.top + r.bottom) / 2.0) as i32);
        send(h, wm::WM_LBUTTONDOWN, 1, lp(x, y));
        send(h, wm::WM_LBUTTONUP, 0, lp(x, y));
        assert_eq!(take(), [(9, events::POINT_CLICKED, k, i)]);
        // dragged across: zoomed; a double-click: all again
        let p = state(h).unwrap().chart.plot_rect();
        send(h, wm::WM_LBUTTONDOWN, 1, lp(p.left as i32 + 4, y));
        send(h, wm::WM_MOUSEMOVE, 1, lp((p.left + (p.right - p.left) * 0.6) as i32, y));
        send(h, wm::WM_LBUTTONUP, 0, lp((p.left + (p.right - p.left) * 0.6) as i32, y));
        assert_eq!(take(), [(9, events::ZOOM_CHANGED, 0, 0)]);
        send(h, wm::WM_LBUTTONDBLCLK, 1, lp(x, y));
        assert_eq!(take(), [(9, events::ZOOM_CHANGED, 0, 0)]);
        // a name in the legend
        let _ = pixels(h, 600, 300);
        let (r, k) = state(h).unwrap().chart.legend_places()[1];
        send(h, wm::WM_LBUTTONDOWN, 1, lp(r.left as i32 + 2, ((r.top + r.bottom) / 2.0) as i32));
        send(h, wm::WM_LBUTTONUP, 0, lp(r.left as i32 + 2, ((r.top + r.bottom) / 2.0) as i32));
        assert_eq!(take(), [(9, events::SERIES_TOGGLED, k, 0)]);
        assert!(!series_shown(h, k));
        // code's own changes are not the user's: nothing told
        zoom_to(h, 0.0, 1.0);
        reset_zoom(h);
        assert!(take().is_empty());
        unsafe {
            let _ = wm::DestroyWindow(form);
        }
    }

    /// The picture as PNG and SVG and the table as CSV, written where asked.
    #[test]
    fn a_chart_is_saved_as_png_svg_and_csv() {
        let (host, h) = a_chart(30);
        set_title(h, "Wind <&> ลม");
        let dir = std::env::temp_dir().join(format!("phai-chart-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let png = dir.join("wind.png");
        #[cfg(feature = "shot")]
        {
            export_png(h, &png).unwrap();
            let bytes = std::fs::read(&png).unwrap();
            assert_eq!(&bytes[1..4], b"PNG");
            assert!(bytes.len() > 2000, "{}", bytes.len());
        }
        #[cfg(not(feature = "shot"))]
        {
            assert_eq!(export_png(h, &png).unwrap_err().kind(), std::io::ErrorKind::Unsupported);
            assert!(!png.exists(), "no file without shot");
        }
        let svg_path = dir.join("wind.svg");
        export_svg(h, &svg_path).unwrap();
        let svg = std::fs::read_to_string(&svg_path).unwrap();
        assert!(svg.starts_with("<svg") && svg.contains("Wind &lt;&amp;&gt; ลม") && svg.contains("<polyline"), "{}", &svg[..svg.len().min(400)]);
        let csv_path = dir.join("wind.csv");
        export_csv(h, &csv_path).unwrap();
        let csv = std::fs::read_to_string(&csv_path).unwrap();
        assert!(csv.starts_with("\u{feff}Time,Speed,Gust\n00:00,0,0\n"), "{csv}");
        // a picture in memory, as large as asked
        let px = pixels(h, 320, 200);
        assert_eq!(px.len(), 320 * 200 * 4);
        let _ = std::fs::remove_dir_all(&dir);
        unsafe {
            let _ = wm::DestroyWindow(host);
        }
    }
}
