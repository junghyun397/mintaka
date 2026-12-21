use super::model::EMBEDDING_SIZE;
use super::segment::{SEGMENT_SIZE, SegmentSum};

pub type ProjectionWeights = [[[i8; 4]; SEGMENT_SIZE]; EMBEDDING_SIZE / 4];

#[cfg(all(target_arch = "x86_64", target_feature = "avx512vnni"))]
#[inline]
pub fn dot(input: &[u8; 32], weights: &[i8; 32]) -> i32 {
    use std::arch::x86_64::*;

    unsafe {
        let x = _mm512_zextsi256_si512(_mm256_loadu_si256(input.as_ptr().cast()));
        let w = _mm512_zextsi256_si512(_mm256_loadu_si256(weights.as_ptr().cast()));
        let sum = _mm512_dpbusd_epi32(_mm512_setzero_si512(), x, w);
        _mm512_reduce_add_epi32(sum)
    }
}

#[cfg(all(target_arch = "aarch64", target_feature = "dotprod"))]
#[inline]
pub fn dot(input: &[u8; 32], weights: &[i8; 32]) -> i32 {
    use std::arch::aarch64::*;

    unsafe {
        let x = vld1q_s8_x2(input.as_ptr().cast());
        let w = vld1q_s8_x2(weights.as_ptr());
        let sum = vdotq_s32(vdupq_n_s32(0), x.0, w.0);
        vaddvq_s32(vdotq_s32(sum, x.1, w.1))
    }
}

#[cfg(not(any(
    all(target_arch = "x86_64", target_feature = "avx512vnni"),
    all(target_arch = "aarch64", target_feature = "dotprod")
)))]
#[inline]
pub fn dot(input: &[u8; 32], weights: &[i8; 32]) -> i32 {
    use std::simd::num::{SimdInt, SimdUint};
    use std::simd::Simd;

    let x = Simd::from_array(*input).cast::<i32>();
    let w = Simd::from_array(*weights).cast::<i32>();
    (x * w).reduce_sum()
}

#[cfg(all(target_arch = "x86_64", target_feature = "avx512vnni"))]
#[inline]
pub fn project(input: &[u8; 32], weights: &ProjectionWeights) -> SegmentSum {
    use std::arch::x86_64::*;

    unsafe {
        let mut sum = _mm512_setzero_si512();
        for (&bytes, block) in input.as_chunks::<4>().0.iter().zip(weights) {
            let x = _mm512_set1_epi32(i32::from_ne_bytes(bytes));
            let w = _mm512_loadu_si512(block.as_ptr().cast());
            sum = _mm512_dpbusd_epi32(sum, x, w);
        }
        sum.into()
    }
}

#[cfg(all(target_arch = "aarch64", target_feature = "dotprod"))]
#[inline]
pub fn project(input: &[u8; 32], weights: &ProjectionWeights) -> SegmentSum {
    use std::arch::aarch64::*;
    use std::simd::Simd;

    unsafe {
        let mut sums = [vdupq_n_s32(0); 4];
        for (&bytes, block) in input.as_chunks::<4>().0.iter().zip(weights) {
            let x = vreinterpretq_s8_s32(vdupq_n_s32(i32::from_ne_bytes(bytes)));
            for (sum, rows) in sums.iter_mut().zip(block.as_chunks::<4>().0) {
                let w = vld1q_s8(rows.as_ptr().cast());
                *sum = vdotq_s32(*sum, x, w);
            }
        }

        let lanes = sums.map(|sum| Simd::<i32, 4>::from(sum).to_array());
        SegmentSum::from_slice(lanes.as_flattened())
    }
}

#[cfg(not(any(
    all(target_arch = "x86_64", target_feature = "avx512vnni"),
    all(target_arch = "aarch64", target_feature = "dotprod")
)))]
#[inline]
pub fn project(input: &[u8; 32], weights: &ProjectionWeights) -> SegmentSum {
    use std::simd::num::{SimdInt, SimdUint};
    use std::simd::Simd;

    #[inline]
    fn pairwise_sum<const N: usize>(lanes: &[i32]) -> Simd<i32, N> {
        let lo = Simd::from_slice(lanes);
        let hi = Simd::from_slice(&lanes[N ..]);
        let (even, odd) = lo.deinterleave(hi);
        even + odd
    }

    let mut sums = Simd::<i32, 64>::splat(0);
    for (&bytes, block) in input.as_chunks::<4>().0.iter().zip(weights) {
        let x = Simd::<u8, 64>::from_slice([bytes; SEGMENT_SIZE].as_flattened());
        let w = Simd::<i8, 64>::from_slice(block.as_flattened());
        sums += x.cast::<i32>() * w.cast::<i32>();
    }

    let pairs = pairwise_sum::<32>(sums.as_array());
    pairwise_sum(pairs.as_array())
}
