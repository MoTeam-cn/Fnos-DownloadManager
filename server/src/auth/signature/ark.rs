//! MODL-ARK-256: the bespoke 512-bit ARX sponge (32-byte rate, 20 ChaCha-style rounds).

use super::constants::{ARK_DOUBLE_ROUNDS, ARK_RATE_BYTES};

/// MODL-ARK-256: absorb `key` (256-bit) and `message` into a 512-bit state using a 32-byte rate,
/// then squeeze the first 256 bits. The state starts with the magic words, domain word and
/// message length; this differs from SHA-256/HMAC and gives a clean keyed-hash construction.
pub(super) fn ark(domain: u32, key: &[u8; 32], message: &[u8]) -> [u8; 32] {
    let mut state = [0u32; 16];
    state[0] = 0x4d4f444c; // "MODL"
    state[1] = 0x41524b31; // "ARK1"
    state[2] = domain;
    state[3] = message.len() as u32;
    for index in 0..8 {
        let offset = index * 4;
        state[4 + index] = u32::from_le_bytes([
            key[offset],
            key[offset + 1],
            key[offset + 2],
            key[offset + 3],
        ]);
    }
    state[12] = 0x53504f4e; // "SPON"
    state[13] = 0x47452d31; // "GE-1"
    state[14] = domain.rotate_left(7) ^ 0xa5a5a5a5;
    state[15] = 0x524f554e; // "ROUN"

    // pad10* at the 32-byte rate; an empty message still absorbs one 0x80 block.
    let mut padded = Vec::with_capacity(message.len() + ARK_RATE_BYTES);
    padded.extend_from_slice(message);
    padded.push(0x80);
    while padded.len() % ARK_RATE_BYTES != 0 {
        padded.push(0);
    }
    for block in padded.chunks(ARK_RATE_BYTES) {
        for word in 0..ARK_RATE_BYTES / 4 {
            state[word] ^= u32::from_le_bytes([
                block[word * 4],
                block[word * 4 + 1],
                block[word * 4 + 2],
                block[word * 4 + 3],
            ]);
        }
        state = ark_permute(state);
    }
    let mut out = [0u8; 32];
    for (index, word) in state.iter().take(8).enumerate() {
        out[index * 4..index * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
    out
}

/// 20 ARX rounds (10 double rounds): column quarter-rounds then diagonal quarter-rounds.
fn ark_permute(mut state: [u32; 16]) -> [u32; 16] {
    for _ in 0..ARK_DOUBLE_ROUNDS {
        ark_quarter_round(&mut state, 0, 4, 8, 12);
        ark_quarter_round(&mut state, 1, 5, 9, 13);
        ark_quarter_round(&mut state, 2, 6, 10, 14);
        ark_quarter_round(&mut state, 3, 7, 11, 15);
        ark_quarter_round(&mut state, 0, 5, 10, 15);
        ark_quarter_round(&mut state, 1, 6, 11, 12);
        ark_quarter_round(&mut state, 2, 7, 8, 13);
        ark_quarter_round(&mut state, 3, 4, 9, 14);
    }
    state
}

#[inline]
fn ark_quarter_round(state: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    state[a] = state[a].wrapping_add(state[b]);
    state[d] ^= state[a];
    state[d] = state[d].rotate_left(16);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] ^= state[c];
    state[b] = state[b].rotate_left(12);
    state[a] = state[a].wrapping_add(state[b]);
    state[d] ^= state[a];
    state[d] = state[d].rotate_left(8);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] ^= state[c];
    state[b] = state[b].rotate_left(7);
}
