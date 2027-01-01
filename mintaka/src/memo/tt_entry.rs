use crate::utils::depth::Depth;
use crate::utils::score_kind::ScoreKind;
use rusty_renju::assert_struct_sizes;
use rusty_renju::hash_key::HashKey;
use rusty_renju::notation::pos::MaybePos;
use rusty_renju::notation::score::MaybeScore;
use std::simd::Simd;
use std::simd::cmp::SimdPartialEq;
use std::sync::atomic::{AtomicU64, Ordering};

const KEY_SIZE: usize = 21;
const KEY_MASK: u64 = !(u64::MAX << KEY_SIZE as u64);
const KEY_SHIFT: u64 = 64 - KEY_SIZE as u64;

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum TTDepth {
    Eval,
    Pvs(Depth),
    Quiescence(u8),
    Proven,
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
#[repr(C, align(8))]
pub struct TTEntry {
    pub best_move: MaybePos, // 8
    flags: u8, // age(4), is_qsearch(1), is_pv(1), score_kind(2)
    depth: u16, // 16
    pub eval: i16, // 16
    pub score: i16, // 16
}

impl TTEntry {
    pub const MAX_AGE: u8 = 0b1111;

    const DEPTH_SHIFT: u32 = (Depth::SCALE / 256).ilog2();
    const EVAL_ONLY_DEPTH: u16 = u16::MAX - 1;

    pub fn new(
        age: u8,
        best_move: MaybePos,
        depth: TTDepth,
        score_kind: Option<ScoreKind>,
        eval: MaybeScore,
        score: MaybeScore,
        is_pv: bool,
    ) -> Self {
        let (depth, is_qsearch) = match depth {
            TTDepth::Eval => (Self::EVAL_ONLY_DEPTH, true),
            TTDepth::Pvs(depth) => ((depth.value() >> Self::DEPTH_SHIFT) as u16, false),
            TTDepth::Quiescence(depth) => (u16::from(depth), true),
            TTDepth::Proven => (u16::MAX, true),
        };

        let flags = (age << 4) | ((is_qsearch as u8) << 3) | ((is_pv as u8) << 2)
            | score_kind.map_or(0, u8::from);

        Self {
            best_move,
            flags,
            depth,
            eval: eval.unwrap_unchecked() as i16,
            score: score.unwrap_unchecked() as i16,
        }
    }

    pub fn age(&self) -> u8 {
        self.flags >> 4
    }

    pub fn is_pv(&self) -> bool {
        self.flags & 0b0100 != 0
    }

    pub fn score_kind(&self) -> Option<ScoreKind> {
        match self.flags & 0b11 {
            1 => Some(ScoreKind::UpperBound),
            2 => Some(ScoreKind::LowerBound),
            3 => Some(ScoreKind::Exact),
            _ => None,
        }
    }

    pub fn depth(&self) -> TTDepth {
        match (self.flags & 0b1000 != 0, self.depth) {
            (false, depth) => TTDepth::Pvs(Depth::from_value(i32::from(depth) << Self::DEPTH_SHIFT)),
            (true, u16::MAX) => TTDepth::Proven,
            (true, Self::EVAL_ONLY_DEPTH) => TTDepth::Eval,
            (true, depth) => TTDepth::Quiescence(depth as u8),
        }
    }
}

assert_struct_sizes!(TTEntry, size=8, align=8);

impl From<TTEntry> for u64 {
    fn from(value: TTEntry) -> Self {
        unsafe { std::mem::transmute(value) }
    }
}

impl From<u64> for TTEntry {
    fn from(value: u64) -> Self {
        unsafe { std::mem::transmute(value) }
    }
}

#[derive(Debug)]
#[repr(C, align(64))]
pub struct TTEntryBucket {
    signatures: [AtomicU64; 2],
    entries: [AtomicU64; 6]
}

assert_struct_sizes!(TTEntryBucket, size=64, align=64);

impl TTEntryBucket {
    pub const BUCKET_SIZE: usize = 6;

    const SIGNATURE_SHIFTS: [u64; 8] = [0, 21, 42, 0, 21, 42, 0, 0];

    const ENTRY_HASH_MUL: u64 = 11400714819323198549;

    pub fn snapshot(&self) -> [u64; 8] {
        let [s0, s1] = self.signatures.each_ref().map(|s| s.load(Ordering::Acquire));
        let [e0, e1, e2, e3, e4, e5] = self.entries.each_ref().map(|e| e.load(Ordering::Relaxed));

        [s0, s1, e0, e1, e2, e3, e4, e5]
    }

    pub fn probe(&self, key: HashKey, age: u8) -> (Option<TTEntry>, TTWrite<'_>) {
        let key = u64::from(key) & KEY_MASK;
        let [signature_hi, signature_lo] = self.signatures.each_ref().map(|s| s.load(Ordering::Acquire));
        let raw_entries = self.entries.each_ref().map(|e| e.load(Ordering::Relaxed));

        let entries = Simd::<u64, 8>::from_array([
            raw_entries[0], raw_entries[1], raw_entries[2],
            raw_entries[3], raw_entries[4], raw_entries[5],
            0, 0,
        ]);

        let signatures = Simd::<u64, 8>::from_array([
            signature_hi, signature_hi, signature_hi,
            signature_lo, signature_lo, signature_lo,
            0, 0,
        ]);

        let stored_signatures = (signatures >> Simd::<u64, 8>::from_array(Self::SIGNATURE_SHIFTS))
            & Simd::<u64, 8>::splat(KEY_MASK);

        let entry_checksums = (entries * Simd::<u64, 8>::splat(Self::ENTRY_HASH_MUL)) >> KEY_SHIFT;

        let signature_matches =
            (
                (stored_signatures ^ entry_checksums).simd_eq(Simd::<u64, 8>::splat(key))
                    & entries.simd_ne(Simd::<u64, 8>::splat(0))
            )
            .to_bitmask() & 0b111111;

        let (entry, slot) = if let Some(slot) = signature_matches.lowest_one() {
            let slot = slot as usize;
            (Some(TTEntry::from(raw_entries[slot])), slot)
        } else if let Some(slot) = raw_entries.iter().position(|&entry| entry == 0) {
            (None, slot)
        } else {
            let slot = raw_entries.into_iter()
                .enumerate()
                .min_by_key(|&(_, entry)| {
                    let entry = TTEntry::from(entry);
                    let relative_age = age.wrapping_sub(entry.age()) & TTEntry::MAX_AGE;
                    let depth = match entry.depth() {
                        TTDepth::Eval => Depth::ZERO,
                        TTDepth::Pvs(depth) => depth,
                        TTDepth::Quiescence(depth) => Depth::from_i32(i32::from(depth) / 20),
                        TTDepth::Proven => Depth::from_i32(12),
                    };

                    depth - Depth::from_i32(6 * i32::from(relative_age))
                })
                .unwrap().0;

            (None, slot)
        };

        (entry, TTWrite { bucket: self, key: key as u32, slot: slot as u8, age })
    }

    pub fn clear(&self) {
        for signature in &self.signatures {
            signature.store(0, Ordering::Relaxed);
        }

        for entry in &self.entries {
            entry.store(0, Ordering::Relaxed);
        }
    }

    pub fn usage(&self, reference_age: u8) -> usize {
        self.entries
            .iter()
            .map(|entry| {
                let entry = entry.load(Ordering::Relaxed);

                (entry != 0 && TTEntry::from(entry).age() == reference_age) as usize
            })
            .sum()
    }
}

#[derive(Debug, Copy, Clone)]
pub struct TTWrite<'a> {
    bucket: &'a TTEntryBucket,
    key: u32,
    slot: u8,
    age: u8,
}

impl TTWrite<'_> {
    fn signature(&self, word: u64) -> u64 {
        u64::from(self.key) ^ (word.wrapping_mul(TTEntryBucket::ENTRY_HASH_MUL) >> KEY_SHIFT)
    }

    fn load(&self) -> Option<TTEntry> {
        let slot = usize::from(self.slot);
        let signatures = self.bucket.signatures[slot / 3].load(Ordering::Acquire);
        let word = self.bucket.entries[slot].load(Ordering::Relaxed);
        let signature = (signatures >> (KEY_SIZE * (slot % 3))) & KEY_MASK;

        (word != 0 && signature == self.signature(word)).then(|| word.into())
    }

    fn write(&self, entry: TTEntry) {
        let slot = self.slot as usize;
        let entry = u64::from(entry);
        let signature = self.signature(entry);
        let shift = KEY_SIZE * (slot % 3);

        self.bucket.entries[slot].store(entry, Ordering::Relaxed);
        self.bucket.signatures[slot / 3].try_update(Ordering::Release, Ordering::Relaxed, |old|
            Some((old & !(KEY_MASK << shift)) | (signature << shift))
        ).unwrap();
    }

    pub fn store(
        &self,
        mut best_move: MaybePos,
        depth: TTDepth,
        score_kind: Option<ScoreKind>,
        mut eval: MaybeScore,
        score: MaybeScore,
        is_pv: bool,
    ) {
        if let Some(mut entry) = self.load() {
            let replace = match (depth, entry.depth()) {
                (TTDepth::Eval, _) => {
                    entry.eval = eval.unwrap_unchecked() as i16;
                    return self.write(entry);
                }
                (_, TTDepth::Eval) => true,
                (TTDepth::Proven, TTDepth::Proven) => match score_kind {
                    Some(ScoreKind::Exact) => true,
                    Some(ScoreKind::LowerBound) => score.unwrap_unchecked() >= entry.score as i32,
                    Some(ScoreKind::UpperBound) => score.unwrap_unchecked() <= entry.score as i32,
                    None => false,
                },
                (TTDepth::Proven, _) => true,
                (_, TTDepth::Proven) => false,
                _ if self.age != entry.age() => true,
                (TTDepth::Pvs(new), TTDepth::Pvs(old)) => {
                    score_kind == Some(ScoreKind::Exact)
                        || new + Depth::from_i32(3 + 4 * is_pv as i32) > old
                }
                (TTDepth::Quiescence(new), TTDepth::Quiescence(old)) => new >= old,
                (TTDepth::Pvs(_), TTDepth::Quiescence(_)) => true,
                (TTDepth::Quiescence(_), TTDepth::Pvs(_)) => false,
            };

            if !replace {
                return;
            }

            best_move = best_move.or(entry.best_move);
            eval = eval.or(MaybeScore::from(entry.eval as i32));
        }

        self.write(TTEntry::new(self.age, best_move, depth, score_kind, eval, score, is_pv));
    }
}
