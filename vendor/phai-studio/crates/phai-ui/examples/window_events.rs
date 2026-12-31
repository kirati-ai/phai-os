//! What a drawn program's window hears, printed line by line: a frameless window with a text box, a top row
//! it is moved by and a list of shapes the pointer takes over it (docs/events.md is checked with it, on Phai
//! Desktop and on Windows). A picture of nothing: a tool for tests.
//!
//!   cargo build -p phai-ui --example window_events --no-default-features --features drawn --target x86_64-unknown-linux-musl

use phai_surface::{Control, Cursor, Form, Live, Painter, Rect};
use phai_ui::drawn::{run, Pointer, Program};

static FORM: Form<'static> = Form { name: "WindowEvents", title: "window_events", size: [600, 400], controls: &[] };

struct Hears {
    live: Live,
    area: Rect,
    draws: u32,
    said: std::time::Instant,
}

impl Program for Hears {
    fn form(&self) -> &Form<'static> {
        &FORM
    }
    fn live(&self) -> &Live {
        &self.live
    }
    fn live_mut(&mut self) -> &mut Live {
        &mut self.live
    }
    fn clicked(&mut self, _c: &Control<'static>) {}
    fn frameless(&self) -> bool {
        true
    }
    fn drag_rects(&self, area: Rect) -> Vec<Rect> {
        vec![Rect::new(0, 0, area.w, 40)]
    }
    /// The left half: the I-beam; the right: a hand; the bottom quarter: none.
    fn cursor(&self, x: i32, y: i32) -> Option<Cursor> {
        Some(match (x, y) {
            (_, y) if y < 40 => Cursor::Default,
            (_, y) if y > self.area.h * 3 / 4 => Cursor::None,
            (x, _) if x < self.area.w / 2 => Cursor::Text,
            _ => Cursor::Pointer,
        })
    }
    fn paint(&mut self, _p: &mut dyn Painter, area: Rect) {
        if (area.w, area.h) != (self.area.w, self.area.h) {
            println!("size {} {}", area.w, area.h);
        }
        self.area = area;
        self.draws += 1;
    }
    fn pointer(&mut self, p: Pointer) -> bool {
        match p {
            Pointer::Wheel(_, _, dx, dy) => println!("wheel {dx} {dy}"),
            Pointer::Move(..) => {}
            p => println!("{p:?}"),
        }
        true
    }
    fn closing(&mut self) {
        println!("closing");
    }
    /// Always moving: how often it is drawn tells whether an unseen window is drawn.
    fn busy(&self) -> bool {
        true
    }
    fn tick(&mut self) -> bool {
        if self.said.elapsed().as_millis() >= 1000 {
            println!("drawn {} a second", self.draws);
            #[cfg(not(windows))]
            {
                let d = phai_ui::device::now();
                println!("device {:?} x{:?} touch {:?} dark {:?} seen {:?}", d.screen, d.pixel_ratio, d.touch, d.dark, d.visible);
            }
            (self.draws, self.said) = (0, std::time::Instant::now());
        }
        true
    }
}

fn main() -> std::io::Result<()> {
    run("window_events", "window_events", &mut Hears { live: Live::default(), area: Rect::new(0, 0, 0, 0), draws: 0, said: std::time::Instant::now() })
}
