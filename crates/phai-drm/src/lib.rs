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

pub const GETRESOURCES: u32 = iowr(0xA0, std::mem::size_of::<CardRes>());
pub const SETCRTC: u32 = iowr(0xA2, std::mem::size_of::<Crtc>());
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

/// The mode to use: the preferred one, else the first (the kernel lists the best first).
pub fn pick_mode(modes: &[ModeInfo]) -> Option<ModeInfo> {
    modes.iter().find(|m| m.kind & PREFERRED != 0).or(modes.first()).copied()
}

/// The mode of `width` x `height` to switch to: the preferred one if it is that size, else the one
/// of that size with the highest refresh (the kernel may list a size twice, at 60 and 75 Hz).
pub fn find_mode(modes: &[ModeInfo], width: u16, height: u16) -> Option<ModeInfo> {
    let same = |m: &&ModeInfo| m.hdisplay == width && m.vdisplay == height;
    modes.iter().filter(same).find(|m| m.kind & PREFERRED != 0).or_else(|| modes.iter().filter(same).max_by_key(|m| m.vrefresh)).copied()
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

#[cfg(unix)]
pub mod card;

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers libdrm and the kernel use (drm.h): each struct's size must match exactly, or
    /// the kernel refuses the call.
    #[test]
    fn ioctl_numbers_match_the_kernel() {
        assert_eq!(GETRESOURCES, 0xC040_64A0);
        assert_eq!(SETCRTC, 0xC068_64A2);
        assert_eq!(GETENCODER, 0xC014_64A6);
        assert_eq!(GETCONNECTOR, 0xC050_64A7);
        assert_eq!(ADDFB, 0xC01C_64AE);
        assert_eq!(DIRTYFB, 0xC018_64B1);
        assert_eq!(CREATE_DUMB, 0xC020_64B2);
        assert_eq!(MAP_DUMB, 0xC010_64B3);
        assert_eq!(RMFB, 0xC004_64AF);
        assert_eq!(DESTROY_DUMB, 0xC004_64B4);
        assert_eq!(std::mem::size_of::<ModeInfo>(), 68);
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

    /// A size asked for: the preferred mode of that size, else its highest refresh; none if the
    /// screen has no such size. The sizes listed once each, largest first.
    #[test]
    fn a_size_asked_for() {
        let m = |w, h, r, kind| ModeInfo { hdisplay: w, vdisplay: h, vrefresh: r, kind, ..Default::default() };
        let modes = [m(1280, 800, 60, PREFERRED), m(1920, 1080, 60, 0), m(1920, 1080, 75, 0), m(1280, 800, 75, 0)];
        assert_eq!(find_mode(&modes, 1920, 1080).map(|x| x.vrefresh), Some(75));
        assert_eq!(find_mode(&modes, 1280, 800).map(|x| x.vrefresh), Some(60), "the preferred one");
        assert!(find_mode(&modes, 1600, 900).is_none());
        assert_eq!(sizes(&modes), vec![(1920, 1080), (1280, 800)]);
    }
}
