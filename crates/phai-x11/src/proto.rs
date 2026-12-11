//! The X11 core protocol's encoding (X Window System Protocol, X11R7, Appendix B "Protocol
//! Encoding"), little-endian (byte order `'l'`), with no I/O: requests are appended to a byte
//! buffer, the setup reply and the server's 32-byte messages are parsed from bytes.
//!
//! Every function here is checked byte for byte against the encoding in `tests`.

/// Predefined atoms (Appendix B, "Predefined Atoms"): fixed numbers, never interned.
pub mod atom {
    pub const PRIMARY: u32 = 1;
    pub const ATOM: u32 = 4;
    pub const CARDINAL: u32 = 6;
    pub const INTEGER: u32 = 19;
    pub const STRING: u32 = 31;
    pub const WINDOW: u32 = 33;
    pub const WM_HINTS: u32 = 35;
    pub const WM_ICON_NAME: u32 = 37;
    pub const WM_NAME: u32 = 39;
    pub const WM_NORMAL_HINTS: u32 = 40;
    pub const WM_SIZE_HINTS: u32 = 41;
    pub const WM_CLASS: u32 = 67;
    pub const WM_TRANSIENT_FOR: u32 = 68;
    /// The last predefined atom; interned atoms are larger.
    pub const LAST_PREDEFINED: u32 = 68;
}

/// Event masks (SETofEVENT).
pub mod mask {
    pub const KEY_PRESS: u32 = 0x0000_0001;
    pub const STRUCTURE_NOTIFY: u32 = 0x0002_0000;
    pub const SUBSTRUCTURE_NOTIFY: u32 = 0x0008_0000;
    pub const SUBSTRUCTURE_REDIRECT: u32 = 0x0010_0000;
    pub const FOCUS_CHANGE: u32 = 0x0020_0000;
    pub const PROPERTY_CHANGE: u32 = 0x0040_0000;
}

/// Window attribute bits of CreateWindow's and ChangeWindowAttributes' value-mask.
pub mod cw {
    pub const BACK_PIXEL: u32 = 0x0000_0002;
    pub const BORDER_PIXEL: u32 = 0x0000_0008;
    pub const OVERRIDE_REDIRECT: u32 = 0x0000_0200;
    pub const EVENT_MASK: u32 = 0x0000_0800;
    pub const COLORMAP: u32 = 0x0000_2000;
}

/// ConfigureWindow's value-mask bits (also ConfigureRequest's value-mask).
pub mod config {
    pub const X: u16 = 0x01;
    pub const Y: u16 = 0x02;
    pub const WIDTH: u16 = 0x04;
    pub const HEIGHT: u16 = 0x08;
    pub const BORDER_WIDTH: u16 = 0x10;
    pub const SIBLING: u16 = 0x20;
    pub const STACK_MODE: u16 = 0x40;
    /// stack-mode Above.
    pub const ABOVE: u32 = 0;
}

/// Request opcodes used here.
pub mod op {
    pub const CREATE_WINDOW: u8 = 1;
    pub const CHANGE_WINDOW_ATTRIBUTES: u8 = 2;
    pub const GET_WINDOW_ATTRIBUTES: u8 = 3;
    pub const DESTROY_WINDOW: u8 = 4;
    pub const MAP_WINDOW: u8 = 8;
    pub const UNMAP_WINDOW: u8 = 10;
    pub const CONFIGURE_WINDOW: u8 = 12;
    pub const GET_GEOMETRY: u8 = 14;
    pub const QUERY_TREE: u8 = 15;
    pub const INTERN_ATOM: u8 = 16;
    pub const GET_ATOM_NAME: u8 = 17;
    pub const CHANGE_PROPERTY: u8 = 18;
    pub const DELETE_PROPERTY: u8 = 19;
    pub const GET_PROPERTY: u8 = 20;
    pub const SET_SELECTION_OWNER: u8 = 22;
    pub const GET_SELECTION_OWNER: u8 = 23;
    pub const CONVERT_SELECTION: u8 = 24;
    pub const SEND_EVENT: u8 = 25;
    pub const SET_INPUT_FOCUS: u8 = 42;
    pub const GET_INPUT_FOCUS: u8 = 43;
    pub const QUERY_EXTENSION: u8 = 98;
    pub const KILL_CLIENT: u8 = 113;
    pub const GRAB_SERVER: u8 = 36;
    pub const UNGRAB_SERVER: u8 = 37;
}

/// The Composite extension's requests (its minor opcodes; the major one is the server's, from
/// QueryExtension), from the Composite Extension's protocol, version 0.4.
pub mod composite {
    pub const NAME: &str = "Composite";
    pub const QUERY_VERSION: u8 = 0;
    pub const REDIRECT_SUBWINDOWS: u8 = 2;
    /// CompositeRedirectManual: the windows' pictures are kept off the screen for whoever
    /// redirected them (Xwayland gives each a wl_surface only then).
    pub const MANUAL: u8 = 1;
}

/// The X-Resource extension (its protocol, version 1.2): who the server's clients are.
pub mod xres {
    pub const NAME: &str = "X-Resource";
    pub const QUERY_CLIENTS: u8 = 1;
}

/// XResQueryClients.
pub fn xres_query_clients(b: &mut Vec<u8>, major_opcode: u8) {
    header(b, major_opcode, xres::QUERY_CLIENTS, 1);
}

/// The XFIXES extension's selection tracking (the XFIXES protocol, version 1 and later).
pub mod xfixes {
    pub const NAME: &str = "XFIXES";
    pub const QUERY_VERSION: u8 = 0;
    pub const SELECT_SELECTION_INPUT: u8 = 2;
    /// SelectSelectionInput's event-mask bits.
    pub const SET_SELECTION_OWNER: u32 = 1;
    pub const SELECTION_WINDOW_DESTROY: u32 = 2;
    pub const SELECTION_CLIENT_CLOSE: u32 = 4;
    /// XFixesSelectionNotify's code is the extension's first event plus this.
    pub const SELECTION_NOTIFY: u8 = 0;
}

/// XFixesQueryVersion: the version this client speaks (it must come before other XFIXES
/// requests).
pub fn xfixes_query_version(b: &mut Vec<u8>, major_opcode: u8, major: u32, minor: u32) {
    header(b, major_opcode, xfixes::QUERY_VERSION, 3);
    put32(b, major);
    put32(b, minor);
}

/// XFixesSelectSelectionInput: XFixesSelectionNotify events about `selection`, sent to the
/// client with `window` in them (`event_mask`: bits of [`xfixes`]).
pub fn xfixes_select_selection_input(b: &mut Vec<u8>, major_opcode: u8, window: u32, selection: u32, event_mask: u32) {
    header(b, major_opcode, xfixes::SELECT_SELECTION_INPUT, 4);
    put32(b, window);
    put32(b, selection);
    put32(b, event_mask);
}

/// GetAtomName (opcode 17).
pub fn get_atom_name(b: &mut Vec<u8>, atom: u32) {
    one_resource(b, op::GET_ATOM_NAME, atom);
}

/// GetSelectionOwner (opcode 23).
pub fn get_selection_owner(b: &mut Vec<u8>, selection: u32) {
    one_resource(b, op::GET_SELECTION_OWNER, selection);
}

/// ConvertSelection (opcode 24). `property` 0 is None; `time` 0 is CurrentTime.
pub fn convert_selection(b: &mut Vec<u8>, requestor: u32, selection: u32, target: u32, property: u32, time: u32) {
    header(b, op::CONVERT_SELECTION, 0, 6);
    put32(b, requestor);
    put32(b, selection);
    put32(b, target);
    put32(b, property);
    put32(b, time);
}

/// A SelectionNotify event (code 31), for SendEvent to a requestor (`property` 0: refused).
pub fn selection_notify(time: u32, requestor: u32, selection: u32, target: u32, property: u32) -> [u8; 32] {
    let mut e = [0u8; 32];
    e[0] = code::SELECTION_NOTIFY;
    e[4..8].copy_from_slice(&time.to_le_bytes());
    e[8..12].copy_from_slice(&requestor.to_le_bytes());
    e[12..16].copy_from_slice(&selection.to_le_bytes());
    e[16..20].copy_from_slice(&target.to_le_bytes());
    e[20..24].copy_from_slice(&property.to_le_bytes());
    e
}

/// QueryExtension (the extension's name, at most 255 bytes kept).
pub fn query_extension(b: &mut Vec<u8>, name: &[u8]) {
    let name = &name[..name.len().min(255)];
    let p = pad4(name.len());
    header(b, op::QUERY_EXTENSION, 0, (2 + (name.len() + p) / 4) as u16);
    put16(b, name.len() as u16);
    put16(b, 0);
    b.extend_from_slice(name);
    b.extend(std::iter::repeat_n(0, p));
}

/// CompositeQueryVersion: the version this client speaks (the server answers with its own).
pub fn composite_query_version(b: &mut Vec<u8>, major_opcode: u8, major: u32, minor: u32) {
    header(b, major_opcode, composite::QUERY_VERSION, 3);
    put32(b, major);
    put32(b, minor);
}

/// CompositeRedirectSubwindows: every child of `window`, now and later, redirected (`update`:
/// [`composite::MANUAL`] or automatic 0).
pub fn composite_redirect_subwindows(b: &mut Vec<u8>, major_opcode: u8, window: u32, update: u8) {
    header(b, major_opcode, composite::REDIRECT_SUBWINDOWS, 3);
    put32(b, window);
    b.extend_from_slice(&[update, 0, 0, 0]);
}

/// Core event codes (Appendix B, "Events"); 2 to 34 are the 33 core events.
pub mod code {
    pub const KEY_PRESS: u8 = 2;
    pub const FOCUS_IN: u8 = 9;
    pub const FOCUS_OUT: u8 = 10;
    pub const KEYMAP_NOTIFY: u8 = 11;
    pub const CREATE_NOTIFY: u8 = 16;
    pub const DESTROY_NOTIFY: u8 = 17;
    pub const UNMAP_NOTIFY: u8 = 18;
    pub const MAP_NOTIFY: u8 = 19;
    pub const MAP_REQUEST: u8 = 20;
    pub const REPARENT_NOTIFY: u8 = 21;
    pub const CONFIGURE_NOTIFY: u8 = 22;
    pub const CONFIGURE_REQUEST: u8 = 23;
    pub const PROPERTY_NOTIFY: u8 = 28;
    pub const SELECTION_CLEAR: u8 = 29;
    pub const SELECTION_REQUEST: u8 = 30;
    pub const SELECTION_NOTIFY: u8 = 31;
    pub const CLIENT_MESSAGE: u8 = 33;
    pub const MAPPING_NOTIFY: u8 = 34;
    /// GenericEvent (X Generic Event Extension): longer than 32 bytes, read only to stay in step.
    pub const GENERIC: u8 = 35;
}

/// Error codes (Appendix B, "Errors").
pub mod err {
    pub const REQUEST: u8 = 1;
    pub const VALUE: u8 = 2;
    pub const WINDOW: u8 = 3;
    pub const ATOM: u8 = 5;
    pub const MATCH: u8 = 8;
    pub const DRAWABLE: u8 = 9;
    pub const ACCESS: u8 = 10;
    pub const ALLOC: u8 = 11;
    pub const ID_CHOICE: u8 = 14;
    pub const LENGTH: u8 = 16;
}

pub(crate) fn pad4(n: usize) -> usize {
    (4 - n % 4) % 4
}

fn put16(b: &mut Vec<u8>, v: u16) {
    b.extend_from_slice(&v.to_le_bytes());
}
fn put32(b: &mut Vec<u8>, v: u32) {
    b.extend_from_slice(&v.to_le_bytes());
}
pub(crate) fn get16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
pub(crate) fn get32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
fn geti16(b: &[u8], at: usize) -> i16 {
    get16(b, at) as i16
}

/// The 4-byte request header: opcode, a data byte, the length in 4-byte units.
fn header(b: &mut Vec<u8>, opcode: u8, data: u8, units: u16) {
    b.push(opcode);
    b.push(data);
    put16(b, units);
}

/// Sorts `(bit, value)` pairs by bit and returns the mask and the values in mask order, as
/// LISTofVALUE wants them. A bit given twice keeps its last value.
fn value_list(values: &[(u32, u32)]) -> (u32, Vec<u32>) {
    let mut v: Vec<(u32, u32)> = values.to_vec();
    v.sort_by_key(|&(bit, _)| bit);
    let mut mask = 0;
    let mut out: Vec<u32> = Vec::with_capacity(v.len());
    for (bit, val) in v {
        if mask & bit != 0 {
            *out.last_mut().unwrap() = val;
        } else {
            mask |= bit;
            out.push(val);
        }
    }
    (mask, out)
}

/// The connection setup request: byte order `'l'`, protocol 11.0, no authorization (12 bytes).
pub fn setup_request(b: &mut Vec<u8>) {
    b.push(b'l');
    b.push(0);
    put16(b, 11);
    put16(b, 0);
    put16(b, 0); // authorization-protocol-name length
    put16(b, 0); // authorization-protocol-data length
    put16(b, 0);
}

/// CreateWindow (opcode 1). `class`: 0 CopyFromParent, 1 InputOutput, 2 InputOnly.
#[allow(clippy::too_many_arguments)]
pub fn create_window(
    b: &mut Vec<u8>,
    depth: u8,
    wid: u32,
    parent: u32,
    x: i16,
    y: i16,
    w: u16,
    h: u16,
    border: u16,
    class: u16,
    visual: u32,
    values: &[(u32, u32)],
) {
    let (mask, vals) = value_list(values);
    header(b, op::CREATE_WINDOW, depth, 8 + vals.len() as u16);
    put32(b, wid);
    put32(b, parent);
    put16(b, x as u16);
    put16(b, y as u16);
    put16(b, w);
    put16(b, h);
    put16(b, border);
    put16(b, class);
    put32(b, visual);
    put32(b, mask);
    for v in vals {
        put32(b, v);
    }
}

/// ChangeWindowAttributes (opcode 2).
pub fn change_window_attributes(b: &mut Vec<u8>, window: u32, values: &[(u32, u32)]) {
    let (mask, vals) = value_list(values);
    header(b, op::CHANGE_WINDOW_ATTRIBUTES, 0, 3 + vals.len() as u16);
    put32(b, window);
    put32(b, mask);
    for v in vals {
        put32(b, v);
    }
}

/// A request of one resource and nothing else (length 2): GetWindowAttributes, DestroyWindow,
/// MapWindow, UnmapWindow, GetGeometry, QueryTree, KillClient.
pub fn one_resource(b: &mut Vec<u8>, opcode: u8, id: u32) {
    header(b, opcode, 0, 2);
    put32(b, id);
}

/// ConfigureWindow (opcode 12). Values are `(bit, value)` with bits from [`config`]; INT16
/// values (x, y) are given sign-extended.
pub fn configure_window(b: &mut Vec<u8>, window: u32, values: &[(u16, u32)]) {
    let wide: Vec<(u32, u32)> = values.iter().map(|&(m, v)| (u32::from(m), v)).collect();
    let (mask, vals) = value_list(&wide);
    header(b, op::CONFIGURE_WINDOW, 0, 3 + vals.len() as u16);
    put32(b, window);
    put16(b, mask as u16);
    put16(b, 0);
    for v in vals {
        put32(b, v);
    }
}

/// The longest atom name sent (the protocol allows 65535; no name of ours comes near).
pub const MAX_ATOM_NAME: usize = 1024;

/// InternAtom (opcode 16). Names longer than [`MAX_ATOM_NAME`] are cut there.
pub fn intern_atom(b: &mut Vec<u8>, only_if_exists: bool, name: &[u8]) {
    let name = &name[..name.len().min(MAX_ATOM_NAME)];
    let p = pad4(name.len());
    header(b, op::INTERN_ATOM, only_if_exists as u8, (2 + (name.len() + p) / 4) as u16);
    put16(b, name.len() as u16);
    put16(b, 0);
    b.extend_from_slice(name);
    b.extend(std::iter::repeat_n(0, p));
}

/// ChangeProperty's mode.
pub const PROP_MODE_REPLACE: u8 = 0;

/// ChangeProperty (opcode 18). `data` is whole units of `format` (8, 16 or 32) bits; a
/// trailing part of a unit is left out. The caller keeps the request under the server's
/// maximum request length (see `Conn::change_property`).
#[allow(clippy::too_many_arguments)]
pub fn change_property(
    b: &mut Vec<u8>,
    mode: u8,
    window: u32,
    property: u32,
    kind: u32,
    format: u8,
    data: &[u8],
) {
    let unit = match format {
        16 => 2,
        32 => 4,
        _ => 1,
    };
    let format = unit as u8 * 8;
    let data = &data[..data.len() - data.len() % unit];
    let p = pad4(data.len());
    header(b, op::CHANGE_PROPERTY, mode, (6 + (data.len() + p) / 4) as u16);
    put32(b, window);
    put32(b, property);
    put32(b, kind);
    b.push(format);
    b.extend_from_slice(&[0, 0, 0]);
    put32(b, (data.len() / unit) as u32);
    b.extend_from_slice(data);
    b.extend(std::iter::repeat_n(0, p));
}

/// DeleteProperty (opcode 19).
pub fn delete_property(b: &mut Vec<u8>, window: u32, property: u32) {
    header(b, op::DELETE_PROPERTY, 0, 3);
    put32(b, window);
    put32(b, property);
}

/// GetProperty (opcode 20). `kind` 0 is AnyPropertyType; offset and length in 4-byte units.
pub fn get_property(
    b: &mut Vec<u8>,
    delete: bool,
    window: u32,
    property: u32,
    kind: u32,
    long_offset: u32,
    long_length: u32,
) {
    header(b, op::GET_PROPERTY, delete as u8, 6);
    put32(b, window);
    put32(b, property);
    put32(b, kind);
    put32(b, long_offset);
    put32(b, long_length);
}

/// SetSelectionOwner (opcode 22). `time` 0 is CurrentTime.
pub fn set_selection_owner(b: &mut Vec<u8>, owner: u32, selection: u32, time: u32) {
    header(b, op::SET_SELECTION_OWNER, 0, 4);
    put32(b, owner);
    put32(b, selection);
    put32(b, time);
}

/// SendEvent (opcode 25): 32 bytes of event (its code's top bit is set by the server).
pub fn send_event(b: &mut Vec<u8>, propagate: bool, destination: u32, event_mask: u32, ev: &[u8; 32]) {
    header(b, op::SEND_EVENT, propagate as u8, 11);
    put32(b, destination);
    put32(b, event_mask);
    b.extend_from_slice(ev);
}

/// SetInputFocus's revert-to.
pub const REVERT_NONE: u8 = 0;
pub const REVERT_POINTER_ROOT: u8 = 1;

/// SetInputFocus (opcode 42). `focus` 0 is None, 1 PointerRoot; `time` 0 is CurrentTime.
pub fn set_input_focus(b: &mut Vec<u8>, revert_to: u8, focus: u32, time: u32) {
    header(b, op::SET_INPUT_FOCUS, revert_to, 3);
    put32(b, focus);
    put32(b, time);
}

/// GetInputFocus (opcode 43): no arguments; the cheapest round trip.
/// GrabServer or UngrabServer (no arguments; X11 protocol, requests 36 and 37).
pub fn grab_server(b: &mut Vec<u8>, grab: bool) {
    header(b, if grab { op::GRAB_SERVER } else { op::UNGRAB_SERVER }, 0, 1);
}

pub fn get_input_focus(b: &mut Vec<u8>) {
    header(b, op::GET_INPUT_FOCUS, 0, 1);
}

/// A ClientMessage event (code 33) of format 32, for SendEvent.
pub fn client_message(window: u32, kind: u32, data: [u32; 5]) -> [u8; 32] {
    let mut e = [0u8; 32];
    e[0] = code::CLIENT_MESSAGE;
    e[1] = 32;
    e[4..8].copy_from_slice(&window.to_le_bytes());
    e[8..12].copy_from_slice(&kind.to_le_bytes());
    for (i, d) in data.iter().enumerate() {
        e[12 + i * 4..16 + i * 4].copy_from_slice(&d.to_le_bytes());
    }
    e
}

/// A ConfigureNotify event (code 22), for the synthetic one ICCCM 4.1.5 asks of the window
/// manager: event = window = the client window, above-sibling None, root coordinates.
pub fn configure_notify(window: u32, x: i16, y: i16, w: u16, h: u16, border: u16) -> [u8; 32] {
    let mut e = [0u8; 32];
    e[0] = code::CONFIGURE_NOTIFY;
    e[4..8].copy_from_slice(&window.to_le_bytes());
    e[8..12].copy_from_slice(&window.to_le_bytes());
    // above-sibling None (12..16)
    e[16..18].copy_from_slice(&x.to_le_bytes());
    e[18..20].copy_from_slice(&y.to_le_bytes());
    e[20..22].copy_from_slice(&w.to_le_bytes());
    e[22..24].copy_from_slice(&h.to_le_bytes());
    e[24..26].copy_from_slice(&border.to_le_bytes());
    e
}

// ---------------------------------------------------------------------------------------------
// The setup reply

/// What the setup reply says, for the first screen (Xwayland has one).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Setup {
    pub protocol_major: u16,
    pub protocol_minor: u16,
    pub release: u32,
    pub resource_id_base: u32,
    pub resource_id_mask: u32,
    /// In 4-byte units (65535 at most without BIG-REQUESTS).
    pub max_request_length: u16,
    pub vendor: String,
    pub min_keycode: u8,
    pub max_keycode: u8,
    pub screens: u8,
    pub root: u32,
    pub default_colormap: u32,
    pub white_pixel: u32,
    pub black_pixel: u32,
    pub width: u16,
    pub height: u16,
    pub width_mm: u16,
    pub height_mm: u16,
    pub root_visual: u32,
    pub root_depth: u8,
}

/// How a setup reply ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupReply {
    Success(Setup),
    /// Failed (0) or Authenticate (2), with the server's reason.
    Refused(String),
}

/// The total length of the setup reply whose first 8 bytes are `head`.
pub fn setup_reply_len(head: &[u8; 8]) -> usize {
    8 + 4 * get16(head, 6) as usize
}

/// Parses a whole setup reply (`setup_reply_len` bytes). `None`: it does not hold together.
pub fn parse_setup_reply(b: &[u8]) -> Option<SetupReply> {
    if b.len() < 8 {
        return None;
    }
    match b[0] {
        1 => {}
        0 => {
            let n = (b[1] as usize).min(b.len() - 8);
            return Some(SetupReply::Refused(latin1(&b[8..8 + n])));
        }
        2 => {
            let n = (4 * get16(b, 6) as usize).min(b.len() - 8);
            let reason = latin1(&b[8..8 + n]);
            return Some(SetupReply::Refused(format!(
                "the server asks for authentication: {}",
                reason.trim_end_matches('\0')
            )));
        }
        _ => return None,
    }
    if b.len() < 40 {
        return None;
    }
    let mut s = Setup {
        protocol_major: get16(b, 2),
        protocol_minor: get16(b, 4),
        release: get32(b, 8),
        resource_id_base: get32(b, 12),
        resource_id_mask: get32(b, 16),
        max_request_length: get16(b, 26),
        screens: b[28],
        min_keycode: b[34],
        max_keycode: b[35],
        ..Setup::default()
    };
    let vendor_len = get16(b, 24) as usize;
    let formats = b[29] as usize;
    let mut at = 40 + vendor_len + pad4(vendor_len) + 8 * formats;
    if 40 + vendor_len > b.len() {
        return None;
    }
    s.vendor = latin1(&b[40..40 + vendor_len]);
    if s.screens == 0 || at + 40 > b.len() {
        return None;
    }
    s.root = get32(b, at);
    s.default_colormap = get32(b, at + 4);
    s.white_pixel = get32(b, at + 8);
    s.black_pixel = get32(b, at + 12);
    s.width = get16(b, at + 20);
    s.height = get16(b, at + 22);
    s.width_mm = get16(b, at + 24);
    s.height_mm = get16(b, at + 26);
    s.root_visual = get32(b, at + 32);
    s.root_depth = b[at + 38];
    // The depths of the first screen are walked only to check that the reply holds together.
    let depths = b[at + 39] as usize;
    at += 40;
    for _ in 0..depths {
        if at + 8 > b.len() {
            return None;
        }
        let visuals = get16(b, at + 2) as usize;
        at += 8 + 24 * visuals;
    }
    if at > b.len() || s.resource_id_mask == 0 {
        return None;
    }
    Some(SetupReply::Success(s))
}

fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

// ---------------------------------------------------------------------------------------------
// The server's messages

/// The length of the server message that starts with `head` (at least 8 bytes): 32 for errors
/// and events, 32 + 4 × length for replies and GenericEvents.
pub fn message_len(head: &[u8]) -> usize {
    match head[0] & 0x7f {
        1 if head[0] == 1 => 32 + 4 * get32(head, 4) as usize,
        code::GENERIC => 32 + 4 * get32(head, 4) as usize,
        _ => 32,
    }
}

/// An X error (Appendix B, "Errors").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XError {
    /// The full sequence number of the request it is about.
    pub seq: u64,
    pub code: u8,
    /// The bad resource id, atom or value.
    pub bad: u32,
    pub major: u8,
    pub minor: u16,
}

/// The core events the window manager reads; every other one is [`XEvent::Other`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XEvent {
    FocusIn { window: u32, detail: u8, mode: u8 },
    FocusOut { window: u32, detail: u8, mode: u8 },
    CreateNotify { parent: u32, window: u32, x: i16, y: i16, w: u16, h: u16, border: u16, override_redirect: bool },
    DestroyNotify { event: u32, window: u32 },
    UnmapNotify { event: u32, window: u32, from_configure: bool },
    MapNotify { event: u32, window: u32, override_redirect: bool },
    MapRequest { parent: u32, window: u32 },
    ReparentNotify { event: u32, window: u32, parent: u32, x: i16, y: i16, override_redirect: bool },
    ConfigureNotify { event: u32, window: u32, above: u32, x: i16, y: i16, w: u16, h: u16, border: u16, override_redirect: bool },
    ConfigureRequest { stack_mode: u8, parent: u32, window: u32, sibling: u32, x: i16, y: i16, w: u16, h: u16, border: u16, mask: u16 },
    PropertyNotify { window: u32, atom: u32, time: u32, deleted: bool },
    SelectionClear { time: u32, owner: u32, selection: u32 },
    SelectionRequest { time: u32, owner: u32, requestor: u32, selection: u32, target: u32, property: u32 },
    SelectionNotify { time: u32, requestor: u32, selection: u32, target: u32, property: u32 },
    /// `kind` is the message's type atom; `data` its 20 bytes (see [`XEvent::data32`]).
    ClientMessage { window: u32, format: u8, kind: u32, data: [u8; 20] },
    /// Any other event of the 33 core ones (and unknown codes), kept whole.
    Other { code: u8, raw: [u8; 32] },
    /// A GenericEvent (code 35) of an extension; read whole so the stream stays in step.
    Generic { extension: u8, evtype: u16, data: Vec<u8> },
}

impl XEvent {
    /// A ClientMessage's data as five CARD32 (format 32).
    pub fn data32(data: &[u8; 20]) -> [u32; 5] {
        let mut d = [0u32; 5];
        for (i, v) in d.iter_mut().enumerate() {
            *v = get32(data, i * 4);
        }
        d
    }
}

/// Parses one event (32 bytes, or a GenericEvent) whose code (top bit cleared) is `code`.
pub fn parse_event(m: &[u8]) -> XEvent {
    let c = m[0] & 0x7f;
    match c {
        code::FOCUS_IN | code::FOCUS_OUT => {
            let (window, detail, mode) = (get32(m, 4), m[1], m[8]);
            if c == code::FOCUS_IN {
                XEvent::FocusIn { window, detail, mode }
            } else {
                XEvent::FocusOut { window, detail, mode }
            }
        }
        code::CREATE_NOTIFY => XEvent::CreateNotify {
            parent: get32(m, 4),
            window: get32(m, 8),
            x: geti16(m, 12),
            y: geti16(m, 14),
            w: get16(m, 16),
            h: get16(m, 18),
            border: get16(m, 20),
            override_redirect: m[22] != 0,
        },
        code::DESTROY_NOTIFY => XEvent::DestroyNotify { event: get32(m, 4), window: get32(m, 8) },
        code::UNMAP_NOTIFY => XEvent::UnmapNotify { event: get32(m, 4), window: get32(m, 8), from_configure: m[12] != 0 },
        code::MAP_NOTIFY => XEvent::MapNotify { event: get32(m, 4), window: get32(m, 8), override_redirect: m[12] != 0 },
        code::MAP_REQUEST => XEvent::MapRequest { parent: get32(m, 4), window: get32(m, 8) },
        code::REPARENT_NOTIFY => XEvent::ReparentNotify {
            event: get32(m, 4),
            window: get32(m, 8),
            parent: get32(m, 12),
            x: geti16(m, 16),
            y: geti16(m, 18),
            override_redirect: m[20] != 0,
        },
        code::CONFIGURE_NOTIFY => XEvent::ConfigureNotify {
            event: get32(m, 4),
            window: get32(m, 8),
            above: get32(m, 12),
            x: geti16(m, 16),
            y: geti16(m, 18),
            w: get16(m, 20),
            h: get16(m, 22),
            border: get16(m, 24),
            override_redirect: m[26] != 0,
        },
        code::CONFIGURE_REQUEST => XEvent::ConfigureRequest {
            stack_mode: m[1],
            parent: get32(m, 4),
            window: get32(m, 8),
            sibling: get32(m, 12),
            x: geti16(m, 16),
            y: geti16(m, 18),
            w: get16(m, 20),
            h: get16(m, 22),
            border: get16(m, 24),
            mask: get16(m, 26),
        },
        code::PROPERTY_NOTIFY => XEvent::PropertyNotify { window: get32(m, 4), atom: get32(m, 8), time: get32(m, 12), deleted: m[16] != 0 },
        code::SELECTION_CLEAR => XEvent::SelectionClear { time: get32(m, 4), owner: get32(m, 8), selection: get32(m, 12) },
        code::SELECTION_REQUEST => XEvent::SelectionRequest {
            time: get32(m, 4),
            owner: get32(m, 8),
            requestor: get32(m, 12),
            selection: get32(m, 16),
            target: get32(m, 20),
            property: get32(m, 24),
        },
        code::SELECTION_NOTIFY => XEvent::SelectionNotify {
            time: get32(m, 4),
            requestor: get32(m, 8),
            selection: get32(m, 12),
            target: get32(m, 16),
            property: get32(m, 20),
        },
        code::CLIENT_MESSAGE => {
            let mut data = [0u8; 20];
            data.copy_from_slice(&m[12..32]);
            XEvent::ClientMessage { window: get32(m, 4), format: m[1], kind: get32(m, 8), data }
        }
        code::GENERIC => XEvent::Generic { extension: m[1], evtype: get16(m, 8), data: m[32..].to_vec() },
        _ => {
            let mut raw = [0u8; 32];
            raw.copy_from_slice(&m[..32]);
            XEvent::Other { code: c, raw }
        }
    }
}

/// A property's value as GetProperty returned it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Property {
    /// The property's type atom; 0 (None) when it does not exist.
    pub kind: u32,
    /// 0 (no property), 8, 16 or 32.
    pub format: u8,
    /// Bytes beyond what was asked for (the value was cut).
    pub bytes_after: u32,
    /// The value's bytes (whole units of `format`).
    pub value: Vec<u8>,
}

impl Property {
    /// The value as CARD32s (format 32), else empty.
    pub fn u32s(&self) -> Vec<u32> {
        if self.format != 32 {
            return Vec::new();
        }
        self.value.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()
    }
}

/// GetWindowAttributes' reply (the parts a window manager reads).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Attributes {
    pub visual: u32,
    /// 1 InputOutput, 2 InputOnly.
    pub class: u16,
    /// 0 Unmapped, 1 Unviewable, 2 Viewable.
    pub map_state: u8,
    pub override_redirect: bool,
    pub all_event_masks: u32,
    pub your_event_mask: u32,
}

/// GetGeometry's reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Geometry {
    pub root: u32,
    pub depth: u8,
    pub x: i16,
    pub y: i16,
    pub w: u16,
    pub h: u16,
    pub border: u16,
}

/// A reply, parsed by the request it answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// InternAtom: the atom (0 None).
    Atom(u32),
    Property(Property),
    Attributes(Attributes),
    Geometry(Geometry),
    /// QueryTree: root, parent, children bottom to top.
    Tree { root: u32, parent: u32, children: Vec<u32> },
    /// GetInputFocus.
    InputFocus { focus: u32, revert_to: u8 },
    /// QueryExtension: whether the server has it, its major opcode, first event and first error.
    Extension { present: bool, major_opcode: u8, first_event: u8, first_error: u8 },
    /// XResQueryClients: each client's resource-id base (the server's own is 0, this client's is
    /// its setup's `resource_id_base`). At most 65536 kept.
    Clients { bases: Vec<u32> },
    /// GetSelectionOwner: the owner window (0 None).
    Owner(u32),
    /// GetAtomName: the name (UTF-8 when it is, else read as Latin-1).
    AtomName(String),
}

/// Which reply a request waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyKind {
    Atom,
    Property,
    Attributes,
    Geometry,
    Tree,
    InputFocus,
    Extension,
    Clients,
    Owner,
    AtomName,
    /// A GetInputFocus the connection sent itself to keep sequence numbers unambiguous; its
    /// reply is not reported.
    Sync,
}

/// Parses a whole reply `m` as `kind`. `None`: too short for what it says.
pub fn parse_reply(kind: ReplyKind, m: &[u8]) -> Option<Reply> {
    if m.len() < 32 {
        return None;
    }
    Some(match kind {
        ReplyKind::Atom => Reply::Atom(get32(m, 8)),
        ReplyKind::Property => {
            let format = m[1];
            let unit = match format {
                0 => 0,
                8 => 1,
                16 => 2,
                32 => 4,
                _ => return None,
            };
            let n = get32(m, 16) as usize;
            let bytes = n.checked_mul(unit)?;
            if 32 + bytes > m.len() {
                return None;
            }
            Reply::Property(Property { kind: get32(m, 8), format, bytes_after: get32(m, 12), value: m[32..32 + bytes].to_vec() })
        }
        ReplyKind::Attributes => {
            if m.len() < 44 {
                return None;
            }
            Reply::Attributes(Attributes {
                visual: get32(m, 8),
                class: get16(m, 12),
                map_state: m[26],
                override_redirect: m[27] != 0,
                all_event_masks: get32(m, 32),
                your_event_mask: get32(m, 36),
            })
        }
        ReplyKind::Geometry => Reply::Geometry(Geometry {
            depth: m[1],
            root: get32(m, 8),
            x: geti16(m, 12),
            y: geti16(m, 14),
            w: get16(m, 16),
            h: get16(m, 18),
            border: get16(m, 20),
        }),
        ReplyKind::Tree => {
            let n = get16(m, 16) as usize;
            if 32 + 4 * n > m.len() {
                return None;
            }
            Reply::Tree { root: get32(m, 8), parent: get32(m, 12), children: (0..n).map(|i| get32(m, 32 + 4 * i)).collect() }
        }
        ReplyKind::InputFocus | ReplyKind::Sync => Reply::InputFocus { focus: get32(m, 8), revert_to: m[1] },
        ReplyKind::Clients => {
            let n = (get32(m, 8) as usize).min(65536);
            Reply::Clients { bases: (0..n).map_while(|i| (32 + i * 8 + 4 <= m.len()).then(|| get32(m, 32 + i * 8))).collect() }
        }
        ReplyKind::Owner => Reply::Owner(get32(m, 8)),
        ReplyKind::AtomName => {
            let n = get16(m, 8) as usize;
            if 32 + n > m.len() {
                return None;
            }
            let b = &m[32..32 + n];
            Reply::AtomName(match std::str::from_utf8(b) {
                Ok(s) => s.to_string(),
                Err(_) => latin1(b),
            })
        }
        ReplyKind::Extension => Reply::Extension { present: m[8] != 0, major_opcode: m[9], first_event: m[10], first_error: m[11] },
    })
}
