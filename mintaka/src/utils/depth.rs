use rusty_renju::notation::pos;
use std::fmt::Display;
use std::ops::{Add, AddAssign, Mul, Sub, SubAssign};

pub const MAX_PLY: usize = 192;
pub const MAX_PLY_SLOTS: usize = MAX_PLY + 1;

#[cfg_attr(feature = "typeshare", typeshare::typeshare)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(from = "i32", into = "i32"))]
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(transparent)]
pub struct Depth(i32);

impl Depth {
    pub const SCALE: i32 = 1024;
    pub const ZERO: Depth = Depth(0);
    pub const UNIT: Depth = Depth(Self::SCALE);
    pub const PLY_LIMIT: Depth = Depth::from_i32(MAX_PLY as i32);
    pub const BOARD_LIMIT: Depth = Depth::from_i32(pos::BOARD_SIZE as i32);

    pub const fn from_i32(plies: i32) -> Self {
        Self(plies * Self::SCALE)
    }

    pub const fn from_value(value: i32) -> Self {
        Self(value)
    }

    pub const fn value(self) -> i32 {
        self.0
    }

    pub const fn to_i32(self) -> i32 {
        self.0 / Self::SCALE
    }

    pub const fn to_i32_ceil(self) -> i32 {
        self.0.div_ceil(Self::SCALE)
    }

    pub const fn fract(self) -> Self {
        Self(self.0 % Self::SCALE)
    }
}

impl From<Depth> for i32 {
    fn from(value: Depth) -> Self {
        value.to_i32()
    }
}

impl From<i32> for Depth {
    fn from(value: i32) -> Self {
        Self::from_i32(value)
    }
}

impl Add<Depth> for Depth {
    type Output = Self;
    fn add(self, rhs: Depth) -> Self::Output {
        Self(self.0 + rhs.0)
    }
}

impl AddAssign<Depth> for Depth {
    fn add_assign(&mut self, rhs: Depth) {
        self.0 += rhs.0
    }
}

impl Sub<Depth> for Depth {
    type Output = Self;
    fn sub(self, rhs: Depth) -> Self::Output {
        Self(self.0 - rhs.0)
    }
}

impl SubAssign<Depth> for Depth {
    fn sub_assign(&mut self, rhs: Depth) {
        self.0 -= rhs.0
    }
}

impl Mul<i32> for Depth {
    type Output = Self;
    fn mul(self, rhs: i32) -> Self::Output {
        Self(self.0 * rhs)
    }
}

impl Mul<Depth> for i32 {
    type Output = Depth;
    fn mul(self, rhs: Depth) -> Self::Output {
        rhs * self
    }
}

impl Mul<Depth> for Depth {
    type Output = Self;
    fn mul(self, rhs: Depth) -> Self::Output {
        Self((i64::from(self.0) * i64::from(rhs.0) / i64::from(Self::SCALE)) as i32)
    }
}

impl Display for Depth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.value() as f32 / Depth::SCALE as f32)
    }
}
