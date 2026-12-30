use crate::utils::depth;
use rusty_renju::impl_debug_from_display;
use rusty_renju::notation::pos::{MaybePos, Pos};
use std::fmt::{Display, Formatter};
use std::mem::MaybeUninit;
use std::ops::Deref;
#[cfg(feature = "typeshare")]
use typeshare::typeshare;
use rusty_renju::utils::empty::Empty;

#[cfg_attr(feature = "typeshare", typeshare(serialized_as = "Vec<MaybePos>"))]
#[cfg_attr(feature = "serde", derive(serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "Vec<MaybePos>"))]
#[derive(Copy, Clone)]
pub struct PrincipalVariation {
    line: [MaybeUninit<MaybePos>; depth::MAX_PLY],
    top: usize,
}

impl PartialEq for PrincipalVariation {
    fn eq(&self, other: &Self) -> bool {
        self.deref() == other.deref()
    }
}

impl Eq for PrincipalVariation {}

impl Empty for PrincipalVariation {
    fn empty() -> Self {
        Self {
            line: [MaybeUninit::uninit(); depth::MAX_PLY],
            top: 0,
        }
    }
}

impl PrincipalVariation {
    pub fn clear(&mut self) {
        self.top = 0;
    }

    pub fn first(&self) -> MaybePos {
        self.deref().first().copied().unwrap_or(MaybePos::NONE)
    }

    pub fn set(&mut self, head: Pos) {
        self.line[0].write(head.into());
        self.top = 1;
    }

    pub fn update(&mut self, head: Pos, rest: &Self) {
        self.update_line([head], rest);
    }

    pub fn update_pair(&mut self, attack: Pos, response: Pos, rest: &Self) {
        self.update_line([attack, response], rest);
    }

    fn update_line<const N: usize>(&mut self, prefix: [Pos; N], rest: &Self) {
        let top = N + rest.top;
        assert!(top <= depth::MAX_PLY, "moves longer than max ply");

        for (slot, pos) in self.line[..N].iter_mut().zip(prefix) {
            slot.write(pos.into());
        }

        self.line[N .. top].write_copy_of_slice(rest);
        self.top = top;
    }
}

impl Deref for PrincipalVariation {
    type Target = [MaybePos];

    fn deref(&self) -> &Self::Target {
        unsafe { self.line[..self.top].assume_init_ref() }
    }
}

impl Display for PrincipalVariation {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.deref())
    }
}

impl_debug_from_display!(PrincipalVariation);

impl TryFrom<Vec<MaybePos>> for PrincipalVariation {
    type Error = &'static str;

    fn try_from(vec: Vec<MaybePos>) -> Result<Self, Self::Error> {
        let top = vec.len();

        if top > depth::MAX_PLY {
            return Err("moves longer than max ply");
        }

        let mut pv = Self::empty();
        pv.line[..top].write_copy_of_slice(&vec);
        pv.top = top;

        Ok(pv)
    }
}

impl From<&PrincipalVariation> for Vec<MaybePos> {
    fn from(pv: &PrincipalVariation) -> Self {
        pv.to_vec()
    }
}

#[cfg(feature = "serde")]
impl serde::Serialize for PrincipalVariation {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error> where S: serde::Serializer {
        self.deref().serialize(serializer)
    }
}
