use rusty_renju::utils::empty::Empty;

#[derive(Clone)]
pub struct Pmu {
}

impl Pmu {
    pub const EMPTY: Self = Self {
    };
}

impl Empty for Pmu {
    fn empty() -> Self {
        Self::EMPTY
    }
}
