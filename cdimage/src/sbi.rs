//! SBI file handling
//!
//! SBI files contain overrides for non-standard Subchannel Q data. This is used for some
//! copy-protection schemes, such as the PS1 "libcrypt"
//!
//! This is a bit niche and difficult to handle generically, I haven't integrated this with the rest
//! of the cdimage API that treats invalid SubQ as a hard error (see QData::from_raw).

use crate::msf::Msf;
use crate::{CdError, CdResult};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

/// Override for a Subchannel-Q MSF values.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Copy, Clone, Debug)]
pub struct SubQOverride {
    /// Raw SubQ bytes
    subq: [u8; 12],
    /// Which bytes of `subq` are actually overridden, since SBI files don't store the full SubQ
    /// data.
    mask: u16,
}

/// The mapper pairs "real" MSF with the non-standard value used on the real disc.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Default)]
pub struct SubQMapper {
    map: BTreeMap<Msf, SubQOverride>,
}

impl SubQMapper {
    /// Remap the provided raw subq value. Returns true if we had a remapping entry, *even if* no
    /// byte was effectively changed.
    pub fn remap(&self, msf: Msf, subq: &mut [u8; 12]) -> bool {
        match self.map.get(&msf) {
            Some(ovr) => {
                for (i, (b, o)) in subq.iter_mut().zip(ovr.subq.iter()).enumerate() {
                    if ovr.mask & (1 << i) == 0 {
                        continue;
                    }

                    *b = *o;
                }

                true
            }
            None => false,
        }
    }

    /// Create an empty mapper
    pub fn empty() -> SubQMapper {
        SubQMapper {
            map: BTreeMap::new(),
        }
    }

    /// Load mappings from an SBI file
    pub fn from_sbi<P: AsRef<Path>>(sbi_path: P) -> CdResult<SubQMapper> {
        let sbi = File::open(&sbi_path)?;

        // SBI files are normally quite small (typically less than a kilobyte for libcrypt
        // overrides)
        let file_max = 2 * 1024 * 1024;

        let mut bytes = Vec::new();
        sbi.take(file_max + 1).read_to_end(&mut bytes)?;

        if bytes.len() as u64 > file_max {
            return Err(CdError::ParseError {
                path: sbi_path.as_ref().to_path_buf(),
                line: 0,
                desc: "SBI file is too large".to_string(),
            });
        }

        if !bytes.starts_with(b"SBI\0") {
            return Err(CdError::ParseError {
                path: sbi_path.as_ref().to_path_buf(),
                line: 0,
                desc: "Invalid SBI magic".to_string(),
            });
        }

        let mut b = &bytes[4..];

        let mut mapper = SubQMapper::empty();

        while !b.is_empty() {
            match b {
                &[m, s, f, 1, ..] if b.len() >= 14 => {
                    let msf = Msf::from_bcd(m, s, f).ok_or(CdError::InvalidMsf)?;

                    let mut subq = [0u8; 12];

                    for p in 0..10 {
                        subq[p] = b[4 + p];
                    }

                    mapper.map.insert(
                        msf,
                        SubQOverride {
                            subq,
                            mask: 0b11_1111_1111,
                        },
                    );

                    b = &b[14..];
                }
                &[m, s, f, 2 | 3, ..] if b.len() >= 7 => {
                    let msf = Msf::from_bcd(m, s, f).ok_or(CdError::InvalidMsf)?;

                    let mut subq = [0u8; 12];

                    let off = if b[3] == 2 { 3 } else { 7 };

                    for p in 0..3 {
                        subq[off + p] = b[4 + p];
                    }

                    mapper.map.insert(
                        msf,
                        SubQOverride {
                            subq,
                            mask: 0b111 << off,
                        },
                    );

                    b = &b[7..];
                }
                _ => {
                    return Err(CdError::ParseError {
                        path: sbi_path.as_ref().to_path_buf(),
                        line: 0,
                        desc: "Truncated or unsupported SBI file".to_string(),
                    });
                }
            };
        }

        Ok(mapper)
    }
}
