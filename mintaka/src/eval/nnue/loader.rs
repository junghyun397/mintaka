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

assert_struct_sizes!(ModelPack, size=370192, align=4);

type PackBytes = [u8; size_of::<ModelPack>()];

macro_rules! pack_ref {
    ($feature:literal, $rule:literal) => {{
        #[cfg(feature = $feature)]
        {
            #[repr(align(64))]
            struct Aligned(PackBytes);

            static PACK: Aligned = Aligned(*include_bytes!(concat!("../../../models/", $rule, ".model.pack")));
            Some(&PACK.0)
        }
        #[cfg(not(feature = $feature))]
        None
    }};
}

pub fn reference<const R: RuleKind>() -> (&'static Model, &'static Embedding) {
    let bytes: Option<&'static PackBytes> = match R {
        RuleKind::Renju => pack_ref!("neural-eval-renju", "renju"),
        RuleKind::Gomoku => pack_ref!("neural-eval-gomoku", "gomoku"),
        RuleKind::Freestyle => pack_ref!("neural-eval-freestyle", "freestyle"),
    };

    let bytes = bytes.expect("missing model");
    let pack = unsafe { &*bytes.as_ptr().cast::<ModelPack>() };

    assert_eq!(&pack.header.magic, b"MNKMD001");
    assert_eq!(pack.header.rule, R as u32);

    (&pack.model, &pack.embedding)
}
