//! The public-key security handler: the key is in envelopes (PKCS #7) that only the holders of
//! certain certificates can open.

use super::DecryptionError::{self, InvalidEncryption, NoCertificate, UnsupportedAlgorithm};
use super::{CryptFilters, Decryptor, sha1, sha256};
use crate::object::dict::keys::{CF, ENCRYPT_META_DATA, LENGTH, RECIPIENTS, STM_F, STR_F, V};
use crate::object::{self, Array, Dict, Name};
use alloc::vec::Vec;
use core::ops::Deref;

/// Opens the first envelope it can, with the certificates of whoever reads the document.
pub type OpenEnvelope = fn(&[&[u8]]) -> Option<Vec<u8>>;

#[cfg(feature = "std")]
static OPEN: std::sync::OnceLock<OpenEnvelope> = std::sync::OnceLock::new();

/// Reads documents encrypted for certificates from now on, asking `open` for what is in the
/// envelopes they carry. Takes effect once.
#[cfg(feature = "std")]
pub fn use_certificates(open: OpenEnvelope) {
    let _ = OPEN.set(open);
}

fn opener() -> Option<OpenEnvelope> {
    #[cfg(feature = "std")]
    return OPEN.get().copied();
    #[cfg(not(feature = "std"))]
    None
}

pub(super) fn decryptor(dict: &Dict<'_>) -> Result<Decryptor, DecryptionError> {
    let open = opener().ok_or(UnsupportedAlgorithm)?;
    let version = dict.get::<u8>(V).ok_or(InvalidEncryption)?;
    let filters = match version {
        1 | 2 => CryptFilters::rc4(),
        4 | 5 => CryptFilters::from_dict(dict)?,
        _ => return Err(UnsupportedAlgorithm),
    };
    // Since version 4 the envelopes are with the crypt filter that streams, or else strings, use.
    let filter = [STM_F, STR_F].into_iter().find_map(|key| {
        let name = dict.get::<Name<'_>>(key)?;
        dict.get::<Dict<'_>>(CF)?.get::<Dict<'_>>(name.deref())
    });
    let holder = filter
        .filter(|f| version >= 4 && f.contains_key(RECIPIENTS))
        .unwrap_or_else(|| dict.clone());
    let envelopes: Vec<Vec<u8>> = match holder.get::<Array<'_>>(RECIPIENTS) {
        Some(all) => all
            .iter::<object::String<'_>>()
            .map(|s| s.to_vec())
            .collect(),
        None => holder
            .get::<object::String<'_>>(RECIPIENTS)
            .into_iter()
            .map(|s| s.to_vec())
            .collect(),
    };

    if envelopes.is_empty() {
        return Err(InvalidEncryption);
    }

    // Twenty random bytes, the same in each, and what its holders are permitted to do.
    let sealed: Vec<&[u8]> = envelopes.iter().map(Vec::as_slice).collect();
    let seed = open(&sealed).ok_or(NoCertificate)?;
    let mut input = seed.get(..20).ok_or(InvalidEncryption)?.to_vec();

    for envelope in &envelopes {
        input.extend(envelope);
    }

    let encrypt_metadata = holder
        .get::<bool>(ENCRYPT_META_DATA)
        .or_else(|| dict.get::<bool>(ENCRYPT_META_DATA))
        .unwrap_or(true);

    if version >= 4 && !encrypt_metadata {
        input.extend([0xff; 4]);
    }

    let key = match version {
        5 => sha256::calculate(&input).to_vec(),
        4 => sha1::calculate(&input)[..16].to_vec(),
        _ => {
            let bits = dict.get::<u16>(LENGTH).unwrap_or(40);
            let length = if version == 1 {
                5
            } else {
                usize::from(bits / 8)
            };
            sha1::calculate(&input)
                .get(..length.max(5))
                .ok_or(InvalidEncryption)?
                .to_vec()
        }
    };

    Ok(Decryptor {
        key,
        strings: filters.strings,
        streams: filters.streams,
        crypt_filters: filters.named,
        plain_metadata: version >= 4 && !encrypt_metadata,
        metadata_id: None,
    })
}
