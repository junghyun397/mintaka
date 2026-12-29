#![feature(min_adt_const_params)]

#[path = "../text_protocol.rs"]
mod text_protocol;

fn main() -> Result<(), impl std::error::Error> {
    text_protocol::text_protocol::<{ rusty_renju::notation::rule::RuleKind::Freestyle }>()
}
