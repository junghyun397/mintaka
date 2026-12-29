#![feature(min_adt_const_params)]

#[path = "../piskvork.rs"]
mod piskvork;

fn main() -> Result<(), impl std::error::Error> {
    piskvork::piskvork_protocol::<{ rusty_renju::notation::rule::RuleKind::Freestyle }>()
}
