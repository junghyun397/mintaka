use super::embedding::Embedding;
use super::model::Model;
use rusty_renju::assert_struct_sizes;
use rusty_renju::notation::rule::RuleKind;

#[repr(C)]
struct Header {
    magic: [u8; 8],
    rule: u32,
}

#[repr(C)]
struct ModelPack {
    header: Header,
    embedding: Embedding,
    model: Model,
}

assert_struct_sizes!(ModelPack, size=371008, align=4);

type PackBytes = [u8; size_of::<ModelPack>()];

#[repr(align(64))]
struct Aligned(PackBytes);

macro_rules! pack_ref {
    ($rule:literal) => {{
        static PACK: Aligned = Aligned(*include_bytes!(concat!("../../../models/", $rule, ".model.pack")));
        &PACK.0
    }};
}

pub fn reference<const R: RuleKind>() -> (&'static Model, &'static Embedding) {
    let bytes = const {
        match R {
            RuleKind::Renju => pack_ref!("renju"),
            RuleKind::Gomoku => pack_ref!("gomoku"),
            RuleKind::Freestyle => pack_ref!("freestyle"),
        }
    };

    let pack = unsafe { &*bytes.as_ptr().cast::<ModelPack>() };

    assert_eq!(&pack.header.magic, b"MNKMD002");
    assert_eq!(pack.header.rule, R as u32);

    (&pack.model, &pack.embedding)
}
