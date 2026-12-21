//! The numbers of a control's events (`events` on Windows): what the code Phai Studio writes and
//! phai-form's tables name, the same on every system, so a form's code is written on Linux as on Windows.

pub const ENTER: u16 = 1;
pub const LEAVE: u16 = 2;
pub const KEY_DOWN: u16 = 3;
pub const KEY_UP: u16 = 4;
pub const KEY_PRESS: u16 = 5;
pub const MOUSE_ENTER: u16 = 6;
pub const MOUSE_LEAVE: u16 = 7;
pub const MOUSE_DOWN: u16 = 8;
pub const MOUSE_UP: u16 = 9;
pub const MOUSE_MOVE: u16 = 10;
pub const CLICK: u16 = 11;
pub const DOUBLE_CLICK: u16 = 12;
pub const RESIZE: u16 = 13;
pub const DRAG_DROP: u16 = 14;
/// A PrintDocument's page to draw (`crate::print`).
pub const PRINT_PAGE: u16 = 15;
/// A BindingSource's current row changed (`crate::binding`).
pub const POSITION_CHANGED: u16 = 16;
/// A file dialog's Open or Save clicked: `events::FileOkEventArgs`.
pub const FILE_OK: u16 = 17;
/// A panel or picture the program draws itself: `paint::PaintEventArgs`.
pub const PAINT: u16 = 18;
/// The mouse wheel turned over a control: `events::MouseEventArgs::delta`.
pub const MOUSE_WHEEL: u16 = 19;
/// A grid's page chosen on its paging bar, when the program fills its pages
/// (`crate::grid::set_paged_by_program`): read `page()` and `page_size()`, fill, `set_total()`.
pub const PAGE_CHANGED: u16 = 20;
/// A chart's point, column or slice clicked: `events::PointEventArgs`.
pub const POINT_CLICKED: u16 = 21;
/// A chart zoomed in, moved along or shown all again by the user: read `zoomed()`.
pub const ZOOM_CHANGED: u16 = 22;
/// A chart's series hidden or shown by a click on its name in the legend: `events::ItemEventArgs`
/// `index` the series; `series_shown(index)` says which.
pub const SERIES_TOGGLED: u16 = 23;
