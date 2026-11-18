//! NVKV：615 からの GMCAPI が系の情報と静的な情報を運ぶ、鍵と値の符号。
//!
//! 一語は 64 ビットで、`key` が `15:0`、`index` が `27:16`、`opcode` が `31:28`、`count`（または
//! 32 ビットの即値）が `63:32`。`SEQ*` と `ARRAY*` は値を語の後ろに置き、次の語が 8 バイトの境に
//! 来るまで 0 で埋める（`ogkm-615.78.08: src/nvidia/inc/libraries/nvkv/nvkv.h:52-112`）。
//! 読み方は `src/nvidia/src/libraries/nvkv/nvkv.c:27-205` の `nvkvDecode` と同じにする：`SEQ32`・
//! `SEQ64` は値ごとに鍵を一つ進めて一つずつ渡し、知らない命令は全体を断る。

use std::fmt;

/// `NVKV_OPCODE_IMM32`（`nvkv.h:83`）。
pub const OPCODE_IMM32: u64 = 0x0;
/// `NVKV_OPCODE_SEQ32`（`nvkv.h:86`）。
pub const OPCODE_SEQ32: u64 = 0x1;
/// `NVKV_OPCODE_SEQ64`（`nvkv.h:89`）。
pub const OPCODE_SEQ64: u64 = 0x2;
/// `NVKV_OPCODE_ARRAY8`（`nvkv.h:92`）。
pub const OPCODE_ARRAY8: u64 = 0x3;
/// `NVKV_OPCODE_ARRAY32`（`nvkv.h:95`）。
pub const OPCODE_ARRAY32: u64 = 0x4;
/// `NVKV_OPCODE_ARRAY64`（`nvkv.h:98`）。
pub const OPCODE_ARRAY64: u64 = 0x5;

/// `index` の幅は 12 ビット（`NVKV_IDX12`、`nvkv.h:76`）。
pub const INDEX_MAX: u16 = 0xFFF;

fn word(opcode: u64, idx: u16, key: u16, count: u32) -> u64 {
    debug_assert!(idx <= INDEX_MAX);
    u64::from(key)
        | (u64::from(idx & INDEX_MAX) << 16)
        | (opcode << 28)
        | (u64::from(count) << 32)
}

/// 符号の書き手。`nvkvSet*`（`nvkv.h:146-275`）と同じ語を出す。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NvkvWriter {
    words: Vec<u64>,
}

impl NvkvWriter {
    /// 空の書き手。
    #[must_use]
    pub fn new() -> NvkvWriter {
        NvkvWriter::default()
    }

    /// 32 ビットの値を一つ、語の中に入れる（`nvkvSetImm32`、`nvkv.h:146-151`）。値の型は `U32`。
    pub fn imm32(&mut self, idx: u16, key: u16, value: u32) -> &mut Self {
        self.words.push(word(OPCODE_IMM32, idx, key, value));
        self
    }

    /// `key`、`key + 1`、… に 64 ビットの値を一つずつ（`nvkvSetSeq64_*`、`nvkv.h:174-218`）。
    /// 値の型は `U64`。
    pub fn seq64(&mut self, idx: u16, key: u16, values: &[u64]) -> &mut Self {
        let count = u32::try_from(values.len()).unwrap_or(u32::MAX);
        self.words.push(word(OPCODE_SEQ64, idx, key, count));
        self.words.extend_from_slice(values);
        self
    }

    /// 8 ビットの値の列（`nvkvSetArray8`、`nvkv.h:236-250`）。
    pub fn array8(&mut self, idx: u16, key: u16, bytes: &[u8]) -> &mut Self {
        let count = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
        self.words.push(word(OPCODE_ARRAY8, idx, key, count));
        self.push_bytes(bytes);
        self
    }

    /// 文字列。最初の NUL までを送り、終わりの NUL を数に含める（`nvkvSetString8`、
    /// `nvkv.h:252-267`）。
    pub fn string8(&mut self, idx: u16, key: u16, s: &[u8]) -> &mut Self {
        let len = s.iter().position(|&b| b == 0).unwrap_or(s.len());
        let mut with_nul = s[..len].to_vec();
        with_nul.push(0);
        self.array8(idx, key, &with_nul)
    }

    /// 64 ビットの値の列（`nvkvSetArray64`、`nvkv.h:220-227`）。
    pub fn array64(&mut self, idx: u16, key: u16, values: &[u64]) -> &mut Self {
        let count = u32::try_from(values.len()).unwrap_or(u32::MAX);
        self.words.push(word(OPCODE_ARRAY64, idx, key, count));
        self.words.extend_from_slice(values);
        self
    }

    fn push_bytes(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut w = [0u8; 8];
            w[..chunk.len()].copy_from_slice(chunk);
            self.words.push(u64::from_le_bytes(w));
        }
    }

    /// 書いた語。
    #[must_use]
    pub fn words(&self) -> &[u64] {
        &self.words
    }

    /// 書いた語を、受け手の記憶の並び（little endian）で。
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        self.words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }
}

/// 読み手が一つの鍵に渡す値（`NVKVValue`、`nvkv.h:409-433`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NvkvValue {
    /// `IMM32` か `SEQ32` の一つの値。
    U32(u32),
    /// `SEQ64` の一つの値。
    U64(u64),
    /// `ARRAY8`。
    Bytes(Vec<u8>),
    /// `ARRAY32`。
    U32s(Vec<u32>),
    /// `ARRAY64`。
    U64s(Vec<u64>),
}

/// 読み手が出す一組。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NvkvEntry {
    /// `index`。
    pub idx: u16,
    /// 鍵。
    pub key: u16,
    /// 値。
    pub value: NvkvValue,
}

/// 読み手の断り（`nvkvDecode` の `NV_ERR_OUT_OF_RANGE` と `NV_ERR_INVALID_COMMAND`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NvkvError {
    /// 値が語の列の終わりを越える。
    OutOfRange {
        /// その命令の語の位置。
        at: usize,
    },
    /// 知らない命令。
    InvalidOpcode {
        /// その命令の語の位置。
        at: usize,
        /// 語そのもの。
        word: u64,
    },
}

impl fmt::Display for NvkvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NvkvError::OutOfRange { at } => write!(f, "NVKV の語 {at} の値が列の終わりを越える"),
            NvkvError::InvalidOpcode { at, word } => {
                write!(f, "NVKV の語 {at} は知らない命令 {word:#018x}")
            }
        }
    }
}

/// little endian の語の列を読む。端の 8 バイトに満たない分は読まない。
#[must_use]
pub fn words_of(bytes: &[u8]) -> Vec<u64> {
    bytes
        .chunks_exact(8)
        .map(|c| u64::from_le_bytes(c.try_into().unwrap_or([0; 8])))
        .collect()
}

/// `words` を `nvkvDecode` と同じ順で読む。
///
/// # Errors
/// [`NvkvError`]。
pub fn decode(words: &[u64]) -> Result<Vec<NvkvEntry>, NvkvError> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < words.len() {
        let at = i;
        let w = words[i];
        i += 1;
        let mut key = (w & 0xFFFF) as u16;
        let idx = ((w >> 16) & 0xFFF) as u16;
        let opcode = (w >> 28) & 0xF;
        let count = (w >> 32) as usize;
        let take = |n: usize| -> Result<&[u64], NvkvError> {
            words.get(i..i + n).ok_or(NvkvError::OutOfRange { at })
        };
        let bytes_of = |n64: usize, n: usize| -> Result<Vec<u8>, NvkvError> {
            let ws = take(n64)?;
            let mut b: Vec<u8> = ws.iter().flat_map(|x| x.to_le_bytes()).collect();
            b.truncate(n);
            Ok(b)
        };
        match opcode {
            OPCODE_IMM32 => out.push(NvkvEntry {
                idx,
                key,
                value: NvkvValue::U32((w >> 32) as u32),
            }),
            OPCODE_SEQ32 => {
                let n64 = (count * 4).div_ceil(8);
                let b = bytes_of(n64, count * 4)?;
                for c in b.chunks_exact(4) {
                    out.push(NvkvEntry {
                        idx,
                        key,
                        value: NvkvValue::U32(u32::from_le_bytes(c.try_into().unwrap_or([0; 4]))),
                    });
                    key = key.wrapping_add(1);
                }
                i += n64;
            }
            OPCODE_SEQ64 => {
                for &v in take(count)? {
                    out.push(NvkvEntry {
                        idx,
                        key,
                        value: NvkvValue::U64(v),
                    });
                    key = key.wrapping_add(1);
                }
                i += count;
            }
            OPCODE_ARRAY8 => {
                let n64 = count.div_ceil(8);
                out.push(NvkvEntry {
                    idx,
                    key,
                    value: NvkvValue::Bytes(bytes_of(n64, count)?),
                });
                i += n64;
            }
            OPCODE_ARRAY32 => {
                let n64 = (count * 4).div_ceil(8);
                let b = bytes_of(n64, count * 4)?;
                out.push(NvkvEntry {
                    idx,
                    key,
                    value: NvkvValue::U32s(
                        b.chunks_exact(4)
                            .map(|c| u32::from_le_bytes(c.try_into().unwrap_or([0; 4])))
                            .collect(),
                    ),
                });
                i += n64;
            }
            OPCODE_ARRAY64 => {
                out.push(NvkvEntry {
                    idx,
                    key,
                    value: NvkvValue::U64s(take(count)?.to_vec()),
                });
                i += count;
            }
            _ => return Err(NvkvError::InvalidOpcode { at, word: w }),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_writer_and_the_reader_agree() {
        let mut w = NvkvWriter::new();
        w.imm32(2, 0x11, 7)
            .seq64(0, 0x1031, &[0x10_0000, 0x7fff_ffff_f000])
            .string8(0, 0x2000, b"AD104\0junk")
            .array64(1, 0x1100, &[1, 3]);
        let got = decode(w.words()).expect("decodes");
        assert_eq!(
            got,
            vec![
                NvkvEntry { idx: 2, key: 0x11, value: NvkvValue::U32(7) },
                NvkvEntry { idx: 0, key: 0x1031, value: NvkvValue::U64(0x10_0000) },
                NvkvEntry { idx: 0, key: 0x1032, value: NvkvValue::U64(0x7fff_ffff_f000) },
                NvkvEntry { idx: 0, key: 0x2000, value: NvkvValue::Bytes(b"AD104\0".to_vec()) },
                NvkvEntry { idx: 1, key: 0x1100, value: NvkvValue::U64s(vec![1, 3]) },
            ]
        );
    }

    /// `NVKV_KEY_COUNT(_SEQ64, 0, 0x1040, 1)` の語は、鍵 `15:0`、命令 `31:28`、数 `63:32`。
    #[test]
    fn the_instruction_word_has_the_drivers_bit_layout() {
        let mut w = NvkvWriter::new();
        w.seq64(0, 0x1040, &[5]);
        assert_eq!(w.words()[0], 0x0000_0001_2000_1040);
        let mut a = NvkvWriter::new();
        a.string8(0, 0x2000, b"ab");
        assert_eq!(a.words()[0], 0x0000_0003_3000_2000, "数は NUL を含む");
    }

    #[test]
    fn an_array_past_the_end_is_refused() {
        assert_eq!(
            decode(&[0x0000_0002_5000_1100, 1]),
            Err(NvkvError::OutOfRange { at: 0 })
        );
        assert!(matches!(
            decode(&[0x0000_0000_9000_0001]),
            Err(NvkvError::InvalidOpcode { at: 0, .. })
        ));
    }
}
