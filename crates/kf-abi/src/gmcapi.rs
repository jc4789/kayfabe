//! GMCAPI：615 から CPU-RM と GSP-RM が、RM の RPC と並べて同じ列で交わす命令。
//!
//! 測った表（`generated/matrix.rs`）には GMCAPI の型が無いので、ここの値は全部
//! `ogkm-615.78.08` の原文から引き、行を添える。620 の原文はこの木に無く、620 で同じかは確かめていない。
//!
//! 要素の中身は `GMCAPI_HEADER`（40 バイト）とその後の `data`。要素の `nvdmHeader` の型が
//! `NVDM_TYPE_GMCAPI` のとき、中身はこの形になる（`src/nvidia/src/kernel/gpu/gpu.c:7830-7894`、
//! `src/nvidia/src/kernel/gpu/gsp/kernel_gsp.c:1988-2016`）。

use crate::DriverVersion;
use crate::generated::matrix::ALL_VALUES;

/// `GMCAPI_HEADER.command`（`src/nvidia/interface/gmcapi/gmcapi_base.h:29`）。
pub const HEADER_COMMAND_OFF: usize = 0;
/// `GMCAPI_HEADER.size`：`data` の長さ（`:30`）。
pub const HEADER_SIZE_OFF: usize = 4;
/// `GMCAPI_HEADER.sequence`：返事は頼みと同じ値を持つ（`:31`）。
pub const HEADER_SEQUENCE_OFF: usize = 8;
/// 頼みでは `request.max_response_size`、返事では `response.status`（`:32-42`）。
pub const HEADER_STATUS_OFF: usize = 16;
/// `GMCAPI_HEADER.reserved[5]`：0 を書く（`:43`）。
pub const HEADER_RESERVED_OFF: usize = 20;
/// `sizeof(GMCAPI_HEADER)`（`src/nvidia/src/kernel/core/gmcapi_impl.c:191` の `ct_assert`）。
pub const HEADER_BYTES: usize = 40;

/// `GMCAPI_HEADER_COMMAND_ID_MASK`（`gmcapi_base.h:47`）。
pub const COMMAND_ID_MASK: u32 = 0x00FF_FFFF;
/// `GMCAPI_HEADER_COMMAND_FLAGS_RESPONSE`（`gmcapi_base.h:60`）。
pub const COMMAND_FLAG_RESPONSE: u32 = 0x0100_0000;

/// `GMCAPI_CMD_GSP_INIT`：系の情報を渡し、静的な情報を返してもらう。返事を待つ
/// （`src/nvidia/interface/gmcapi/gmcapi_table.h:79-87`）。
pub const CMD_GSP_INIT: u32 = 0x0001_0001;
/// `GMCAPI_CMD_EXEC_GENERIC_BOOTLOADER`：GSP から CPU への事象（`gmcapi_table.h:89-96`）。
pub const CMD_EXEC_GENERIC_BOOTLOADER: u32 = 0x0001_0002;
/// `GMCAPI_CMD_EXEC_HS_BINARY`：GSP から CPU への事象（`gmcapi_table.h:97-104`）。
pub const CMD_EXEC_HS_BINARY: u32 = 0x0001_0003;
/// `GMCAPI_CMD_GSP_SUSPEND`：返事を待たない。引数は [`SUSPEND_PARAMS_BYTES`]
/// （`gmcapi_table.h:105-112`、`src/nvidia/interface/gmcapi/gmcapi_gsp.h:31-43`）。
pub const CMD_GSP_SUSPEND: u32 = 0x0001_0004;
/// `GMCAPI_CMD_GSP_RESUME_DONE`：GSP から CPU への事象。引数は [`RESUME_DONE_PARAMS_BYTES`]
/// （`gmcapi_table.h:113-120`、`gmcapi_gsp.h:57-66`）。
pub const CMD_GSP_RESUME_DONE: u32 = 0x0001_0005;

/// `sizeof(GmcApiGspSuspendParams)`：`NvU64 flags` だけ（`gmcapi_gsp.h:40-43`）。
pub const SUSPEND_PARAMS_BYTES: usize = 8;
/// `GMCAPI_GSP_SUSPEND_FLAGS_PM_TRANSITION`（`gmcapi_gsp.h:49`）。
pub const SUSPEND_FLAG_PM_TRANSITION: u64 = 1 << 0;
/// `GMCAPI_GSP_SUSPEND_FLAGS_GC6_ENTERING`（`gmcapi_gsp.h:51`）。
pub const SUSPEND_FLAG_GC6_ENTERING: u64 = 1 << 1;
/// `GMCAPI_GSP_SUSPEND_FLAGS_HIBERNATE`（`gmcapi_gsp.h:53`）。
pub const SUSPEND_FLAG_HIBERNATE: u64 = 1 << 2;
/// `sizeof(GmcApiGspResumeDoneParams)`（`gmcapi_gsp.h:62-65`）。
pub const RESUME_DONE_PARAMS_BYTES: usize = 8;

/// `NV_OK`。
pub const NV_OK: u32 = 0;
/// `NV_ERR_NOT_SUPPORTED`（`src/common/sdk/nvidia/inc/nvstatuscodes.h:115`）。
pub const NV_ERR_NOT_SUPPORTED: u32 = 0x56;

/// `GMCAPI_HEADER` を読んだ値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GmcapiHeader {
    /// `command`（旗を含む）。
    pub command: u32,
    /// `size`。
    pub size: u32,
    /// `sequence`。
    pub sequence: u64,
    /// 頼みでは `max_response_size`、返事では `status`。
    pub status_or_max: u32,
}

impl GmcapiHeader {
    /// `command` の番号の部分。
    #[must_use]
    pub fn id(&self) -> u32 {
        self.command & COMMAND_ID_MASK
    }

    /// 返事の旗が立っているか。
    #[must_use]
    pub fn is_response(&self) -> bool {
        self.command & COMMAND_FLAG_RESPONSE != 0
    }

    /// 中身の頭から読む。40 バイトに満たなければ `None`。
    #[must_use]
    pub fn decode(b: &[u8]) -> Option<GmcapiHeader> {
        let u32_at = |o: usize| Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?));
        if b.len() < HEADER_BYTES {
            return None;
        }
        Some(GmcapiHeader {
            command: u32_at(HEADER_COMMAND_OFF)?,
            size: u32_at(HEADER_SIZE_OFF)?,
            sequence: u64::from_le_bytes(
                b.get(HEADER_SEQUENCE_OFF..HEADER_SEQUENCE_OFF + 8)?.try_into().ok()?,
            ),
            status_or_max: u32_at(HEADER_STATUS_OFF)?,
        })
    }

    /// 見出しと `data` を一続きにする。`size` は `data` の長さで書く。
    #[must_use]
    pub fn encode_with(&self, data: &[u8]) -> Vec<u8> {
        let mut out = vec![0u8; HEADER_BYTES + data.len()];
        out[HEADER_COMMAND_OFF..HEADER_COMMAND_OFF + 4].copy_from_slice(&self.command.to_le_bytes());
        let size = u32::try_from(data.len()).unwrap_or(u32::MAX);
        out[HEADER_SIZE_OFF..HEADER_SIZE_OFF + 4].copy_from_slice(&size.to_le_bytes());
        out[HEADER_SEQUENCE_OFF..HEADER_SEQUENCE_OFF + 8].copy_from_slice(&self.sequence.to_le_bytes());
        out[HEADER_STATUS_OFF..HEADER_STATUS_OFF + 4].copy_from_slice(&self.status_or_max.to_le_bytes());
        out[HEADER_BYTES..].copy_from_slice(data);
        out
    }
}

/// `GSP_INIT` の返事の鍵（`NVGMC_SC_*`、`src/nvidia/interface/gmcapi/gmcapi_gsp_config.h:30-148`）。
/// 読み手は `kernel_gsp.c:7729-7862` の `_kgspStaticInfoKeyHandler`。知っている鍵の型か数が違えば
/// 読み手は止まり、起動が `NV_ERR_INVALID_ARGUMENT` で失敗する。知らない鍵は読み飛ばす。
pub mod sc {
    /// `U32`（`gmcapi_gsp_config.h:33`）。読み手は `pSCI->chipSubRev`（`kernel_gsp.c:7748`）。
    pub const CHIP_SUB_REV: u16 = 0x0004;
    /// `U32`（`gmcapi_gsp_config.h:34`）。読み手は `pSCI->emulationRev1`（`kernel_gsp.c:7749`）。
    pub const EMULATION_REV1: u16 = 0x0005;
    /// `U64` の旗（`gmcapi_gsp_config.h:81-90`）。読み手は `kernel_gsp.c:7793-7805`。
    pub const BRANDING: u16 = 0x1000;
    /// `BRANDING_IS_CMP_SKU 8:8`（`gmcapi_gsp_config.h:90`）。
    pub const BRANDING_IS_CMP_SKU: u64 = 1 << 8;
    /// `U32`。`NV2080_CTRL_CMD_FB_GET_FB_REGION_INFO_MAX_ENTRIES` を越えると断られる。
    /// 索引付きの鍵より先に送る（索引は `numFBRegions` 未満でなければ断られる）。
    pub const FB_REGION_COUNT: u16 = 0x0010;
    /// `U32`、索引付き。
    pub const FB_REGION_PERFORMANCE: u16 = 0x0011;
    /// `U32`、索引付き。`0:0` 圧縮、`1:1` ISO、`2:2` 保護。
    pub const FB_REGION_FLAGS: u16 = 0x0012;
    /// `FB_REGION_FLAGS` の圧縮の印。
    pub const FB_REGION_FLAGS_COMPRESSION: u32 = 1 << 0;
    /// `FB_REGION_FLAGS` の ISO の印。
    pub const FB_REGION_FLAGS_ISO: u32 = 1 << 1;
    /// `FB_REGION_FLAGS` の保護の印。
    pub const FB_REGION_FLAGS_PROTECTED: u32 = 1 << 2;
    /// `U64`。
    pub const FB_LENGTH: u16 = 0x1010;
    /// `U64`、索引付き。
    pub const FB_REGION_BASE: u16 = 0x1011;
    /// `U64`、索引付き。
    pub const FB_REGION_LIMIT: u16 = 0x1012;
    /// `U64`、索引付き。
    pub const FB_REGION_RESERVED: u16 = 0x1013;
    /// `U64`。
    pub const BAR1_PDE_BASE: u16 = 0x1020;
    /// `U64`。
    pub const BAR2_PDE_BASE: u16 = 0x1021;
    /// `U64` の列。索引は最初の GMC の engine の型、値は型ごとの索引の印。
    pub const ENGINE_MASK: u16 = 0x1100;
    /// 文字列。
    pub const GPU_NAME_STRING: u16 = 0x2000;
    /// 文字列。
    pub const GPU_SHORT_NAME_STRING: u16 = 0x2001;
    /// 16 バイトの列。
    pub const GPU_GID_SHA1: u16 = 0x2002;
}

/// `GSP_INIT` の頼みの鍵（`NVGMC_SI_*`、`src/nvidia/interface/gmcapi/gmcapi_system_info.h`）。
pub mod si {
    /// `U64`。`5:5` が `GSP_NOCAT_ENABLED`（`gmcapi_system_info.h:132-140`）。
    pub const PLATFORM_FLAGS: u16 = 0x1001;
    /// `PLATFORM_FLAGS_GSP_NOCAT_ENABLED` の位置。
    pub const PLATFORM_FLAGS_GSP_NOCAT_ENABLED_BIT: u32 = 5;
    /// `U64`（`gmcapi_system_info.h:169`、書き手は `kernel_gsp.c:5061`）。
    pub const CONSOLE_MEM_SIZE: u16 = 0x1031;
    /// `U64`（`gmcapi_system_info.h:173`、書き手は `kernel_gsp.c:5138`）。
    pub const SYS_TIMER_OFFSET_NS: u16 = 0x1040;
    /// 文字列（`ARRAY8`、終わりの NUL を数に含む）。ゲストの `NV_VERSION_STRING`
    /// （`gmcapi_system_info.h:197`、書き手は `kernel_gsp.c:5200` の `NVKV_SET_STRING8`、
    /// 書き方は `src/nvidia/inc/libraries/nvkv/nvkv.h:270-284`）。
    pub const KERNEL_DRIVER_VERSION_STRING: u16 = 0x1101;
}

/// `GSP_INIT` の system info から、ゲストが言う `KERNEL_DRIVER_VERSION_STRING` の文字（最初の NUL の前まで）。
/// 鍵が無いか、NVKV として読めないか、`ARRAY8` でなければ `None`。文字はゲストの言い分なので、使う側が確かめる。
#[must_use]
pub fn kernel_driver_version(data: &[u8]) -> Option<Vec<u8>> {
    use crate::nvkv::{NvkvValue, decode, words_of};
    decode(&words_of(data)).ok()?.into_iter().find_map(|e| {
        match (e.idx, e.key == si::KERNEL_DRIVER_VERSION_STRING, e.value) {
            (0, true, NvkvValue::Bytes(b)) => {
                let end = b.iter().position(|x| *x == 0).unwrap_or(b.len());
                Some(b[..end].to_vec())
            }
            _ => None,
        }
    })
}

/// `NVGMC_ENGINE_TYPE_COUNT`（`src/nvidia/interface/gmcapi/gmcapi_engine_types.h:29-51`）。
pub const ENGINE_TYPE_COUNT: u16 = 0x14;

/// `NV2080_ENGINE_TYPE_*` の名前と、それが写る GMC の engine の型と索引
/// （`src/nvidia/src/kernel/gpu/gpu_engine_type.c:36-118` の `_NV_ENGINE_MAPPINGS`）。
/// NV2080 の値そのものは版ごとに測った表（`nv2080_engine_type:*`）から引く。
const ENGINE_MAP: &[(&str, u16, u16)] = &[
    ("GR", 0x01, 8),
    ("COPY", 0x02, 20),
    ("COMP_DECOMP_COPY", 0x02, 20),
    ("NVDEC", 0x03, 8),
    ("NVENC", 0x04, 4),
    ("VP", 0x05, 0),
    ("ME", 0x06, 0),
    ("PPP", 0x07, 0),
    ("MPEG", 0x08, 0),
    ("SW", 0x09, 0),
    ("TSEC", 0x0A, 0),
    ("VIC", 0x0B, 0),
    ("MP", 0x0C, 0),
    ("SEC2", 0x0D, 0),
    ("HOST", 0x0E, 0),
    ("DPU", 0x0F, 0),
    ("PMU", 0x10, 0),
    ("FBFLCN", 0x11, 0),
    ("NVJPEG", 0x12, 8),
    ("OFA", 0x13, 2),
];

/// NV2080 の値 `t` が、版 `v` でどの GMC の (型, 索引) に写るか。写らなければ `None`。
fn gmc_of_nv2080(t: u32, v: DriverVersion) -> Option<(u16, u16)> {
    let value_of = |name: &str| -> Option<u32> {
        let full = format!("nv2080_engine_type:NV2080_ENGINE_TYPE_{name}");
        let runs = ALL_VALUES.iter().find(|r| r.name == full)?;
        u32::try_from(runs.at(v).ok().flatten()?).ok()
    };
    for &(stem, ty, count) in ENGINE_MAP {
        if count == 0 {
            if value_of(stem) == Some(t) {
                return Some((ty, 0));
            }
            continue;
        }
        for i in 0..count {
            if value_of(&format!("{stem}{i}")) == Some(t) {
                return Some((ty, i));
            }
        }
    }
    None
}

/// NV2080 の索引の印（`engineCaps[]`）を、`NVGMC_SC_ENGINE_MASK` の値（最初の型と、型ごとの
/// 64 ビットの印）にする。受け手は `gpu_engine_type.c:255-277` で逆に戻す。
///
/// # Errors
/// 写らない NV2080 の値の印があれば、その値。
pub fn engine_masks(caps: &[u32], v: DriverVersion) -> Result<(u16, Vec<u64>), u32> {
    let mut masks = vec![0u64; usize::from(ENGINE_TYPE_COUNT)];
    for (w, word) in caps.iter().enumerate() {
        for bit in 0..32 {
            if word & (1 << bit) == 0 {
                continue;
            }
            let t = u32::try_from(w * 32 + bit).unwrap_or(u32::MAX);
            let (ty, idx) = gmc_of_nv2080(t, v).ok_or(t)?;
            masks[usize::from(ty)] |= 1 << idx;
        }
    }
    // 型 0（NONE）は送らない。受け手の対応の表で NONE は NULL に写る。
    Ok((1, masks[1..].to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_round_trips() {
        let h = GmcapiHeader {
            command: CMD_GSP_INIT | COMMAND_FLAG_RESPONSE,
            size: 0,
            sequence: 7,
            status_or_max: NV_OK,
        };
        let b = h.encode_with(&[1, 2, 3]);
        assert_eq!(b.len(), HEADER_BYTES + 3);
        let d = GmcapiHeader::decode(&b).expect("decodes");
        assert_eq!((d.id(), d.is_response(), d.size, d.sequence), (CMD_GSP_INIT, true, 3, 7));
    }

    /// GR0 と COPY2 と NVDEC0 の印は、GMC の GR の 0 番、COPY の 2 番、NVDEC の 0 番になる。
    #[test]
    fn engine_caps_map_onto_gmc_types() {
        let v = DriverVersion {
            major: 615,
            minor: 78,
            patch: 8,
        };
        let val = |n: &str| {
            let full = format!("nv2080_engine_type:NV2080_ENGINE_TYPE_{n}");
            ALL_VALUES
                .iter()
                .find(|r| r.name == full)
                .and_then(|r| r.at(v).ok().flatten())
                .expect("measured") as usize
        };
        let mut caps = [0u32; 4];
        for n in ["GR0", "COPY2", "NVDEC0"] {
            let t = val(n);
            caps[t / 32] |= 1 << (t % 32);
        }
        let (start, masks) = engine_masks(&caps, v).expect("maps");
        assert_eq!(start, 1);
        assert_eq!(masks[0x01 - 1], 1, "GR0");
        assert_eq!(masks[0x02 - 1], 1 << 2, "COPY2");
        assert_eq!(masks[0x03 - 1], 1, "NVDEC0");
        assert_eq!(masks.iter().filter(|m| **m != 0).count(), 3);
    }
}
