//! Where a grid's time goes when rows go in: the same rows put into a bare Windows list, into
//! phai-ui's list (its frame and grid lines), and into a grid (its own handling and its
//! parent's). `BENCH_ROWS=20000 cargo run --release -p phai-ui --example bench_list_layers`.

use phai_ui::win;
use std::time::Instant;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Controls as cc;
use windows::Win32::UI::WindowsAndMessaging as wm;

extern "system" fn proc_(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    win::def(h, msg, w, l)
}

fn put(h: HWND, rows: &[Vec<String>]) -> f64 {
    let t = Instant::now();
    unsafe {
        wm::SendMessageW(h, wm::WM_SETREDRAW, Some(WPARAM(0)), None);
        wm::SendMessageW(h, 0x102F, Some(WPARAM(rows.len())), Some(LPARAM(2)));
        let mut text: Vec<u16> = Vec::new();
        for (r, cells) in rows.iter().enumerate() {
            for (i, c) in cells.iter().enumerate() {
                text.clear();
                text.extend(c.encode_utf16());
                text.push(0);
                let item = cc::LVITEMW { mask: cc::LVIF_TEXT, iItem: r as i32, iSubItem: i as i32, pszText: windows::core::PWSTR(text.as_mut_ptr()), ..Default::default() };
                wm::SendMessageW(h, if i == 0 { cc::LVM_INSERTITEMW } else { cc::LVM_SETITEMW }, None, Some(LPARAM(&item as *const _ as isize)));
            }
        }
        wm::SendMessageW(h, wm::WM_SETREDRAW, Some(WPARAM(1)), None);
    }
    t.elapsed().as_secs_f64() * 1000.0
}

fn main() {
    let n: usize = std::env::var("BENCH_ROWS").ok().and_then(|v| v.parse().ok()).unwrap_or(20_000);
    win::init();
    let class = win::register("PhaiBenchLayers", Some(proc_), None);
    let title = win::wide("List layers");
    let rows: Vec<Vec<String>> = (0..n).map(|i| (0..6).map(|c| format!("cell {i} {c}")).collect()).collect();
    let cols: Vec<(&str, i32)> = (0..6).map(|_| ("Column", 100)).collect();
    unsafe {
        let h = wm::CreateWindowExW(Default::default(), windows::core::PCWSTR(class.as_ptr()), windows::core::PCWSTR(title.as_ptr()), wm::WS_OVERLAPPEDWINDOW | wm::WS_VISIBLE, 40, 40, 900, 600, None, None, Some(win::instance()), None).unwrap_or_default();
        let font = win::font(h, 0, false);
        let cls = win::wide("SysListView32");
        let bare = wm::CreateWindowExW(Default::default(), windows::core::PCWSTR(cls.as_ptr()), None, wm::WS_CHILD | wm::WS_VISIBLE | wm::WINDOW_STYLE(1), 0, 0, 800, 500, Some(h), None, Some(win::instance()), None).unwrap_or_default();
        for (i, (c, w)) in cols.iter().enumerate() {
            let mut t = win::wide(c);
            let col = cc::LVCOLUMNW { mask: cc::LVCF_TEXT | cc::LVCF_WIDTH, cx: *w, pszText: windows::core::PWSTR(t.as_mut_ptr()), ..Default::default() };
            wm::SendMessageW(bare, cc::LVM_INSERTCOLUMNW, Some(WPARAM(i)), Some(LPARAM(&col as *const _ as isize)));
        }
        let a = put(bare, &rows);
        let _ = wm::DestroyWindow(bare);
        let list = win::list(h, 11, font, &cols);
        win::move_to(list, 0, 0, 800, 500);
        win::grid_lines(list);
        let b = put(list, &rows);
        let _ = wm::DestroyWindow(list);
        let grid = phai_ui::grid::grid(h, 12, font, &cols);
        win::move_to(grid, 0, 0, 800, 500);
        let c = put(grid, &rows);
        println!("rows {n}: bare list {a:.0} ms | phai list {b:.0} ms | grid {c:.0} ms");
        let _ = wm::DestroyWindow(h);
    }
}
