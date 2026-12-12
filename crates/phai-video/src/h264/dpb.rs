//! The decoded picture buffer: picture order counts (8.2.1), picture numbers (8.2.4.1), the
//! reference lists' initialization and modification (8.2.4.2, 8.2.4.3), reference marking by
//! sliding window and by memory management operations (8.2.5), gaps in frame_num (8.2.5.2), and
//! output in order by the "bumping" process of C.4.
//!
//! The buffer holds at most `size` frame stores (from the level, never from the stream alone),
//! so it never grows with the length of a stream.

use super::params::Sps;
use super::pic::{ref_id, SharedPic};
use super::slice::{Mmco, SliceHeader};
use std::sync::Arc;

pub const UNUSED: u8 = 0;
pub const SHORT: u8 = 1;
pub const LONG: u8 = 2;

/// What an output frame needs besides its samples.
#[derive(Clone, Debug, Default)]
pub struct OutMeta {
    pub crop: [u32; 4],
    pub sar: (u16, u16),
    pub depth_y: u8,
    pub chroma_format: u32,
    pub full_range: bool,
    pub matrix: u8,
}

/// A frame buffer: a frame, a complementary field pair, or one field.
#[derive(Clone)]
pub struct FrameStore {
    pub id: u32,
    pub pic: Arc<SharedPic>,
    pub frame_num: u32,
    pub frame_num_wrap: i32,
    pub lt_idx: u32,
    /// Per field (top, bottom): UNUSED, SHORT or LONG.
    pub refs: [u8; 2],
    pub poc: [i32; 2],
    pub has: [bool; 2],
    pub output: bool,
    pub non_existing: bool,
    /// The first field decoded is the bottom one.
    pub bottom_first: bool,
    pub meta: Arc<OutMeta>,
}

impl FrameStore {
    pub fn is_ref(&self) -> bool {
        self.refs[0] != UNUSED || self.refs[1] != UNUSED
    }
    fn any(&self, kind: u8) -> bool {
        (self.has[0] && self.refs[0] == kind) || (self.has[1] && self.refs[1] == kind)
    }
    /// Both fields present and marked `kind` (a reference frame or complementary pair).
    fn frame_is(&self, kind: u8) -> bool {
        self.has[0] && self.has[1] && self.refs[0] == kind && self.refs[1] == kind
    }
    /// PicOrderCnt() of the frame store (8-1): the smaller of its fields' counts, or its one field's.
    pub fn poc(&self) -> i32 {
        match (self.has[0], self.has[1]) {
            (true, true) => self.poc[0].min(self.poc[1]),
            (true, false) => self.poc[0],
            (false, true) => self.poc[1],
            _ => i32::MAX,
        }
    }
}

/// An entry of a reference picture list: a frame or one field of a frame store.
#[derive(Clone)]
pub struct RefPic {
    pub pic: Arc<SharedPic>,
    pub store: u32,
    /// 0 frame, 1 top field, 2 bottom field.
    pub structure: u8,
    pub long: bool,
    /// The frame's or field's PicOrderCnt, and the frame's two field counts.
    pub poc: i32,
    pub field_poc: [i32; 2],
    pub pic_num: i32,
    pub lt_pic_num: i32,
    /// No picture was there ("no reference picture"): a grey stand-in.
    pub missing: bool,
}

impl RefPic {
    pub fn id(&self) -> u32 {
        ref_id(self.store, self.structure)
    }
}

/// The picture order count's state carried from picture to picture (8.2.1).
#[derive(Clone, Debug, Default)]
pub struct PocState {
    prev_msb: i32,
    prev_lsb: i32,
    prev_frame_num_offset: i32,
    prev_frame_num: u32,
}

impl PocState {
    /// TopFieldOrderCnt and BottomFieldOrderCnt of the current picture (8.2.1.1 to 8.2.1.3), and
    /// the values the next picture's count needs, kept in `self` by `done`.
    pub fn compute(&self, sps: &Sps, h: &SliceHeader) -> (i32, i32, i32, i32) {
        let max_frame_num = 1i64 << sps.log2_max_frame_num;
        match sps.poc_type {
            0 => {
                let (pmsb, plsb) = if h.idr { (0, 0) } else { (self.prev_msb, self.prev_lsb) };
                let max = 1i32 << sps.log2_max_poc_lsb;
                let lsb = h.poc_lsb as i32;
                let msb = if lsb < plsb && plsb - lsb >= max / 2 {
                    pmsb.wrapping_add(max)
                } else if lsb > plsb && lsb - plsb > max / 2 {
                    pmsb.wrapping_sub(max)
                } else {
                    pmsb
                };
                let top = msb.wrapping_add(lsb);
                let bottom = if !h.field_pic { top.wrapping_add(h.delta_poc_bottom) } else { top };
                (top, bottom, msb, 0)
            }
            _ => {
                let offset = if h.idr {
                    0
                } else if self.prev_frame_num > h.frame_num {
                    (self.prev_frame_num_offset as i64 + max_frame_num) as i32
                } else {
                    self.prev_frame_num_offset
                };
                let (top, bottom) = if sps.poc_type == 1 {
                    let n = sps.offset_for_ref_frame.len() as i64;
                    let mut abs = if n != 0 { offset as i64 + h.frame_num as i64 } else { 0 };
                    if h.nal_ref_idc == 0 && abs > 0 {
                        abs -= 1;
                    }
                    let mut expected: i64 = 0;
                    if abs > 0 {
                        let delta_cycle: i64 = sps.offset_for_ref_frame.iter().map(|&v| v as i64).sum();
                        let cycle = (abs - 1) / n;
                        let in_cycle = (abs - 1) % n;
                        expected = cycle * delta_cycle;
                        for i in 0..=in_cycle as usize {
                            expected += sps.offset_for_ref_frame[i] as i64;
                        }
                    }
                    if h.nal_ref_idc == 0 {
                        expected += sps.offset_for_non_ref_pic as i64;
                    }
                    let t2b = sps.offset_for_top_to_bottom_field as i64;
                    if !h.field_pic {
                        let top = expected + h.delta_poc[0] as i64;
                        (top, top + t2b + h.delta_poc[1] as i64)
                    } else if !h.bottom_field {
                        let top = expected + h.delta_poc[0] as i64;
                        (top, top)
                    } else {
                        let b = expected + t2b + h.delta_poc[0] as i64;
                        (b, b)
                    }
                } else {
                    let t = if h.idr {
                        0
                    } else if h.nal_ref_idc == 0 {
                        2 * (offset as i64 + h.frame_num as i64) - 1
                    } else {
                        2 * (offset as i64 + h.frame_num as i64)
                    };
                    (t, t)
                };
                let c = |v: i64| v.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
                (c(top), c(bottom), 0, offset)
            }
        }
    }

    /// Keeps what the next picture's count needs (after the current one is decoded). `poc` is the
    /// picture's (top, bottom) after an mmco 5 changed them.
    #[allow(clippy::too_many_arguments)]
    pub fn done(&mut self, sps: &Sps, h: &SliceHeader, msb: i32, frame_num_offset: i32, mmco5: bool, top_after: i32) {
        if sps.poc_type == 0 {
            if h.nal_ref_idc != 0 {
                if mmco5 {
                    self.prev_msb = 0;
                    self.prev_lsb = if h.field_pic && h.bottom_field { 0 } else { top_after };
                } else {
                    self.prev_msb = msb;
                    self.prev_lsb = h.poc_lsb as i32;
                }
            }
        } else if mmco5 {
            self.prev_frame_num_offset = 0;
            self.prev_frame_num = 0;
        } else {
            self.prev_frame_num_offset = frame_num_offset;
            self.prev_frame_num = h.frame_num;
        }
    }

    /// A "non-existing" frame of a gap in frame_num (8.2.5.2) moves the count on as a reference
    /// frame with that frame_num would; gives its (top, bottom).
    pub fn gap_frame(&mut self, sps: &Sps, frame_num: u32) -> (i32, i32) {
        let h = SliceHeader {
            nal_unit_type: 1,
            nal_ref_idc: 1,
            idr: false,
            first_mb: 0,
            slice_type: 0,
            pps_id: 0,
            frame_num,
            field_pic: false,
            bottom_field: false,
            idr_pic_id: 0,
            poc_lsb: 0,
            delta_poc_bottom: 0,
            delta_poc: [0; 2],
            redundant_pic_cnt: 0,
            direct_spatial: false,
            num_ref_idx_active: [0; 2],
            modification: [Vec::new(), Vec::new()],
            weights: None,
            no_output_of_prior_pics: false,
            long_term_reference: false,
            mmco: None,
            cabac_init_idc: 0,
            slice_qp: 0,
            disable_deblocking_filter_idc: 0,
            alpha_offset: 0,
            beta_offset: 0,
            slice_group_change_cycle: 0,
            data_bit: 0,
        };
        if sps.poc_type == 0 {
            // the count is not inferred for type 0 (8.2.5.2); these frames are never output
            return (0, 0);
        }
        let (t, b, msb, off) = self.compute(sps, &h);
        self.done(sps, &h, msb, off, false, t);
        (t, b)
    }
}

/// What the marking of the current picture needs to know of it.
pub struct CurInfo {
    /// 0 frame, 1 top, 2 bottom.
    pub structure: u8,
    pub frame_num: u32,
    /// The store of its first field when it is a second field.
    pub pair_store: Option<u32>,
}

pub struct Dpb {
    pub stores: Vec<FrameStore>,
    pub size: usize,
    /// MaxLongTermFrameIdx; None: "no long-term frame indices".
    pub max_lt_idx: Option<u32>,
    pub next_id: u32,
}

impl Dpb {
    pub fn new() -> Dpb {
        Dpb { stores: Vec::new(), size: 1, max_lt_idx: None, next_id: 1 }
    }

    pub fn new_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = if self.next_id >= (1 << 29) { 1 } else { self.next_id + 1 };
        id
    }

    pub fn find(&self, id: u32) -> Option<usize> {
        self.stores.iter().position(|s| s.id == id)
    }

    /// Empties the frame buffers that are neither for output nor for reference (C.4.4).
    pub fn remove_unused(&mut self) {
        self.stores.retain(|s| s.output || s.is_ref());
    }

    /// The "bumping" process (C.4.5.3): outputs the store with the smallest count; false when
    /// none waits for output.
    pub fn bump(&mut self, out: &mut Vec<FrameStore>) -> bool {
        let mut best: Option<usize> = None;
        for (i, s) in self.stores.iter().enumerate() {
            if s.output && best.is_none_or(|b| s.poc() < self.stores[b].poc()) {
                best = Some(i);
            }
        }
        let Some(i) = best else { return false };
        self.stores[i].output = false;
        out.push(self.stores[i].clone());
        if !self.stores[i].is_ref() {
            self.stores.remove(i);
        }
        true
    }

    /// Outputs everything waiting and empties the buffer (end of stream, IDR, mmco 5).
    pub fn flush(&mut self, out: &mut Vec<FrameStore>) {
        self.remove_unused();
        while self.bump(out) {}
        self.stores.clear();
    }

    /// FrameNumWrap of every short-term store against the current frame_num (8-27).
    pub fn update_wrap(&mut self, frame_num: u32, max_frame_num: u32) {
        for s in self.stores.iter_mut() {
            if s.any(SHORT) {
                s.frame_num_wrap = if s.frame_num > frame_num { s.frame_num as i32 - max_frame_num as i32 } else { s.frame_num as i32 };
            }
        }
    }

    fn num_ref_frames(&self) -> (usize, usize) {
        let st = self.stores.iter().filter(|s| s.any(SHORT)).count();
        let lt = self.stores.iter().filter(|s| s.any(LONG)).count();
        (st, lt)
    }

    /// The sliding window (8.2.5.3), before the current picture is stored. `exclude` is the
    /// current picture's own store (a second field is not counted against itself).
    pub fn sliding_window(&mut self, max_num_ref_frames: u32) {
        let (st, lt) = self.num_ref_frames();
        if st + lt >= max_num_ref_frames.max(1) as usize && st > 0 {
            let mut best: Option<usize> = None;
            for (i, s) in self.stores.iter().enumerate() {
                if s.any(SHORT) && best.is_none_or(|b| s.frame_num_wrap < self.stores[b].frame_num_wrap) {
                    best = Some(i);
                }
            }
            if let Some(i) = best {
                let s = &mut self.stores[i];
                for f in 0..2 {
                    if s.refs[f] == SHORT {
                        s.refs[f] = UNUSED;
                    }
                }
            }
        }
    }

    /// Short-term picture numbers (8.2.4.1) of field `f` (0 top, 1 bottom) of a store, seen from a
    /// current picture of `structure`.
    fn pic_num(s: &FrameStore, f: usize, structure: u8) -> i32 {
        if structure == 0 {
            s.frame_num_wrap
        } else if f + 1 == structure as usize {
            2 * s.frame_num_wrap + 1
        } else {
            2 * s.frame_num_wrap
        }
    }

    fn lt_pic_num(s: &FrameStore, f: usize, structure: u8) -> i32 {
        if structure == 0 {
            s.lt_idx as i32
        } else if f + 1 == structure as usize {
            2 * s.lt_idx as i32 + 1
        } else {
            2 * s.lt_idx as i32
        }
    }

    /// Finds the short-term picture with PicNum `num`: (store index, field or 2 for the frame).
    fn find_short(&self, num: i32, structure: u8) -> Option<(usize, usize)> {
        for (i, s) in self.stores.iter().enumerate() {
            if structure == 0 {
                if s.frame_is(SHORT) && s.frame_num_wrap == num {
                    return Some((i, 2));
                }
            } else {
                for f in 0..2 {
                    if s.has[f] && s.refs[f] == SHORT && Self::pic_num(s, f, structure) == num {
                        return Some((i, f));
                    }
                }
            }
        }
        None
    }

    fn find_long(&self, num: i32, structure: u8) -> Option<(usize, usize)> {
        for (i, s) in self.stores.iter().enumerate() {
            if structure == 0 {
                if s.frame_is(LONG) && s.lt_idx as i32 == num {
                    return Some((i, 2));
                }
            } else {
                for f in 0..2 {
                    if s.has[f] && s.refs[f] == LONG && Self::lt_pic_num(s, f, structure) == num {
                        return Some((i, f));
                    }
                }
            }
        }
        None
    }

    /// Marks long-term pictures with LongTermFrameIdx `idx` unused, except the field paired with
    /// `keep_store` (8.2.5.4.3, 8.2.5.4.6).
    fn free_lt_idx(&mut self, idx: u32, keep_store: Option<u32>) {
        for s in self.stores.iter_mut() {
            if s.any(LONG) && s.lt_idx == idx && Some(s.id) != keep_store {
                for f in 0..2 {
                    if s.refs[f] == LONG {
                        s.refs[f] = UNUSED;
                    }
                }
            }
        }
    }

    /// The memory management operations (8.2.5.4) other than 5 and 6's marking of the current
    /// picture; gives the LongTermFrameIdx of an mmco 6 (applied by the caller to the current).
    pub fn mmco(&mut self, ops: &[Mmco], cur: &CurInfo, max_frame_num: u32) -> Option<u32> {
        let structure = cur.structure;
        let curr_pic_num = if structure == 0 { cur.frame_num as i32 } else { 2 * cur.frame_num as i32 + 1 };
        let _ = max_frame_num;
        let mut lt_for_current = None;
        for m in ops {
            match m.op {
                1 => {
                    let num = curr_pic_num - (m.difference_of_pic_nums_minus1 as i32 + 1);
                    if let Some((i, f)) = self.find_short(num, structure) {
                        let s = &mut self.stores[i];
                        if f == 2 {
                            s.refs = [UNUSED; 2];
                        } else {
                            s.refs[f] = UNUSED;
                        }
                    }
                }
                2 => {
                    if let Some((i, f)) = self.find_long(m.long_term_pic_num as i32, structure) {
                        let s = &mut self.stores[i];
                        if f == 2 {
                            s.refs = [UNUSED; 2];
                        } else {
                            s.refs[f] = UNUSED;
                        }
                    }
                }
                3 => {
                    let num = curr_pic_num - (m.difference_of_pic_nums_minus1 as i32 + 1);
                    if let Some((i, f)) = self.find_short(num, structure) {
                        let id = self.stores[i].id;
                        // a long-term index already used elsewhere is freed, unless by the other
                        // field of this same frame
                        let other_same = f != 2 && {
                            let s = &self.stores[i];
                            s.refs[1 - f] == LONG && s.lt_idx == m.long_term_frame_idx
                        };
                        self.free_lt_idx(m.long_term_frame_idx, if other_same { Some(id) } else { None });
                        let s = &mut self.stores[i];
                        if f == 2 {
                            s.refs = [LONG; 2];
                        } else {
                            if s.refs[1 - f] == LONG && s.lt_idx != m.long_term_frame_idx {
                                // the other field keeps its own index only if it matches; otherwise it is freed
                                s.refs[1 - f] = UNUSED;
                            }
                            s.refs[f] = LONG;
                        }
                        s.lt_idx = m.long_term_frame_idx;
                    }
                }
                4 => {
                    let max = m.max_long_term_frame_idx_plus1;
                    for s in self.stores.iter_mut() {
                        if s.any(LONG) && s.lt_idx + 1 > max {
                            for f in 0..2 {
                                if s.refs[f] == LONG {
                                    s.refs[f] = UNUSED;
                                }
                            }
                        }
                    }
                    self.max_lt_idx = if max == 0 { None } else { Some(max - 1) };
                }
                5 => {
                    for s in self.stores.iter_mut() {
                        s.refs = [UNUSED; 2];
                    }
                    self.max_lt_idx = None;
                }
                6 => {
                    self.free_lt_idx(m.long_term_frame_idx, cur.pair_store);
                    lt_for_current = Some(m.long_term_frame_idx);
                }
                _ => {}
            }
        }
        lt_for_current
    }

    fn entry(s: &FrameStore, structure: u8, long: bool, cur_structure: u8) -> RefPic {
        let poc = match structure {
            0 => s.poc[0].min(s.poc[1]),
            1 => s.poc[0],
            _ => s.poc[1],
        };
        let f = if structure == 2 { 1 } else { 0 };
        RefPic {
            pic: s.pic.clone(),
            store: s.id,
            structure,
            long,
            poc,
            field_poc: s.poc,
            pic_num: Self::pic_num(s, f, cur_structure),
            lt_pic_num: Self::lt_pic_num(s, f, cur_structure),
            missing: s.non_existing,
        }
    }

    /// 8.2.4.2.5: fields taken from a list of frame stores, alternating parity, starting with the
    /// current field's parity.
    fn fields_from(&self, frames: &[usize], kind: u8, cur_structure: u8, out: &mut Vec<RefPic>) {
        let same = (cur_structure - 1) as usize;
        let mut idx = [0usize, 0usize];
        let mut parity = same;
        let avail = |s: &FrameStore, f: usize| s.has[f] && s.refs[f] == kind;
        loop {
            // the next field of `parity`
            let mut found = None;
            while idx[parity] < frames.len() {
                let s = &self.stores[frames[idx[parity]]];
                idx[parity] += 1;
                if avail(s, parity) {
                    found = Some(s);
                    break;
                }
            }
            match found {
                Some(s) => {
                    out.push(Self::entry(s, parity as u8 + 1, kind == LONG, cur_structure));
                    parity = 1 - parity;
                }
                None => {
                    // none of this parity left: the rest of the other parity in order
                    let other = 1 - parity;
                    while idx[other] < frames.len() {
                        let s = &self.stores[frames[idx[other]]];
                        idx[other] += 1;
                        if avail(s, other) {
                            out.push(Self::entry(s, other as u8 + 1, kind == LONG, cur_structure));
                        }
                    }
                    break;
                }
            }
        }
    }

    /// The initial reference lists (8.2.4.2). `cur_poc` is PicOrderCnt(CurrPic); `poc_type0`
    /// leaves "non-existing" frames out of B lists.
    pub fn init_lists(&self, slice_type: u32, structure: u8, cur_poc: i32, poc_type0: bool) -> [Vec<RefPic>; 2] {
        let mut l0 = Vec::new();
        let mut l1 = Vec::new();
        let is_b = slice_type == super::slice::B;
        if structure == 0 {
            if !is_b {
                let mut st: Vec<&FrameStore> = self.stores.iter().filter(|s| s.frame_is(SHORT)).collect();
                st.sort_by(|a, b| b.frame_num_wrap.cmp(&a.frame_num_wrap));
                let mut lt: Vec<&FrameStore> = self.stores.iter().filter(|s| s.frame_is(LONG)).collect();
                lt.sort_by_key(|s| s.lt_idx);
                for s in st {
                    l0.push(Self::entry(s, 0, false, 0));
                }
                for s in lt {
                    l0.push(Self::entry(s, 0, true, 0));
                }
            } else {
                let st: Vec<&FrameStore> = self.stores.iter().filter(|s| s.frame_is(SHORT) && !(poc_type0 && s.non_existing)).collect();
                let mut before: Vec<&FrameStore> = st.iter().copied().filter(|s| s.poc() < cur_poc).collect();
                let mut after: Vec<&FrameStore> = st.iter().copied().filter(|s| s.poc() >= cur_poc).collect();
                before.sort_by(|a, b| b.poc().cmp(&a.poc()));
                after.sort_by_key(|s| s.poc());
                let mut lt: Vec<&FrameStore> = self.stores.iter().filter(|s| s.frame_is(LONG)).collect();
                lt.sort_by_key(|s| s.lt_idx);
                for s in before.iter().chain(after.iter()) {
                    l0.push(Self::entry(s, 0, false, 0));
                }
                // list 1: after the current first, then before
                let after1: Vec<&FrameStore> = st.iter().copied().filter(|s| s.poc() > cur_poc).collect();
                let mut after1 = after1;
                after1.sort_by_key(|s| s.poc());
                let mut before1: Vec<&FrameStore> = st.iter().copied().filter(|s| s.poc() <= cur_poc).collect();
                before1.sort_by(|a, b| b.poc().cmp(&a.poc()));
                for s in after1.iter().chain(before1.iter()) {
                    l1.push(Self::entry(s, 0, false, 0));
                }
                for s in lt {
                    l0.push(Self::entry(s, 0, true, 0));
                    l1.push(Self::entry(s, 0, true, 0));
                }
            }
        } else {
            let mut lt: Vec<usize> = (0..self.stores.len()).filter(|&i| self.stores[i].any(LONG)).collect();
            lt.sort_by_key(|&i| self.stores[i].lt_idx);
            if !is_b {
                let mut st: Vec<usize> = (0..self.stores.len()).filter(|&i| self.stores[i].any(SHORT)).collect();
                st.sort_by(|&a, &b| self.stores[b].frame_num_wrap.cmp(&self.stores[a].frame_num_wrap));
                self.fields_from(&st, SHORT, structure, &mut l0);
                self.fields_from(&lt, LONG, structure, &mut l0);
            } else {
                // the count of a reference entry: of the fields marked as reference
                let epoc = |s: &FrameStore| {
                    let a = s.has[0] && s.refs[0] != UNUSED;
                    let b = s.has[1] && s.refs[1] != UNUSED;
                    match (a, b) {
                        (true, true) => s.poc[0].min(s.poc[1]),
                        (true, false) => s.poc[0],
                        (false, true) => s.poc[1],
                        _ => s.poc(),
                    }
                };
                let st: Vec<usize> = (0..self.stores.len()).filter(|&i| self.stores[i].any(SHORT) && !(poc_type0 && self.stores[i].non_existing)).collect();
                let mut b0: Vec<usize> = st.iter().copied().filter(|&i| epoc(&self.stores[i]) <= cur_poc).collect();
                b0.sort_by(|&a, &b| epoc(&self.stores[b]).cmp(&epoc(&self.stores[a])));
                let mut a0: Vec<usize> = st.iter().copied().filter(|&i| epoc(&self.stores[i]) > cur_poc).collect();
                a0.sort_by_key(|&i| epoc(&self.stores[i]));
                let list0: Vec<usize> = b0.iter().chain(a0.iter()).copied().collect();
                let list1: Vec<usize> = a0.iter().chain(b0.iter()).copied().collect();
                self.fields_from(&list0, SHORT, structure, &mut l0);
                self.fields_from(&lt, LONG, structure, &mut l0);
                self.fields_from(&list1, SHORT, structure, &mut l1);
                self.fields_from(&lt, LONG, structure, &mut l1);
            }
        }
        if is_b && l1.len() > 1 && l0.len() == l1.len() && l0.iter().zip(l1.iter()).all(|(a, b)| a.id() == b.id()) {
            l1.swap(0, 1);
        }
        [l0, l1]
    }

    /// The modification of a list (8.2.4.3) and its cut to `n` entries; entries still missing
    /// are filled with `fill` (a stand-in for "no reference picture").
    #[allow(clippy::too_many_arguments)]
    pub fn modify(&self, list: &mut Vec<RefPic>, mods: &[(u32, u32)], n: usize, structure: u8, frame_num: u32, max_frame_num: u32, fill: &RefPic) {
        list.truncate(n);
        let (curr_pic_num, max_pic_num) = if structure == 0 { (frame_num as i32, max_frame_num as i32) } else { (2 * frame_num as i32 + 1, 2 * max_frame_num as i32) };
        let mut pred = curr_pic_num;
        let mut idx = 0usize;
        for &(op, val) in mods {
            if idx >= n {
                break;
            }
            let pic = match op {
                0 | 1 => {
                    let d = val as i64 + 1;
                    let mut no_wrap = if op == 0 { pred as i64 - d } else { pred as i64 + d };
                    if no_wrap < 0 {
                        no_wrap += max_pic_num as i64;
                    } else if no_wrap >= max_pic_num as i64 {
                        no_wrap -= max_pic_num as i64;
                    }
                    pred = no_wrap as i32;
                    let num = if no_wrap > curr_pic_num as i64 { no_wrap - max_pic_num as i64 } else { no_wrap } as i32;
                    match self.find_short(num, structure) {
                        Some((i, f)) => {
                            let st = if f == 2 { 0 } else { f as u8 + 1 };
                            Some(Self::entry(&self.stores[i], st, false, structure))
                        }
                        None => None,
                    }
                }
                _ => match self.find_long(val as i32, structure) {
                    Some((i, f)) => {
                        let st = if f == 2 { 0 } else { f as u8 + 1 };
                        Some(Self::entry(&self.stores[i], st, true, structure))
                    }
                    None => None,
                },
            };
            let pic = match pic {
                Some(p) => p,
                None => {
                    // a picture the stream names but does not have: a stand-in keeps the
                    // indices of the rest in place
                    let mut f = fill.clone();
                    f.missing = true;
                    f.pic_num = i32::MIN;
                    f.lt_pic_num = i32::MIN;
                    f
                }
            };
            list.insert(idx, pic.clone());
            idx += 1;
            // the same picture further on is removed
            let mut k = idx;
            while k < list.len() {
                let same = if op < 2 { !list[k].long && list[k].id() == pic.id() && !pic.missing } else { list[k].long && list[k].id() == pic.id() && !pic.missing };
                if same {
                    list.remove(k);
                } else {
                    k += 1;
                }
            }
            list.truncate(n.max(idx));
        }
        list.truncate(n);
        while list.len() < n {
            let mut f = list.first().cloned().unwrap_or_else(|| fill.clone());
            f.missing = true;
            list.push(f);
        }
    }
}

impl Default for Dpb {
    fn default() -> Self {
        Self::new()
    }
}
