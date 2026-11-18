//! GSP の列の位置の四つの register：`NV_PGSP_QUEUE_HEAD/TAIL(i)` と `NV_PGSP_MSGQ_HEAD/TAIL(i)`。
//!
//! 番地は全部の世代で同じ。615 の HAL は TU102 から GR102 まで `gpuGetGspMsgQueueRegisters_TU102`
//! を結び（`ogkm-615.78.08: src/nvidia/generated/g_gpu_nvoc.c:2777-2780`）、その実装は TU102 の
//! 見出しの番地を返す（`src/nvidia/src/kernel/gpu/arch/turing/kern_gpu_tu102.c:596-605`、番地は
//! `src/common/inc/swref/published/turing/tu102/dev_gsp.h:38-49`）。だから falcon の世代の model も
//! FSP の世代の model も、ここを使う。

use kf_arch::{GspObservation, GspReg};

/// `NV_PGSP_QUEUE_HEAD(0)`（`dev_gsp.h:38`）。
pub(crate) const QUEUE_HEAD0: u64 = 0x0011_0c00;
/// `NV_PGSP_QUEUE_TAIL(0)`（`dev_gsp.h:41`）。
pub(crate) const QUEUE_TAIL0: u64 = 0x0011_0c04;
/// `NV_PGSP_MSGQ_HEAD(0)`（`dev_gsp.h:44`）。
pub(crate) const MSGQ_HEAD0: u64 = 0x0011_0c80;
/// `NV_PGSP_MSGQ_TAIL(0)`（`dev_gsp.h:47`）。
pub(crate) const MSGQ_TAIL0: u64 = 0x0011_0c84;
/// `NV_PGSP_QUEUE_HEAD__SIZE_1`（`dev_gsp.h:39`）。四つとも同じ数で、間は 8。
pub(crate) const QUEUE_COUNT: u64 = 8;
const STRIDE: u64 = 8;

/// `reg` がこの四つのどれかなら、その番地（`Some(None)` は索引が範囲の外）。それ以外は `None`。
pub(crate) fn at(reg: GspReg) -> Option<Option<u64>> {
    let (base, i) = match reg {
        GspReg::GspQueueHead(i) => (QUEUE_HEAD0, i),
        GspReg::GspQueueTail(i) => (QUEUE_TAIL0, i),
        GspReg::GspMsgqHead(i) => (MSGQ_HEAD0, i),
        GspReg::GspMsgqTail(i) => (MSGQ_TAIL0, i),
        _ => return None,
    };
    Some((u64::from(i) < QUEUE_COUNT).then(|| base + u64::from(i) * STRIDE))
}

/// 番地 `off` がこの四つのどれかなら、その register。
pub(crate) fn decode(off: u64) -> Option<GspReg> {
    #[allow(clippy::cast_possible_truncation)]
    let index = |base: u64| {
        (off >= base && off < base + QUEUE_COUNT * STRIDE && (off - base).is_multiple_of(STRIDE))
            .then(|| ((off - base) / STRIDE) as u8)
    };
    index(QUEUE_HEAD0)
        .map(GspReg::GspQueueHead)
        .or_else(|| index(QUEUE_TAIL0).map(GspReg::GspQueueTail))
        .or_else(|| index(MSGQ_HEAD0).map(GspReg::GspMsgqHead))
        .or_else(|| index(MSGQ_TAIL0).map(GspReg::GspMsgqTail))
}

/// 読み返す値。位置が register にある版では列 0 の四つの値を、それ以外の索引と、位置が共有の記憶に
/// ある版では 0 を返す。この四つでなければ `None`。
pub(crate) fn encode(reg: GspReg, obs: &GspObservation) -> Option<u64> {
    let p = obs.queue_pointers.unwrap_or_default();
    Some(u64::from(match reg {
        GspReg::GspQueueHead(0) => p.cmd_head,
        GspReg::GspQueueTail(0) => p.cmd_tail,
        GspReg::GspMsgqHead(0) => p.msg_head,
        GspReg::GspMsgqTail(0) => p.msg_tail,
        GspReg::GspQueueHead(_)
        | GspReg::GspQueueTail(_)
        | GspReg::GspMsgqHead(_)
        | GspReg::GspMsgqTail(_) => 0,
        _ => return None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kf_arch::QueuePointers;

    #[test]
    fn every_queue_register_round_trips() {
        for i in 0..8u8 {
            for reg in [
                GspReg::GspQueueHead(i),
                GspReg::GspQueueTail(i),
                GspReg::GspMsgqHead(i),
                GspReg::GspMsgqTail(i),
            ] {
                let off = at(reg).flatten().expect("in range");
                assert_eq!(decode(off), Some(reg));
            }
        }
        assert_eq!(at(GspReg::GspQueueTail(8)), Some(None));
        assert_eq!(decode(QUEUE_HEAD0 + 2), None);
    }

    #[test]
    fn the_registers_read_back_the_observed_pointers() {
        let obs = GspObservation {
            queue_pointers: Some(QueuePointers {
                cmd_head: 5,
                cmd_tail: 4,
                msg_head: 3,
                msg_tail: 2,
            }),
            ..GspObservation::default()
        };
        assert_eq!(encode(GspReg::GspQueueTail(0), &obs), Some(4));
        assert_eq!(encode(GspReg::GspMsgqHead(0), &obs), Some(3));
        assert_eq!(encode(GspReg::GspMsgqHead(1), &obs), Some(0));
        assert_eq!(
            encode(GspReg::GspMsgqTail(0), &GspObservation::default()),
            Some(0)
        );
    }
}
