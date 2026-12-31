//! Drawing to the screen through the kernel's DRM/KMS (desktop/docs/plan.md stage 2), from the
//! kernel's own interface (include/uapi/drm/drm.h, drm_mode.h; Documentation/gpu/drm-kms.rst) with
//! no libdrm: find a connected connector, its preferred mode and a CRTC, make a "dumb" buffer in
//! memory, map it, show it, and tell the driver what changed (DIRTYFB, which virtual GPUs such as
//! VirtualBox's vmwgfx need). No GPU drawing: the CPU writes pixels (XRGB8888).

/// `_IOWR('d', nr, size)`: the ioctl numbers of DRM (asm-generic/ioctl.h: dir 3 << 30, size << 16,
/// type << 8, nr).
pub const fn iowr(nr: u32, size: usize) -> u32 {
    (3 << 30) | ((size as u32) << 16) | ((b'd' as u32) << 8) | nr
}

#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct CardRes {
    pub fb_id_ptr: u64,
    pub crtc_id_ptr: u64,
    pub connector_id_ptr: u64,
    pub encoder_id_ptr: u64,
    pub count_fbs: u32,
    pub count_crtcs: u32,
    pub count_connectors: u32,
    pub count_encoders: u32,
    pub min_width: u32,
    pub max_width: u32,
    pub min_height: u32,
    pub max_height: u32,
}

#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct ModeInfo {
    pub clock: u32,
    pub hdisplay: u16,
    pub hsync_start: u16,
    pub hsync_end: u16,
    pub htotal: u16,
    pub hskew: u16,
    pub vdisplay: u16,
    pub vsync_start: u16,
    pub vsync_end: u16,
    pub vtotal: u16,
    pub vscan: u16,
    pub vrefresh: u32,
    pub flags: u32,
    pub kind: u32,
    pub name: [u8; 32],
}

#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct GetConnector {
    pub encoders_ptr: u64,
    pub modes_ptr: u64,
    pub props_ptr: u64,
    pub prop_values_ptr: u64,
    pub count_modes: u32,
    pub count_props: u32,
    pub count_encoders: u32,
    pub encoder_id: u32,
    pub connector_id: u32,
    pub connector_type: u32,
    pub connector_type_id: u32,
    pub connection: u32,
    pub mm_width: u32,
    pub mm_height: u32,
    pub subpixel: u32,
    pub pad: u32,
}

#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct GetEncoder {
    pub encoder_id: u32,
    pub encoder_type: u32,
    pub crtc_id: u32,
    pub possible_crtcs: u32,
    pub possible_clones: u32,
}

#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct Crtc {
    pub set_connectors_ptr: u64,
    pub count_connectors: u32,
    pub crtc_id: u32,
    pub fb_id: u32,
    pub x: u32,
    pub y: u32,
    pub gamma_size: u32,
    pub mode_valid: u32,
    pub mode: ModeInfo,
}

#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct CreateDumb {
    pub height: u32,
    pub width: u32,
    pub bpp: u32,
    pub flags: u32,
    pub handle: u32,
    pub pitch: u32,
    pub size: u64,
}

#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct FbCmd {
    pub fb_id: u32,
    pub width: u32,
    pub height: u32,
    pub pitch: u32,
    pub bpp: u32,
    pub depth: u32,
    pub handle: u32,
}

#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct MapDumb {
    pub handle: u32,
    pub pad: u32,
    pub offset: u64,
}

#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct FbDirty {
    pub fb_id: u32,
    pub flags: u32,
    pub color: u32,
    pub num_clips: u32,
    pub clips_ptr: u64,
}

/// `struct drm_mode_crtc_page_flip`: show framebuffer `fb_id` on `crtc_id` at the screen's next
/// refresh (vblank), not in the middle of one; with [`PAGE_FLIP_EVENT`] the kernel tells the file
/// when it is shown ([`flips_done`]).
#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct PageFlip {
    pub crtc_id: u32,
    pub fb_id: u32,
    pub flags: u32,
    pub reserved: u32,
    pub user_data: u64,
}

/// DRM_IOCTL_MODE_PAGE_FLIP.
pub const PAGE_FLIP: u32 = iowr(0xB0, std::mem::size_of::<PageFlip>());
/// DRM_MODE_PAGE_FLIP_EVENT: an event when the flip is done.
pub const PAGE_FLIP_EVENT: u32 = 0x01;
/// DRM_EVENT_FLIP_COMPLETE, a `struct drm_event`'s type.
pub const EVENT_FLIP_COMPLETE: u32 = 0x02;

/// The flips done in what the DRM file gave to read, each by its CRTC (0: a kernel that does not say
/// which): `struct drm_event`s one after another (type u32, length u32 counting itself, then the
/// event's own fields, `struct drm_event_vblank`'s last the CRTC); a short or broken one ends the reading.
pub fn flips_done(bytes: &[u8]) -> Vec<u32> {
    let mut at = 0;
    let mut done = Vec::new();
    while at + 8 <= bytes.len() {
        let kind = u32::from_ne_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        let len = u32::from_ne_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]]) as usize;
        if len < 8 || at + len > bytes.len() {
            break;
        }
        if kind == EVENT_FLIP_COMPLETE {
            done.push(bytes[at..at + len].get(28..32).map_or(0, |b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]])));
        }
        at += len;
    }
    done
}

/// What to copy into the buffer about to be shown, with two buffers flipping: this frame's change
/// and the last one's (that buffer is one frame behind), or all of the screen when it has never
/// been filled. One rectangle (their union): a copy is cheap, a missed part shows the old picture.
pub fn flip_region(now: (i32, i32, i32, i32), before: Option<(i32, i32, i32, i32)>, fresh: bool, full: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    if fresh {
        return full;
    }
    let Some(b) = before.filter(|b| b.2 > 0 && b.3 > 0) else { return now };
    if now.2 <= 0 || now.3 <= 0 {
        return b;
    }
    let (x0, y0) = (now.0.min(b.0), now.1.min(b.1));
    let (x1, y1) = ((now.0 + now.2).max(b.0 + b.2), (now.1 + now.3).max(b.1 + b.3));
    (x0, y0, x1 - x0, y1 - y0)
}

/// `struct drm_mode_get_plane_res`: the planes over the screens' pictures.
#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct PlaneRes {
    pub plane_id_ptr: u64,
    pub count_planes: u32,
}

/// `struct drm_mode_get_plane`.
#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct GetPlane {
    pub plane_id: u32,
    pub crtc_id: u32,
    pub fb_id: u32,
    /// A bit for each CRTC of the resources' list.
    pub possible_crtcs: u32,
    pub gamma_size: u32,
    pub count_format_types: u32,
    pub format_type_ptr: u64,
}

/// `struct drm_mode_set_plane`: the picture's part is in 65536ths of a pixel; framebuffer 0 puts it off.
#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct SetPlane {
    pub plane_id: u32,
    pub crtc_id: u32,
    pub fb_id: u32,
    pub flags: u32,
    pub crtc_x: i32,
    pub crtc_y: i32,
    pub crtc_w: u32,
    pub crtc_h: u32,
    pub src_x: u32,
    pub src_y: u32,
    pub src_h: u32,
    pub src_w: u32,
}

/// `struct drm_mode_fb_cmd2`: a framebuffer of a format (four letters), of up to four parts.
#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct FbCmd2 {
    pub fb_id: u32,
    pub width: u32,
    pub height: u32,
    pub pixel_format: u32,
    pub flags: u32,
    pub handles: [u32; 4],
    pub pitches: [u32; 4],
    pub offsets: [u32; 4],
    pub modifier: [u64; 4],
}

/// `struct drm_mode_obj_get_properties`.
#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct ObjProps {
    pub props_ptr: u64,
    pub prop_values_ptr: u64,
    pub count_props: u32,
    pub obj_id: u32,
    pub obj_type: u32,
}

/// `struct drm_mode_get_property`.
#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct GetProperty {
    pub values_ptr: u64,
    pub enum_blob_ptr: u64,
    pub prop_id: u32,
    pub flags: u32,
    pub name: [u8; 32],
    pub count_values: u32,
    pub count_enum_blobs: u32,
}

/// `struct drm_mode_property_enum`.
#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct PropertyEnum {
    pub value: u64,
    pub name: [u8; 32],
}

/// `struct drm_mode_obj_set_property`.
#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct ObjSetProperty {
    pub value: u64,
    pub prop_id: u32,
    pub obj_id: u32,
    pub obj_type: u32,
}

/// `DRM_FORMAT_NV12`: a byte of brightness a pixel, then rows of the two colours by turns, for each four pixels.
pub const NV12: u32 = u32::from_le_bytes(*b"NV12");
/// `DRM_MODE_OBJECT_PLANE`.
pub const OBJECT_PLANE: u32 = 0xeeee_eeee;
pub const GETPROPERTY: u32 = iowr(0xAA, std::mem::size_of::<GetProperty>());
pub const GETPLANERESOURCES: u32 = iowr(0xB5, std::mem::size_of::<PlaneRes>());
pub const GETPLANE: u32 = iowr(0xB6, std::mem::size_of::<GetPlane>());
pub const SETPLANE: u32 = iowr(0xB7, std::mem::size_of::<SetPlane>());
pub const ADDFB2: u32 = iowr(0xB8, std::mem::size_of::<FbCmd2>());
pub const OBJ_GETPROPERTIES: u32 = iowr(0xB9, std::mem::size_of::<ObjProps>());
pub const OBJ_SETPROPERTY: u32 = iowr(0xBA, std::mem::size_of::<ObjSetProperty>());

pub const GETRESOURCES: u32 = iowr(0xA0, std::mem::size_of::<CardRes>());
pub const VERSION: u32 = iowr(0x00, std::mem::size_of::<Version>());

/// struct drm_version (drm.h): the driver's numbers, and its name, date and words into buffers given.
#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct Version {
    pub major: i32,
    pub minor: i32,
    pub patch: i32,
    pub name_len: u64,
    pub name: u64,
    pub date_len: u64,
    pub date: u64,
    pub desc_len: u64,
    pub desc: u64,
}
pub const SETCRTC: u32 = iowr(0xA2, std::mem::size_of::<Crtc>());
/// DRM_IOCTL_DROP_MASTER (drm.h: DRM_IO(0x1f)): this file gives up the screen, keeping its
/// picture shown until another program sets its own; no argument (_IO('d', 0x1f)).
pub const DROP_MASTER: u32 = (b'd' as u32) << 8 | 0x1f;
pub const GETENCODER: u32 = iowr(0xA6, std::mem::size_of::<GetEncoder>());
pub const GETCONNECTOR: u32 = iowr(0xA7, std::mem::size_of::<GetConnector>());
pub const ADDFB: u32 = iowr(0xAE, std::mem::size_of::<FbCmd>());
pub const DIRTYFB: u32 = iowr(0xB1, std::mem::size_of::<FbDirty>());
pub const CREATE_DUMB: u32 = iowr(0xB2, std::mem::size_of::<CreateDumb>());
pub const MAP_DUMB: u32 = iowr(0xB3, std::mem::size_of::<MapDumb>());
/// DRM_IOCTL_MODE_RMFB: a framebuffer no longer needed (its id, an unsigned int).
pub const RMFB: u32 = iowr(0xAF, std::mem::size_of::<u32>());
/// DRM_IOCTL_MODE_DESTROY_DUMB: a dumb buffer freed (struct drm_mode_destroy_dumb: its handle).
pub const DESTROY_DUMB: u32 = iowr(0xB4, std::mem::size_of::<u32>());
/// `drm_mode_connection`: connected.
pub const CONNECTED: u32 = 1;
/// `DRM_MODE_TYPE_PREFERRED`.
pub const PREFERRED: u32 = 1 << 3;

/// The mode to use: the preferred one's size (else the first's: the kernel lists the best first),
/// at the highest refresh the screen has at that size (a 90 Hz panel may call its 60 preferred;
/// the owner, 2026-12-07: "Yes, match 90 Hz").
pub fn pick_mode(modes: &[ModeInfo]) -> Option<ModeInfo> {
    let p = modes.iter().find(|m| m.kind & PREFERRED != 0).or(modes.first())?;
    find_mode_at(modes, p.hdisplay, p.vdisplay, None)
}

/// A size asked for, at its highest refresh; none if the screen has no such size.
pub fn find_mode(modes: &[ModeInfo], width: u16, height: u16) -> Option<ModeInfo> {
    find_mode_at(modes, width, height, None)
}

/// A size at a refresh: `hz` the most wanted (a choice, or 60 when saving the battery), the
/// highest at or under it, else the lowest the size has; None: the highest. Among modes of the
/// same refresh, the preferred one.
pub fn find_mode_at(modes: &[ModeInfo], width: u16, height: u16, hz: Option<u32>) -> Option<ModeInfo> {
    let same: Vec<&ModeInfo> = modes.iter().filter(|m| m.hdisplay == width && m.vdisplay == height).collect();
    let key = |m: &&&ModeInfo| (m.vrefresh, m.kind & PREFERRED != 0);
    match hz {
        None => same.iter().max_by_key(key),
        Some(hz) => same.iter().filter(|m| m.vrefresh <= hz).max_by_key(key).or_else(|| same.iter().min_by_key(|m| m.vrefresh)),
    }
    .map(|m| **m)
}

/// The refreshes a screen offers at a size, highest first, each once (90, 60).
pub fn rates(modes: &[ModeInfo], width: u16, height: u16) -> Vec<u32> {
    let mut v: Vec<u32> = modes.iter().filter(|m| m.hdisplay == width && m.vdisplay == height && m.vrefresh > 0).map(|m| m.vrefresh).collect();
    v.sort_by(|a, b| b.cmp(a));
    v.dedup();
    v
}

/// The sizes a screen offers, largest first, each once.
pub fn sizes(modes: &[ModeInfo]) -> Vec<(u16, u16)> {
    let mut v: Vec<(u16, u16)> = modes.iter().map(|m| (m.hdisplay, m.vdisplay)).collect();
    v.sort_by_key(|&(w, h)| std::cmp::Reverse(w as u32 * h as u32));
    v.dedup();
    let mut seen = Vec::new();
    v.retain(|s| if seen.contains(s) { false } else { seen.push(*s); true });
    v
}

/// Whether a kernel uevent (NUL-separated "KEY=value" fields after an "action@path" header) is
/// a DRM device's HOTPLUG=1: a screen plugged, unplugged or resized.
pub fn is_drm_hotplug(msg: &[u8]) -> bool {
    let fields: Vec<&[u8]> = msg.split(|&b| b == 0).collect();
    fields.contains(&&b"SUBSYSTEM=drm"[..]) && fields.contains(&&b"HOTPLUG=1"[..])
}

/// The drivers of the screen the firmware leaves (UEFI's GOP, a BIOS's VESA mode): `simpledrm`
/// binds to the platform's "simple-framebuffer" device. Used only when no real driver has a card.
pub const FIRMWARE_DRIVERS: [&str; 3] = ["simple-framebuffer", "simpledrm", "efi-framebuffer"];

/// Which card to open, from each card's number and its driver's name (sysfs
/// `/sys/class/drm/cardN/device/driver`): a real graphics driver's first, the lowest number first;
/// the firmware's screen after them. With UEFI the kernel makes the firmware's screen card0 at
/// once; when the real driver (i915, xe, amdgpu, virtio_gpu) loads, card0 goes and the real one is
/// card1 (seen in QEMU with UEFI, 2026-12-06: only card1 left, phai-display asking for card0).
pub fn card_order(cards: &[(u32, String)]) -> Vec<u32> {
    let mut v: Vec<&(u32, String)> = cards.iter().collect();
    v.sort_by_key(|(n, d)| (FIRMWARE_DRIVERS.contains(&d.as_str()), *n));
    v.into_iter().map(|(n, _)| *n).collect()
}

/// `card3` -> 3; `card3-HDMI-A-1` (a connector) and `renderD128` -> None.
pub fn card_number(name: &str) -> Option<u32> {
    name.strip_prefix("card").filter(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit())).and_then(|r| r.parse().ok())
}

/// Drivers of a virtual machine's screen that QEMU shows slanted unless its width is a multiple of 8.
pub const WIDTH_IN_EIGHTS_DRIVERS: [&str; 1] = ["virtio_gpu"];

/// `m` made narrower to a width that is a multiple of 8, for a screen in QEMU: a virtio-gpu screen as
/// wide as the VM's window was shown slanted, a pixel a row (the kernel's own console too, whatever the
/// rows' length in bytes), at 1783 and at 1782 x 1003 (grey too), and straight at 1784 (2026-12-12).
/// A real monitor's widths are not touched (only [`WIDTH_IN_EIGHTS_DRIVERS`] are given this); the
/// timings are kept (the picture ends a few pixels sooner on the same line: valid, the sync unmoved).
pub fn width_in_eights(mut m: ModeInfo) -> ModeInfo {
    if m.hdisplay % 8 != 0 && m.hdisplay > 8 {
        m.hdisplay -= m.hdisplay % 8;
        let name = format!("{}x{}", m.hdisplay, m.vdisplay);
        m.name = [0; 32];
        let n = name.len().min(31);
        m.name[..n].copy_from_slice(&name.as_bytes()[..n]);
    }
    m
}

#[cfg(unix)]
pub mod card;
#[cfg(unix)]
pub mod plane;

#[cfg(test)]
mod tests {
    use super::*;

    /// A width not a multiple of 8 made one, its name with it, the timings unmoved; others as they were.
    #[test]
    fn widths_made_multiples_of_eight() {
        let mut m = ModeInfo { hdisplay: 1783, hsync_start: 1783, hsync_end: 1900, htotal: 2000, vdisplay: 1003, vrefresh: 75, ..Default::default() };
        m.name[..9].copy_from_slice(b"1783x1003");
        let e = width_in_eights(m);
        assert_eq!((e.hdisplay, e.vdisplay, e.hsync_start, e.htotal, e.vrefresh), (1776, 1003, 1783, 2000, 75));
        assert_eq!(&e.name[..10], b"1776x1003\0");
        assert!(e.hdisplay <= e.hsync_start, "still a valid line");
        for (w, want) in [(1782u16, 1776), (1784, 1784), (1366, 1360), (1280, 1280), (1920, 1920), (8, 8), (7, 7), (0, 0)] {
            assert_eq!(width_in_eights(ModeInfo { hdisplay: w, ..Default::default() }).hdisplay, want, "{w}");
        }
    }

    /// A real driver's card before the firmware's screen, whatever their numbers; then by number.
    #[test]
    fn the_card_to_open() {
        let c = |v: &[(u32, &str)]| v.iter().map(|(n, d)| (*n, d.to_string())).collect::<Vec<_>>();
        // UEFI, both there for a moment: i915's card1 before simpledrm's card0
        assert_eq!(card_order(&c(&[(0, "simple-framebuffer"), (1, "i915")])), vec![1, 0]);
        // QEMU with UEFI after the switch: only virtio_gpu's card1
        assert_eq!(card_order(&c(&[(1, "virtio_gpu")])), vec![1]);
        // only the firmware's screen (no driver for the card yet): it is used
        assert_eq!(card_order(&c(&[(0, "simple-framebuffer")])), vec![0]);
        // two real cards (a laptop with two GPUs): the lower number first
        assert_eq!(card_order(&c(&[(2, "amdgpu"), (1, "i915"), (0, "simpledrm")])), vec![1, 2, 0]);
        assert_eq!(card_order(&[]), Vec::<u32>::new());
        assert_eq!((card_number("card0"), card_number("card12"), card_number("card1-eDP-1"), card_number("renderD128"), card_number("card")), (Some(0), Some(12), None, None, None));
    }

    /// DRM_IOCTL_DROP_MASTER as the kernel's header makes it: _IO('d', 0x1f).
    #[test]
    fn drop_master_is_drm_io_0x1f() {
        assert_eq!(DROP_MASTER, 0x641f);
    }

    /// The numbers libdrm and the kernel use (drm.h): each struct's size must match exactly, or
    /// the kernel refuses the call.
    #[test]
    fn ioctl_numbers_match_the_kernel() {
        assert_eq!(GETRESOURCES, 0xC040_64A0);
        assert_eq!(VERSION, 0xC040_6400);
        assert_eq!(SETCRTC, 0xC068_64A2);
        assert_eq!(GETENCODER, 0xC014_64A6);
        assert_eq!(GETCONNECTOR, 0xC050_64A7);
        assert_eq!(ADDFB, 0xC01C_64AE);
        assert_eq!(DIRTYFB, 0xC018_64B1);
        assert_eq!(CREATE_DUMB, 0xC020_64B2);
        assert_eq!(MAP_DUMB, 0xC010_64B3);
        assert_eq!(RMFB, 0xC004_64AF);
        assert_eq!(DESTROY_DUMB, 0xC004_64B4);
        assert_eq!(PAGE_FLIP, 0xC018_64B0);
        assert_eq!(std::mem::size_of::<ModeInfo>(), 68);
        // the planes (drm_mode.h)
        assert_eq!((GETPLANERESOURCES, GETPLANE, SETPLANE), (0xC010_64B5, 0xC020_64B6, 0xC030_64B7));
        assert_eq!((ADDFB2, GETPROPERTY), (0xC068_64B8, 0xC040_64AA));
        assert_eq!((OBJ_GETPROPERTIES, OBJ_SETPROPERTY), (0xC020_64B9, 0xC018_64BA));
        assert_eq!(NV12, u32::from_le_bytes(*b"NV12"));
    }

    /// The kernel's events read back: two flips done and a vblank between them (type 1).
    #[test]
    fn flip_events_read() {
        let ev = |kind: u32, crtc: u32| {
            let mut v = Vec::new();
            v.extend_from_slice(&kind.to_ne_bytes());
            v.extend_from_slice(&32u32.to_ne_bytes());
            v.extend_from_slice(&[0u8; 20]);
            v.extend_from_slice(&crtc.to_ne_bytes());
            v
        };
        let mut bytes = ev(EVENT_FLIP_COMPLETE, 6);
        bytes.extend(ev(1, 9));
        bytes.extend(ev(EVENT_FLIP_COMPLETE, 3));
        assert_eq!(flips_done(&bytes), [6, 3]);
        assert_eq!(flips_done(&bytes[..40]), [6], "a cut event is not counted");
        assert_eq!(flips_done(&[]), []);
    }

    /// What to copy before a flip: all of it the first time, then this frame's change with the
    /// last one's (the buffer is a frame behind).
    #[test]
    fn what_a_flip_copies() {
        let full = (0, 0, 1920, 1080);
        assert_eq!(flip_region((10, 10, 5, 5), None, true, full), full);
        assert_eq!(flip_region((10, 10, 5, 5), Some((100, 200, 10, 10)), false, full), (10, 10, 100, 200));
        assert_eq!(flip_region((10, 10, 5, 5), None, false, full), (10, 10, 5, 5));
        assert_eq!(flip_region((0, 0, 0, 0), Some((1, 2, 3, 4)), false, full), (1, 2, 3, 4));
    }

    #[test]
    fn the_preferred_mode() {
        let mut a = ModeInfo { hdisplay: 1024, vdisplay: 768, ..Default::default() };
        let b = ModeInfo { hdisplay: 1280, vdisplay: 800, kind: PREFERRED, ..Default::default() };
        assert_eq!(pick_mode(&[a, b]).unwrap().hdisplay, 1280);
        a.kind = 0;
        assert_eq!(pick_mode(&[a]).unwrap().hdisplay, 1024);
        assert!(pick_mode(&[]).is_none());
    }

    /// The kernel's uevent for a resized virtio-gpu screen is a hotplug; others are not.
    #[test]
    fn a_hotplug_from_the_kernel() {
        let m = b"change@/devices/pci0000:00/0000:00:02.0/drm/card0 ACTION=change DEVPATH=/devices/pci0000:00/0000:00:02.0/drm/card0 SUBSYSTEM=drm HOTPLUG=1 DEVNAME=dri/card0 SEQNUM=2112 ";
        assert!(is_drm_hotplug(m));
        assert!(!is_drm_hotplug(b"add@/devices/x ACTION=add SUBSYSTEM=usb "));
        assert!(!is_drm_hotplug(b"change@/x SUBSYSTEM=drm "));
    }

    /// A size asked for: the preferred mode of that size, else its highest refresh; none if the
    /// screen has no such size. The sizes listed once each, largest first.
    #[test]
    fn a_size_asked_for() {
        let m = |w, h, r, kind| ModeInfo { hdisplay: w, vdisplay: h, vrefresh: r, kind, ..Default::default() };
        let modes = [m(1280, 800, 60, PREFERRED), m(1920, 1080, 60, 0), m(1920, 1080, 75, 0), m(1280, 800, 75, 0)];
        assert_eq!(find_mode(&modes, 1920, 1080).map(|x| x.vrefresh), Some(75));
        assert_eq!(find_mode(&modes, 1280, 800).map(|x| x.vrefresh), Some(75), "the highest, the preferred 60 or not");
        assert_eq!(find_mode_at(&modes, 1920, 1080, Some(60)).map(|x| x.vrefresh), Some(60), "a refresh chosen");
        assert_eq!(find_mode_at(&modes, 1920, 1080, Some(70)).map(|x| x.vrefresh), Some(60), "the highest under it");
        assert_eq!(find_mode_at(&modes, 1920, 1080, Some(30)).map(|x| x.vrefresh), Some(60), "none under it: the lowest");
        assert_eq!(rates(&modes, 1920, 1080), vec![75, 60]);
        assert_eq!(pick_mode(&modes).map(|x| (x.hdisplay, x.vrefresh)), Some((1280, 75)), "the preferred size at its highest");
        assert!(find_mode(&modes, 1600, 900).is_none());
        assert_eq!(sizes(&modes), vec![(1920, 1080), (1280, 800)]);
    }
}
