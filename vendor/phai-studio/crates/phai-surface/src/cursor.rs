//! The pointer's shape: the values of CSS's `cursor` property (CSS Basic User Interface Module
//! Level 4, section 5.1, "cursor"), so a web page's own shapes and a form's are one list. A text
//! box shows `text`, a link `pointer`; the program says what its own areas want
//! (phai-app's `Program::cursor`), and the window shows the system's shape for it.

/// A pointer shape, as CSS names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Cursor {
    /// No pointer shown.
    None,
    #[default]
    Default,
    /// A link: a hand.
    Pointer,
    ContextMenu,
    Help,
    /// Working, and the person may go on (an arrow with a wait sign).
    Progress,
    /// Working: wait.
    Wait,
    Cell,
    Crosshair,
    /// Text that can be chosen or typed: an I-beam.
    Text,
    VerticalText,
    Alias,
    Copy,
    Move,
    NoDrop,
    NotAllowed,
    Grab,
    Grabbing,
    EResize,
    NResize,
    NeResize,
    NwResize,
    SResize,
    SeResize,
    SwResize,
    WResize,
    EwResize,
    NsResize,
    NeswResize,
    NwseResize,
    ColResize,
    RowResize,
    AllScroll,
    ZoomIn,
    ZoomOut,
}

impl Cursor {
    /// Every shape, in the order CSS lists them.
    pub const ALL: [Cursor; 35] = [
        Cursor::None, Cursor::Default, Cursor::Pointer, Cursor::ContextMenu, Cursor::Help, Cursor::Progress, Cursor::Wait, Cursor::Cell, Cursor::Crosshair,
        Cursor::Text, Cursor::VerticalText, Cursor::Alias, Cursor::Copy, Cursor::Move, Cursor::NoDrop, Cursor::NotAllowed, Cursor::Grab, Cursor::Grabbing,
        Cursor::EResize, Cursor::NResize, Cursor::NeResize, Cursor::NwResize, Cursor::SResize, Cursor::SeResize, Cursor::SwResize, Cursor::WResize,
        Cursor::EwResize, Cursor::NsResize, Cursor::NeswResize, Cursor::NwseResize, Cursor::ColResize, Cursor::RowResize, Cursor::AllScroll, Cursor::ZoomIn,
        Cursor::ZoomOut,
    ];

    /// Its CSS keyword.
    pub fn css(self) -> &'static str {
        use Cursor::*;
        match self {
            None => "none",
            Default => "default",
            Pointer => "pointer",
            ContextMenu => "context-menu",
            Help => "help",
            Progress => "progress",
            Wait => "wait",
            Cell => "cell",
            Crosshair => "crosshair",
            Text => "text",
            VerticalText => "vertical-text",
            Alias => "alias",
            Copy => "copy",
            Move => "move",
            NoDrop => "no-drop",
            NotAllowed => "not-allowed",
            Grab => "grab",
            Grabbing => "grabbing",
            EResize => "e-resize",
            NResize => "n-resize",
            NeResize => "ne-resize",
            NwResize => "nw-resize",
            SResize => "s-resize",
            SeResize => "se-resize",
            SwResize => "sw-resize",
            WResize => "w-resize",
            EwResize => "ew-resize",
            NsResize => "ns-resize",
            NeswResize => "nesw-resize",
            NwseResize => "nwse-resize",
            ColResize => "col-resize",
            RowResize => "row-resize",
            AllScroll => "all-scroll",
            ZoomIn => "zoom-in",
            ZoomOut => "zoom-out",
        }
    }

    /// The shape a CSS keyword names (`auto` is the default's).
    pub fn from_css(s: &str) -> Option<Cursor> {
        let s = s.trim();
        if s == "auto" {
            return Some(Cursor::Default);
        }
        Cursor::ALL.into_iter().find(|c| c.css() == s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn css_names_go_both_ways() {
        for c in Cursor::ALL {
            assert_eq!(Cursor::from_css(c.css()), Some(c));
        }
        assert_eq!(Cursor::from_css("pointer"), Some(Cursor::Pointer), "a link's hand");
        assert_eq!(Cursor::from_css("auto"), Some(Cursor::Default));
        assert_eq!(Cursor::from_css("hand"), None, "IE's old word is not CSS");
        let distinct: std::collections::HashSet<&str> = Cursor::ALL.iter().map(|c| c.css()).collect();
        assert_eq!(distinct.len(), 35, "CSS 4 has 35 keywords besides auto");
    }
}
