//! H.264 / AVC (ภ6): Phai's own decoder, written from ITU-T H.264 (06/2026) and nothing else.
//! `Decoder::decode` takes one access unit (or more) and gives the frames now due for output and
//! decoded, in output order (on several threads some come a few calls later: it never waits for them); `flush` gives the rest at the end of a stream or before a jump.
//!
//! - Packets are length-prefixed NAL units after `set_avcc` (MP4's avcC, Matroska's
//!   CodecPrivate for V_MPEG4/ISO/AVC), or an Annex B byte stream without it.
//! - Profiles: Constrained Baseline, Main, Extended's non-SP/SI part, High, High 10, High 4:2:2
//!   (8 to 14 bits are carried in `u16` samples): CAVLC and CABAC, I/P/B, field pictures and
//!   MBAFF, the 8x8 transform and scaling matrices, weighted prediction, long-term references,
//!   slice groups (FMO) and slices in any order (ASO).
//! - Not decoded: SP and SI slices, data partitioning (Extended profile), 4:4:4 and lossless
//!   (High 4:4:4), SVC and MVC (Annexes F to H); their NAL units are skipped or give an error.
//! - A broken or cut-off stream gives an error, never a panic or a hang. The decoded picture
//!   buffer holds what the level allows (MaxDpbFrames, at most 16), never more because a stream
//!   says so; a picture is at most level 6.2's 139264 macroblocks.
//! - Threads (`set_threads`): each picture is decoded on a thread of its own (frames.rs), its rows
//!   waiting only for the rows of its references they read; a field picture is deblocked by rows
//!   in a wavefront. The frames are the same on any number of threads.
//! - Frames whose references are missing (a stream that starts on a non-IDR picture, a lost
//!   picture) are decoded against a grey stand-in rather than refused.

// The spec's processes are written as the spec writes them, a loop over an index that reads
// and writes several tables at that index; kept so, to be read against the spec line by line.
#![allow(clippy::needless_range_loop)]

pub mod bits;
pub mod cabac;
pub mod cavlc;
pub mod deblock;
pub mod dpb;
pub mod frames;
pub mod inter;
pub mod intra;
pub mod mb;
pub mod params;
pub mod prof;
pub mod pic;
pub mod slice;
pub mod slicedec;
pub mod tables;
pub mod transform;

#[cfg(test)]
mod tests;

pub use crate::vp9::Frame;
pub use crate::Error;

use crate::samples::{Samples, Spare};
use bits::BitReader;
use dpb::{CurInfo, Dpb, FrameStore, OutMeta, PocState, RefPic, LONG, SHORT, UNUSED};
use mb::MbInfo;
use params::{Pps, Sps};
use pic::{Coding, Picture, Pool, SharedPic};
use slice::SliceHeader;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

fn bad(w: &'static str) -> Error {
    Error::Bad(w)
}

/// What deblocking needs of each slice (8.7).
#[derive(Clone, Copy, Debug)]
pub struct DbkSlice {
    pub disable_idc: u32,
    pub alpha_offset: i32,
    pub beta_offset: i32,
    pub chroma_qp_offset: [i32; 2],
}

/// The picture being decoded.
struct CurPic {
    /// Its samples and motion as the others see them.
    shared: Arc<SharedPic>,
    /// Where its macroblocks are decoded.
    runner: frames::Runner,
    store_id: u32,
    /// 0 frame, 1 top field, 2 bottom field.
    structure: u8,
    /// The first field's store when this is the second field of a pair.
    pair: Option<u32>,
    is_ref: bool,
    idr: bool,
    hdr: SliceHeader,
    poc: [i32; 2],
    poc_msb: i32,
    frame_num_offset: i32,
    /// Its macroblocks and the slices given to it so far.
    n_mbs: usize,
    n_slices: usize,
    sps: Arc<Sps>,
    meta: Arc<OutMeta>,
}

/// What is remembered of the previous picture for pairing fields and for gaps.
#[derive(Clone, Copy, Debug, Default)]
struct PrevPic {
    valid: bool,
    structure: u8,
    frame_num: u32,
    is_ref: bool,
    store_id: u32,
    paired: bool,
    mmco5: bool,
}

pub struct Decoder {
    spss: Vec<Option<Sps>>,
    ppss: Vec<Option<(Vec<u8>, Option<Pps>)>>,
    active_sps: Option<Arc<Sps>>,
    dpb: Dpb,
    poc: PocState,
    cur: Option<CurPic>,
    /// A non-reference first field waiting for its second before it is stored (C.4.5.2).
    pending: Option<FrameStore>,
    prev: PrevPic,
    prev_ref_frame_num: u32,
    last_hdr: Option<SliceHeader>,
    nal_length_size: Option<usize>,
    /// Due for output, in output order, some perhaps still being decoded on their threads.
    due: VecDeque<FrameStore>,
    out: VecDeque<Frame>,
    threads: usize,
    /// Each picture is given with the call that brought it ([`Decoder::set_low_delay`]).
    low_delay: bool,
    /// A grey picture standing in for missing references, by size.
    grey: Option<Arc<SharedPic>>,
    slice_count: u32,
    /// The current picture's MbToSliceGroupMap, by PPS id and slice_group_change_cycle.
    groups: Option<(u32, u32, Arc<Vec<u8>>)>,
    /// The macroblock records of pictures done, kept to be used again.
    spare_mbs: Arc<Mutex<Vec<Vec<MbInfo>>>>,
    /// The sample buffers of pictures no one needs any more, used again.
    pool: Arc<Pool>,
    /// The planes of frames given out and dropped.
    spare_planes: Arc<Spare>,
    /// Pictures being decoded on threads of their own, in decoding order.
    running: VecDeque<JoinHandle<Option<Error>>>,
    /// An error a picture's thread met, given with the next call.
    late_err: Option<Error>,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

/// The threads this machine runs at once (asked once), at most 12.
pub(crate) fn machine_threads() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::thread::available_parallelism().map_or(1, |n| n.get()).min(12))
}

/// Splits an Annex B byte stream into NAL units (B.2): each after a 0x000001 start code, its
/// trailing zero bytes dropped.
pub fn split_annexb(data: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 2 < data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    for (k, &s) in starts.iter().enumerate() {
        let mut e = if k + 1 < starts.len() { starts[k + 1] - 3 } else { data.len() };
        while e > s && data[e - 1] == 0 {
            e -= 1;
        }
        if e > s {
            out.push(&data[s..e]);
        }
    }
    out
}

/// Splits length-prefixed NAL units (ISO/IEC 14496-15).
fn split_lengths(data: &[u8], n: usize) -> Result<Vec<&[u8]>, Error> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < data.len() {
        if i + n > data.len() {
            return Err(bad("h264: a NAL unit's length cut short"));
        }
        let mut len = 0usize;
        for k in 0..n {
            len = (len << 8) | data[i + k] as usize;
        }
        i += n;
        if len > data.len() - i {
            return Err(bad("h264: a NAL unit longer than its packet"));
        }
        if len > 0 {
            out.push(&data[i..i + len]);
        }
        i += len;
    }
    Ok(out)
}

impl Decoder {
    pub fn new() -> Decoder {
        Decoder {
            spss: vec![None; 32],
            ppss: vec![None; 256],
            active_sps: None,
            dpb: Dpb::new(),
            poc: PocState::default(),
            cur: None,
            pending: None,
            prev: PrevPic::default(),
            prev_ref_frame_num: 0,
            last_hdr: None,
            nal_length_size: None,
            due: VecDeque::new(),
            out: VecDeque::new(),
            threads: 0,
            low_delay: false,
            grey: None,
            slice_count: 0,
            groups: None,
            spare_mbs: Arc::new(Mutex::new(Vec::new())),
            pool: Arc::default(),
            spare_planes: Arc::default(),
            running: VecDeque::new(),
            late_err: None,
        }
    }

    /// At most `n` threads (0: as many as the machine has, up to 12; 1: all on the caller's
    /// thread). The frames are the same either way.
    pub fn set_threads(&mut self, n: usize) {
        self.threads = n;
    }

    /// For a stream whose pictures are shown in the order they come (a live one: a remote screen, a
    /// camera): each is given by the call that brought it, not kept until the buffer is full as C.4.5.3
    /// has it, the call waiting until it is decoded. A stream that says it has no pictures out of order
    /// (pic_order_cnt_type 2, or max_num_reorder_frames 0) is not kept for the buffer either, but on several
    /// threads its pictures come a few calls later unless this is asked. With pictures out of order (B
    /// pictures before their time) they would come out of order.
    pub fn set_low_delay(&mut self, on: bool) {
        self.low_delay = on;
    }

    /// The threads for work on a picture of `mbs` macroblocks: as many as asked, or when left
    /// to the decoder, one for each 300 macroblocks (a thread is not worth starting for less)
    /// up to the machine's.
    fn thread_count(&self, mbs: usize) -> usize {
        if self.threads == 0 {
            (mbs / 300).clamp(1, machine_threads())
        } else {
            self.threads
        }
    }

    /// AVCDecoderConfigurationRecord (ISO/IEC 14496-15 5.3.3.1): the NAL length size and the
    /// parameter sets. After it, packets are length-prefixed NAL units.
    pub fn set_avcc(&mut self, rec: &[u8]) -> Result<(), Error> {
        if rec.len() < 7 || rec[0] != 1 {
            return Err(bad("h264: not an AVCDecoderConfigurationRecord"));
        }
        let n = (rec[4] & 3) as usize + 1;
        if n == 3 {
            return Err(bad("h264: a NAL length of 3 bytes"));
        }
        self.nal_length_size = Some(n);
        let mut i = 5;
        let take = |count: usize, i: &mut usize, this: &mut Decoder| -> Result<(), Error> {
            for _ in 0..count {
                if *i + 2 > rec.len() {
                    return Err(bad("h264: avcC cut short"));
                }
                let len = ((rec[*i] as usize) << 8) | rec[*i + 1] as usize;
                *i += 2;
                if *i + len > rec.len() {
                    return Err(bad("h264: avcC cut short"));
                }
                this.nal(&rec[*i..*i + len])?;
                *i += len;
            }
            Ok(())
        };
        let nsps = (rec[5] & 31) as usize;
        i += 1;
        take(nsps, &mut i, self)?;
        if i < rec.len() {
            let npps = rec[i] as usize;
            i += 1;
            take(npps, &mut i, self)?;
        }
        Ok(())
    }

    /// Whether an access unit may be left out and every other picture still come out exact: no other is made from it
    /// (nal_ref_idc 0 in all its slices, 7.4.1), and it carries no parameter sets. What a player leaves out first when the
    /// machine cannot keep up. False for one that does not read.
    pub fn disposable(&self, data: &[u8]) -> bool {
        let nals = match self.nal_length_size {
            Some(n) => split_lengths(data, n).unwrap_or_default(),
            None => split_annexb(data),
        };
        let mut slices = 0;
        for n in nals.iter().filter(|n| !n.is_empty()) {
            match n[0] & 31 {
                1 if (n[0] >> 5) & 3 == 0 => slices += 1,
                1..=5 | 7 | 8 | 13 | 15 => return false,
                _ => {}
            }
        }
        slices > 0
    }

    /// Decodes one access unit (or several); gives the frames now due for output.
    pub fn decode(&mut self, data: &[u8]) -> Result<Vec<Frame>, Error> {
        let nals = match self.nal_length_size {
            Some(n) => split_lengths(data, n)?,
            None => split_annexb(data),
        };
        let mut err = None;
        for n in nals {
            if let Err(e) = self.nal(n) {
                err.get_or_insert(e);
            }
        }
        if let Err(e) = self.finish_picture() {
            err.get_or_insert(e);
        }
        if let Some(e) = self.late_err.take() {
            err.get_or_insert(e);
        }
        self.give_due(self.low_delay);
        match err {
            Some(e) => Err(e),
            None => Ok(self.out.drain(..).collect()),
        }
    }

    /// Everything still held, in output order; the decoder then starts afresh (it waits for
    /// parameter sets it already has, and for an IDR or any picture).
    pub fn flush(&mut self) -> Vec<Frame> {
        let _ = self.finish_picture();
        self.flush_pending();
        let mut stores = Vec::new();
        self.dpb.flush(&mut stores);
        for s in stores {
            self.output(s);
        }
        self.give_due(true);
        self.join_all();
        self.prev = PrevPic::default();
        self.last_hdr = None;
        self.poc = PocState::default();
        self.out.drain(..).collect()
    }

    /// One NAL unit (7.3.1).
    pub fn nal(&mut self, nal: &[u8]) -> Result<(), Error> {
        if nal.is_empty() {
            return Ok(());
        }
        if nal[0] & 0x80 != 0 {
            return Err(bad("h264: forbidden_zero_bit set"));
        }
        let nal_ref_idc = (nal[0] >> 5) & 3;
        let ty = nal[0] & 31;
        match ty {
            1 | 5 => {
                let rbsp = bits::unescape(&nal[1..]);
                self.slice(rbsp, ty, nal_ref_idc)
            }
            7 => {
                self.finish_picture()?;
                let rbsp = bits::unescape(&nal[1..]);
                let sps = params::parse_sps(&rbsp)?;
                let id = sps.id as usize;
                self.spss[id] = Some(sps);
                // the PPSs naming it are read again with it
                for k in 0..self.ppss.len() {
                    if let Some((raw, _)) = &self.ppss[k] {
                        let p = params::parse_pps(raw, &self.spss).ok();
                        if let Some((_, slot)) = &mut self.ppss[k] {
                            *slot = p;
                        }
                    }
                }
                Ok(())
            }
            8 => {
                let rbsp = bits::unescape(&nal[1..]);
                let mut r = BitReader::new(&rbsp);
                let id = r.ue()?;
                if id > 255 {
                    return Err(bad("h264: pic_parameter_set_id above 255"));
                }
                let p = params::parse_pps(&rbsp, &self.spss);
                let ok = p.is_ok();
                self.ppss[id as usize] = Some((rbsp, p.ok()));
                if ok {
                    Ok(())
                } else {
                    Err(bad("h264: a picture parameter set could not be read"))
                }
            }
            // SEI, access unit delimiter, end of sequence, end of stream: the picture before is whole
            6 | 9 | 10 | 11 => {
                self.finish_picture()?;
                if ty == 10 || ty == 11 {
                    self.last_hdr = None;
                }
                Ok(())
            }
            2..=4 => Err(bad("h264: data partitioning (Extended profile) is not decoded")),
            // filler, SPS extension, prefix, subset SPS, slice extensions and the rest: not ours
            _ => Ok(()),
        }
    }

    fn pps_of(&self, id: u32) -> Option<(&Pps, &Sps)> {
        let (_, p) = self.ppss.get(id as usize)?.as_ref()?;
        let p = p.as_ref()?;
        let s = self.spss.get(p.sps_id as usize)?.as_ref()?;
        Some((p, s))
    }

    /// Whether a slice starts a new picture (7.4.1.2.4).
    fn new_picture(&self, h: &SliceHeader, sps: &Sps) -> bool {
        let Some(p) = &self.last_hdr else { return true };
        if self.cur.is_none() {
            return true;
        }
        p.frame_num != h.frame_num
            || p.pps_id != h.pps_id
            || p.field_pic != h.field_pic
            || (h.field_pic && p.bottom_field != h.bottom_field)
            || (p.nal_ref_idc == 0) != (h.nal_ref_idc == 0)
            || (sps.poc_type == 0 && (p.poc_lsb != h.poc_lsb || p.delta_poc_bottom != h.delta_poc_bottom))
            || (sps.poc_type == 1 && (p.delta_poc[0] != h.delta_poc[0] || p.delta_poc[1] != h.delta_poc[1]))
            || p.idr != h.idr
            || (h.idr && p.idr && p.idr_pic_id != h.idr_pic_id)
    }

    fn slice(&mut self, rbsp: Vec<u8>, ty: u8, nal_ref_idc: u8) -> Result<(), Error> {
        prof::stage!(0);
        let mut r = BitReader::new(&rbsp);
        let h = {
            let this = &*self;
            slice::parse(&mut r, ty, nal_ref_idc, |id| this.pps_of(id))?
        };
        if h.redundant_pic_cnt > 0 {
            // the primary picture is decoded; redundant slices are for a decoder that lost it
            return Ok(());
        }
        if h.slice_type == slice::SP || h.slice_type == slice::SI {
            return Err(bad("h264: SP and SI slices (Extended profile) are not decoded"));
        }
        let (pps, sps) = self.pps_of(h.pps_id).map(|(p, s)| (p.clone(), s.clone())).ok_or(bad("h264: no PPS"))?;
        if sps.chroma_format_idc == 3 || sps.transform_bypass {
            return Err(bad("h264: 4:4:4 and lossless (High 4:4:4) are not decoded"));
        }
        if self.new_picture(&h, &sps) {
            self.finish_picture()?;
            self.start_picture(&h, &sps)?;
        }
        let cur = self.cur.as_mut().ok_or(bad("h264: no picture"))?;
        if cur.sps.as_ref() != &sps {
            return Err(bad("h264: the SPS changed within a picture"));
        }
        // every slice has a macroblock at least (7.4.3): more slices than macroblocks is a
        // stream repeating itself, not a picture
        if cur.n_slices >= cur.n_mbs {
            return Err(bad("h264: more slices than macroblocks in a picture"));
        }
        self.last_hdr = Some(h.clone());
        self.slice_count = self.slice_count.wrapping_add(1);
        cur.n_slices += 1;
        let slice_num = cur.n_slices as u32;
        let dbk = DbkSlice {
            disable_idc: h.disable_deblocking_filter_idc,
            alpha_offset: h.alpha_offset,
            beta_offset: h.beta_offset,
            chroma_qp_offset: [pps.chroma_qp_index_offset, pps.second_chroma_qp_index_offset],
        };
        // the reference lists (8.2.4)
        let lists = self.ref_lists(&h, &sps)?;
        // the slice groups (8.2.2), made once a picture
        let groups = match &pps.slice_groups {
            None => None,
            Some(g) => {
                let fresh = matches!(&self.groups, Some((id, cycle, _)) if *id == h.pps_id && *cycle == h.slice_group_change_cycle);
                if !fresh {
                    let structure = self.cur.as_ref().map_or(0, |c| c.structure);
                    self.groups = Some((h.pps_id, h.slice_group_change_cycle, Arc::new(slicedec::slice_group_map(&sps, g, h.slice_group_change_cycle, structure, h.mbaff(&sps)))));
                }
                self.groups.as_ref().map(|g| g.2.clone())
            }
        };
        let cur = self.cur.as_mut().ok_or(bad("h264: no picture"))?;
        let job = frames::SliceJob { rbsp, h, pps: Arc::new(pps), lists, slice_num, groups, dbk };
        match &mut cur.runner {
            frames::Runner::Here(w) => w.slice(&job),
            frames::Runner::Thread(tx) => {
                // a thread that stopped gives its error when it is joined
                let _ = tx.send(job);
                Ok(())
            }
        }
    }

    /// Joins the threads of pictures done, and the oldest until at most `keep` run; their
    /// errors are given later, a panic goes on in this thread.
    fn reap(&mut self, keep: usize) {
        while let Some(f) = self.running.front() {
            if self.running.len() <= keep && !f.is_finished() {
                break;
            }
            let Some(f) = self.running.pop_front() else { break };
            match f.join() {
                Ok(Some(e)) => {
                    self.late_err.get_or_insert(e);
                }
                Ok(None) => {}
                Err(p) => std::panic::resume_unwind(p),
            }
        }
    }

    fn join_all(&mut self) {
        self.reap(0);
    }

    fn grey_for(&mut self, sps: &Sps) -> Arc<SharedPic> {
        let (cwm, chm) = chroma_mb(sps);
        let wm = sps.width_mbs as usize;
        let hm = sps.frame_height_mbs() as usize;
        if let Some(g) = &self.grey {
            if g.width_mbs == wm && g.height_mbs == hm && g.cw == wm * cwm && g.ch == hm * chm && g.band(0, 0).first() == Some(&(1u16 << (sps.bit_depth_luma - 1))) {
                return g.clone();
            }
        }
        let g = Arc::new(SharedPic::whole(Picture::new(wm, hm, cwm, chm, sps.bit_depth_luma, sps.bit_depth_chroma)));
        self.grey = Some(g.clone());
        g
    }

    fn ref_lists(&mut self, h: &SliceHeader, sps: &Sps) -> Result<[Vec<RefPic>; 2], Error> {
        if h.slice_type == slice::I {
            return Ok([Vec::new(), Vec::new()]);
        }
        let cur = self.cur.as_ref().ok_or(bad("h264: no picture"))?;
        let structure = cur.structure;
        let cur_poc = match structure {
            0 => cur.poc[0].min(cur.poc[1]),
            1 => cur.poc[0],
            _ => cur.poc[1],
        };
        let max_frame_num = 1u32 << sps.log2_max_frame_num;
        self.dpb.update_wrap(h.frame_num, max_frame_num);
        let mut lists = self.dpb.init_lists(h.slice_type, structure, cur_poc, sps.poc_type == 0);
        let grey = self.grey_for(sps);
        let fill = RefPic { pic: grey, store: 0, structure, long: false, poc: cur_poc, field_poc: [cur_poc; 2], pic_num: i32::MIN, lt_pic_num: i32::MIN, missing: true };
        for l in 0..2 {
            let n = h.num_ref_idx_active[l] as usize;
            if n == 0 {
                lists[l].clear();
                continue;
            }
            let mut list = std::mem::take(&mut lists[l]);
            self.dpb.modify(&mut list, &h.modification[l], n, structure, h.frame_num, max_frame_num, &fill);
            lists[l] = list;
        }
        Ok(lists)
    }

    /// Starts decoding a picture: activates its SPS, fills gaps in frame_num, finds its picture
    /// order count, and makes its sample buffer (a new frame, or the first field's frame).
    fn start_picture(&mut self, h: &SliceHeader, sps: &Sps) -> Result<(), Error> {
        prof::stage!(7);
        self.groups = None;
        let changed = match &self.active_sps {
            Some(a) => a.width_mbs != sps.width_mbs || a.frame_height_mbs() != sps.frame_height_mbs() || a.chroma_format_idc != sps.chroma_format_idc || a.bit_depth_luma != sps.bit_depth_luma || a.bit_depth_chroma != sps.bit_depth_chroma || a.dpb_size() != sps.dpb_size(),
            None => true,
        };
        if changed {
            // a new size or format: what was decoded before is output, then forgotten
            self.flush_pending();
            let mut stores = Vec::new();
            self.dpb.flush(&mut stores);
            for s in stores {
                self.output(s);
            }
            self.prev = PrevPic::default();
            self.poc = PocState::default();
            self.pool.clear();
            self.spare_planes.clear();
        }
        if !changed && self.active_sps.as_deref() != Some(sps) {
            self.active_sps = Some(Arc::new(sps.clone()));
        }
        if changed {
            self.active_sps = Some(Arc::new(sps.clone()));
        }
        let sps_arc = self.active_sps.clone().ok_or(bad("h264: no SPS"))?;
        self.dpb.size = sps.dpb_size() as usize;
        let max_frame_num = 1u32 << sps.log2_max_frame_num;
        let structure = h.structure();

        // the second field of a pair (7.4.1.2.4, 3.30, 3.31)?
        let pair = if h.field_pic && self.prev.valid && self.prev.structure != 0 && !self.prev.paired && self.prev.structure != structure && self.prev.frame_num == h.frame_num && !h.idr && (self.prev.is_ref == (h.nal_ref_idc != 0)) && !self.prev.mmco5 {
            Some(self.prev.store_id)
        } else {
            None
        };
        if pair.is_none() {
            self.flush_pending();
        }

        // gaps in frame_num (8.2.5.2)
        if !h.idr && pair.is_none() && h.frame_num != self.prev_ref_frame_num && h.frame_num != (self.prev_ref_frame_num + 1) % max_frame_num && self.prev.valid {
            self.fill_gap(h, sps, max_frame_num);
        }

        let (top, bottom, msb, offset) = self.poc.compute(sps, h);
        let (cwm, chm) = chroma_mb(sps);
        let wm = sps.width_mbs as usize;
        let hm = sps.frame_height_mbs() as usize;
        let mut store_id = 0;
        let first_field = match pair {
            Some(id) => {
                store_id = id;
                self.dpb.find(id).map(|i| self.dpb.stores[i].pic.clone()).or_else(|| self.pending.as_ref().filter(|p| p.id == id).map(|p| p.pic.clone()))
            }
            None => None,
        };
        if pair.is_none() {
            store_id = self.dpb.new_id();
        }
        let coding = if h.field_pic {
            Coding::Fields
        } else if sps.mbaff {
            Coding::Mbaff
        } else {
            Coding::Frame
        };
        let field_mbs = if h.field_pic { wm * hm / 2 } else { wm * hm };
        let shared = Arc::new(SharedPic::empty(wm, hm, cwm, chm, coding, self.pool.clone()));
        let threads = self.thread_count(wm * hm);
        let st = frames::Start {
            sps: sps_arc.clone(),
            shared: shared.clone(),
            first_field,
            coding,
            structure,
            cur_poc: [top, bottom],
            store_id,
            n_mbs: field_mbs,
            threads,
            spare: self.spare_mbs.clone(),
            pool: self.pool.clone(),
        };
        let runner = if threads > 1 {
            // at most as many pictures at once as threads, and their samples (each twice: as
            // decoded, and as given) within a gigabyte
            let bytes = 2 * 2 * (wm * hm * 256 + 2 * wm * hm * cwm * chm);
            let at_once = ((1usize << 30) / bytes.max(1)).clamp(2, threads);
            self.reap(at_once - 1);
            let (r, handle) = frames::spawn(st);
            self.running.push_back(handle);
            r
        } else {
            frames::Runner::Here(Box::new(frames::Work::new(st)))
        };
        let meta = Arc::new(OutMeta {
            crop: sps.crop,
            sar: sps.vui.sar,
            depth_y: sps.bit_depth_luma as u8,
            chroma_format: sps.chroma_format_idc,
            full_range: sps.vui.full_range,
            matrix: sps.vui.matrix,
        });
        self.cur = Some(CurPic {
            shared,
            runner,
            store_id,
            structure,
            pair,
            is_ref: h.nal_ref_idc != 0,
            idr: h.idr,
            hdr: h.clone(),
            poc: [top, bottom],
            poc_msb: msb,
            frame_num_offset: offset,
            n_mbs: field_mbs,
            n_slices: 0,
            sps: sps_arc,
            meta,
        });
        Ok(())
    }

    /// The "non-existing" frames of a gap in frame_num (8.2.5.2, C.4.2). Only the last
    /// max_num_ref_frames of them can still be references, so only those are stored; the count
    /// state moves through all of them.
    fn fill_gap(&mut self, h: &SliceHeader, sps: &Sps, max_frame_num: u32) {
        let gap = (h.frame_num + max_frame_num - self.prev_ref_frame_num - 1) % max_frame_num;
        let keep = sps.max_num_ref_frames.max(1);
        let grey = self.grey_for(sps);
        let meta = Arc::new(OutMeta::default());
        let mut n = (self.prev_ref_frame_num + 1) % max_frame_num;
        for k in 0..gap {
            let (t, b) = self.poc.gap_frame(sps, n);
            if gap - k <= keep {
                self.dpb.update_wrap(n, max_frame_num);
                self.dpb.sliding_window(sps.max_num_ref_frames);
                self.dpb.remove_unused();
                let mut sink = Vec::new();
                while self.dpb.stores.len() >= self.dpb.size && self.dpb.bump(&mut sink) {}
                for s in sink {
                    self.output(s);
                }
                if self.dpb.stores.len() >= self.dpb.size {
                    // nothing could be output: the oldest unused store makes room
                    self.dpb.remove_unused();
                }
                let id = self.dpb.new_id();
                self.dpb.stores.push(FrameStore {
                    id,
                    pic: grey.clone(),
                    frame_num: n,
                    frame_num_wrap: n as i32,
                    lt_idx: 0,
                    refs: [SHORT; 2],
                    poc: [t, b],
                    has: [true; 2],
                    output: false,
                    non_existing: true,
                    bottom_first: false,
                    meta: meta.clone(),
                });
            }
            self.prev_ref_frame_num = n;
            n = (n + 1) % max_frame_num;
        }
    }

    /// Ends the current picture: deblocking, its motion kept, reference marking, storage and
    /// output (8.2.5, C.4.4, C.4.5).
    fn finish_picture(&mut self) -> Result<(), Error> {
        let Some(mut cur) = self.cur.take() else { return Ok(()) };
        let sps = cur.sps.clone();
        let max_frame_num = 1u32 << sps.log2_max_frame_num;
        // the rest of its work (deblocking, its motion kept) where it is decoded
        match std::mem::replace(&mut cur.runner, frames::Runner::Thread(std::sync::mpsc::channel().0)) {
            frames::Runner::Here(w) => w.finish(),
            frames::Runner::Thread(tx) => drop(tx),
        }
        let h = cur.hdr.clone();
        let mmco5 = h.mmco.as_ref().is_some_and(|ops| ops.iter().any(|m| m.op == 5));
        let mut poc = cur.poc;
        if mmco5 {
            // 8.2.1: after an mmco 5 the picture's counts start from 0
            let t = match cur.structure {
                0 => poc[0].min(poc[1]),
                1 => poc[0],
                _ => poc[1],
            };
            poc[0] -= t;
            poc[1] -= t;
        }
        self.poc.done(&sps, &h, cur.poc_msb, cur.frame_num_offset, mmco5, poc[0]);

        let field = cur.structure != 0;
        let fidx = if cur.structure == 2 { 1 } else { 0 };
        let pic = cur.shared.clone();
        let mut stores_out = Vec::new();

        // the current picture's marking (8.2.5.1)
        let mut cur_ref = UNUSED;
        let mut cur_lt = 0;
        if cur.is_ref {
            if cur.idr {
                // C.4.4: an IDR empties the buffer, its pictures output unless told not to
                for s in self.dpb.stores.iter_mut() {
                    s.refs = [UNUSED; 2];
                }
                if h.no_output_of_prior_pics {
                    self.dpb.stores.clear();
                } else {
                    self.dpb.flush(&mut stores_out);
                }
                self.dpb.max_lt_idx = if h.long_term_reference { Some(0) } else { None };
                cur_ref = if h.long_term_reference { LONG } else { SHORT };
            } else {
                self.dpb.update_wrap(h.frame_num, max_frame_num);
                let pair_first = cur.pair.and_then(|id| self.dpb.find(id));
                let first_short = pair_first.is_some_and(|i| self.dpb.stores[i].refs[1 - fidx] == SHORT);
                let info = CurInfo { structure: cur.structure, frame_num: h.frame_num, pair_store: cur.pair };
                let mut lt6 = None;
                match &h.mmco {
                    Some(ops) => {
                        lt6 = self.dpb.mmco(ops, &info, max_frame_num);
                    }
                    None => {
                        if !(field && first_short) {
                            self.dpb.sliding_window(sps.max_num_ref_frames);
                        }
                    }
                }
                match lt6 {
                    Some(idx) => {
                        cur_ref = LONG;
                        cur_lt = idx;
                    }
                    None => cur_ref = SHORT,
                }
                if mmco5 {
                    self.dpb.flush(&mut stores_out);
                }
            }
        }

        let output_needed = true;
        if let Some(pid) = cur.pair {
            // the second field joins its first in the same frame store
            if let Some(i) = self.dpb.find(pid) {
                let s = &mut self.dpb.stores[i];
                s.pic = pic;
                s.has[fidx] = true;
                s.poc[fidx] = poc[fidx];
                s.refs[fidx] = cur_ref;
                if cur_ref == LONG {
                    s.lt_idx = cur_lt;
                }
                if output_needed {
                    s.output = true;
                }
            } else if let Some(mut p) = self.pending.take().filter(|p| p.id == pid) {
                p.pic = pic;
                p.has[fidx] = true;
                p.poc[fidx] = poc[fidx];
                self.store_non_ref(p, &mut stores_out);
            }
        } else {
            let mut fs = FrameStore {
                id: cur.store_id,
                pic,
                frame_num: if mmco5 { 0 } else { h.frame_num },
                frame_num_wrap: if mmco5 { 0 } else { h.frame_num as i32 },
                lt_idx: cur_lt,
                refs: [UNUSED; 2],
                poc: [poc[0], poc[1]],
                has: [!field || fidx == 0, !field || fidx == 1],
                output: output_needed,
                non_existing: false,
                bottom_first: cur.structure == 2,
                meta: cur.meta.clone(),
            };
            if field {
                fs.refs[fidx] = cur_ref;
                fs.poc[1 - fidx] = poc[fidx];
            } else {
                fs.refs = [cur_ref; 2];
            }
            if cur.is_ref {
                // C.4.5.1
                self.dpb.remove_unused();
                while self.dpb.stores.len() >= self.dpb.size {
                    if !self.dpb.bump(&mut stores_out) {
                        break;
                    }
                }
                if self.dpb.stores.len() >= self.dpb.size {
                    // a stream with more references than its buffer: the oldest goes
                    if let Some(i) = (0..self.dpb.stores.len()).min_by_key(|&i| self.dpb.stores[i].frame_num_wrap) {
                        let s = self.dpb.stores.remove(i);
                        if s.output {
                            stores_out.push(s);
                        }
                    }
                }
                self.dpb.stores.push(fs);
            } else if field {
                // C.4.5.2: a non-reference first field waits for its second
                self.pending = Some(fs);
            } else {
                self.store_non_ref(fs, &mut stores_out);
            }
        }
        if cur.is_ref {
            self.prev_ref_frame_num = if mmco5 { 0 } else { h.frame_num };
        }
        self.prev = PrevPic { valid: true, structure: cur.structure, frame_num: h.frame_num, is_ref: cur.is_ref, store_id: cur.store_id, paired: cur.pair.is_some(), mmco5 };
        // shown in the order they come: nothing to wait for (a first field waits for its second)
        let in_order = self.low_delay || sps.poc_type == 2 || sps.vui.max_num_reorder_frames == Some(0);
        if in_order && !(field && cur.pair.is_none()) {
            while self.dpb.bump(&mut stores_out) {}
        }
        for s in stores_out {
            self.output(s);
        }
        Ok(())
    }

    /// C.4.5.2 for a non-reference frame (or a pair, or an unpaired field).
    fn store_non_ref(&mut self, fs: FrameStore, out: &mut Vec<FrameStore>) {
        self.dpb.remove_unused();
        let mut fs = Some(fs);
        while let Some(f) = fs.take() {
            if self.dpb.stores.len() < self.dpb.size {
                self.dpb.stores.push(f);
                break;
            }
            let lowest = self.dpb.stores.iter().filter(|s| s.output).all(|s| f.poc() < s.poc());
            if lowest {
                out.push(f);
                break;
            }
            if !self.dpb.bump(out) {
                // nothing to output and no room (a stream with too many references): out it goes
                out.push(f);
                break;
            }
            fs = Some(f);
        }
    }

    fn flush_pending(&mut self) {
        if let Some(p) = self.pending.take() {
            let mut out = Vec::new();
            self.store_non_ref(p, &mut out);
            for s in out {
                self.output(s);
            }
        }
    }

    /// A store due for output: given by `give_due` once it is decoded.
    fn output(&mut self, s: FrameStore) {
        if !s.non_existing {
            self.due.push_back(s);
        }
    }

    /// The pictures due that are decoded, in output order, up to the first still being decoded; all of them when
    /// `wait`. A call that waited for the picture it brought would decode one picture at a time however many threads
    /// there are: a B picture nothing is made from is due at once. Those not given are few: a picture still being
    /// decoded is one of at most `threads` at once.
    fn give_due(&mut self, wait: bool) {
        while self.due.front().is_some_and(|s| wait || s.pic.is_done()) {
            if let Some(s) = self.due.pop_front() {
                self.give(&s);
            }
        }
    }

    /// The cropped frame of a store (C.4.5.3 step 2), in `Frame`'s planes.
    fn give(&mut self, s: &FrameStore) {
        prof::stage!(9);
        let p = &s.pic;
        let m = &s.meta;
        let [cl, cr, ct, cb] = m.crop;
        let w = (p.w as u32).saturating_sub(cl + cr).max(1);
        let h = (p.h as u32).saturating_sub(ct + cb).max(1);
        let (sx, sy) = match m.chroma_format {
            1 => (true, true),
            2 => (true, false),
            _ => (false, false),
        };
        let mono = m.chroma_format == 0;
        let (sx, sy) = if mono { (true, true) } else { (sx, sy) };
        let cw = ((w + sx as u32) >> sx as u32) as usize;
        let chh = ((h + sy as u32) >> sy as u32) as usize;
        let mut planes: [Vec<u16>; 3] = [(w * h) as usize, cw * chh, cw * chh].map(|n| self.spare_planes.take(n));
        // an unpaired field: its rows stand in for the missing field's
        let only = match s.has {
            [true, false] => Some(0usize),
            [false, true] => Some(1usize),
            _ => None,
        };
        let row_of = |y: usize, hh: usize| -> usize {
            match only {
                Some(par) => ((y & !1) + par).min(hh - 1),
                None => y,
            }
        };
        for y in ct as usize..(ct + h) as usize {
            let yy = row_of(y, p.h);
            planes[0].extend_from_slice(&p.row(0, yy)[cl as usize..(cl + w) as usize]);
        }
        let grey = 1u16 << (m.depth_y.max(8) - 1);
        for c in 1..3 {
            if mono {
                planes[c].resize(cw * chh, grey);
                continue;
            }
            let x0 = (cl >> sx as u32) as usize;
            let y0 = (ct >> sy as u32) as usize;
            for y in y0..y0 + chh {
                let yy = row_of(y, p.ch);
                planes[c].extend_from_slice(&p.row(c, yy)[x0..x0 + cw]);
            }
        }
        // VP9's color_space numbering for the player (picture.rs Matrix::from_vp9)
        let color_space = match m.matrix {
            0 => 7,
            1 => 2,
            5 | 6 => 1,
            7 => 4,
            9 | 10 => 5,
            _ => 0,
        };
        let (sw, sh) = m.sar;
        let (dw, dh) = if sw > sh { ((w as u64 * sw as u64 / sh.max(1) as u64) as u32, h) } else if sh > sw { (w, (h as u64 * sh as u64 / sw.max(1) as u64) as u32) } else { (w, h) };
        self.out.push_back(Frame {
            width: w,
            height: h,
            display_width: dw.max(1),
            display_height: dh.max(1),
            bit_depth: m.depth_y,
            subsampling_x: sx,
            subsampling_y: sy,
            color_space,
            full_range: m.full_range,
            planes: planes.map(|p| Samples::of(p, &self.spare_planes)),
        });
    }
}

impl Drop for Decoder {
    /// The pictures still on threads are let finish (their slices end with the picture).
    fn drop(&mut self) {
        self.cur = None;
        for h in self.running.drain(..) {
            let _ = h.join();
        }
    }
}

/// A macroblock's chroma width and height in samples (MbWidthC, MbHeightC; 0 for 4:0:0, here
/// kept at 4:2:0's so the planes exist).
pub fn chroma_mb(sps: &Sps) -> (usize, usize) {
    match sps.chroma_array_type() {
        2 => (8, 16),
        3 => (16, 16),
        _ => (8, 8),
    }
}
