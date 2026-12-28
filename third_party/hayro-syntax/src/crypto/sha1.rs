//! SHA-1, which the public-key security handler derives its keys with.

use alloc::vec::Vec;

pub(crate) fn calculate(data: &[u8]) -> [u8; 20] {
    let mut state = [
        0x67452301_u32,
        0xefcdab89,
        0x98badcfe,
        0x10325476,
        0xc3d2e1f0,
    ];

    let mut message = data.to_vec();
    message.push(0x80);

    while message.len() % 64 != 56 {
        message.push(0);
    }

    message.extend((data.len() as u64 * 8).to_be_bytes());

    for chunk in message.as_chunks::<64>().0 {
        let words = chunk.as_chunks::<4>().0.iter();
        let mut words: Vec<u32> = words.map(|b| u32::from_be_bytes(*b)).collect();

        for i in 16..80 {
            let word = words[i - 3] ^ words[i - 8] ^ words[i - 14] ^ words[i - 16];
            words.push(word.rotate_left(1));
        }

        let [mut a, mut b, mut c, mut d, mut e] = state;

        for (i, word) in words.iter().enumerate() {
            let (f, constant) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5a827999),
                20..=39 => (b ^ c ^ d, 0x6ed9eba1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdc),
                _ => (b ^ c ^ d, 0xca62c1d6),
            };
            let next = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(constant)
                .wrapping_add(*word);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, next);
        }

        for (value, add) in state.iter_mut().zip([a, b, c, d, e]) {
            *value = value.wrapping_add(add);
        }
    }

    let mut hash = [0; 20];

    for (bytes, value) in hash.as_chunks_mut::<4>().0.iter_mut().zip(state) {
        *bytes = value.to_be_bytes();
    }

    hash
}

#[cfg(test)]
mod tests {
    use super::calculate;

    fn hex(data: &[u8]) -> alloc::string::String {
        let hash = calculate(data);
        hash.iter().map(|b| alloc::format!("{b:02x}")).collect()
    }

    #[test]
    fn known_hashes() {
        assert_eq!(hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(
            hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
    }
}
