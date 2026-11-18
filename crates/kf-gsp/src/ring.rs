//! **S1 — the ring algebra.** Geometry, the acceptance predicate, the cursors.
//!
//! Everything here is `msgq`, NVIDIA's chip-agnostic SPSC ring library, reproduced so
//! that "would the guest accept this?" is answerable offline.
//!
//! ## ★ Where `msgq` lives, and the `+1` every line number below carries
//!
//! **The whole library moved between the two vendored trees.**
//! `ogkm-610: src/nvidia/src/libraries/msgq/msgq.c` is
//! `ogkm-580: src/common/shared/msgq/msgq.c`, and its headers moved from
//! `src/nvidia/inc/libraries/msgq/` to `src/common/shared/msgq/inc/msgq/`.
//!
//! The **content** did not move with it. `msgq.c` is byte-identical at the two tags apart
//! from one extra `#include` line in its 580 prologue, so **every `msgq.c` line cited
//! below is one higher at 580**; both numbers are given anyway, per the plan's §0.1 rule 2.
//! `msgq.h` and `msgq_priv.h` are byte-identical *and* line-identical at the two tags —
//! only their path differs.
//!
//! ★ 615 で `msgq` は版 2.0 になった（`ogkm-615.78.08: src/nvidia/inc/libraries/msgq/msgq_priv.h:31-120`、
//! `src/nvidia/src/libraries/msgq/msgq.c`）。見出しは `versionMajor`・`versionMinor`・`size`・
//! `msgSize`・`msgCount`・`entryOff`・`reserved[3]` になり、読み書きの位置は見出しから GPU の
//! register へ移り、増え続ける数になった。この違いは [`MsgqAbi::wire`]（測った表の
//! `msgqTxHeader`・`msgqRxHeader`・`gsp_msgq_consts`）と [`RingCounting`] が持ち、この部品の
//! 手順は一つのまま。
//!
//! The library carries no HAL and no `_IMPL`: every function is `sysSHARED_CODE`, one
//! implementation for all chips and for the RISC-V side as well.
//!
//! ## Rule GSP-P1 — derive, don't declare
//!
//! **Every ring parameter is read out of the header the guest itself wrote**
//! (`ogkm-610: msgq.c:236-251, 284-306`, `ogkm-580: :237-252, 285-307`,
//! `ogkm-615.78.08: msgq.c:80-180`), so `RM_PAGE_SIZE`, `0x40000` and `msgCount` are all
//! **derivable**, and none of them is a constant in this crate. What cannot be derived — the
//! header's shape, the version, `MSGQ_MSG_SIZE_MIN`, the `MSGQ_FLAGS_SWAP_RX` bit — is Axis A
//! and arrives in a [`MsgqAbi`] value.

use crate::fault::{GspFault, RxLinkCode};
use crate::ram::{GuestRam, RegionMap};
use core::num::NonZeroU32;
use kf_abi::versions::{MsgqPointerWire, MsgqWire};

/// The Axis-A constants `msgq` needs that the guest does **not** declare anywhere.
///
/// 見出しの形、版の印、`MSGQ_MSG_SIZE_MIN`、位置の置き場所は、測った表から来る [`MsgqWire`] が持つ
/// （`kf_abi::versions::DriverAbiTable::msgq_wire`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MsgqAbi {
    /// 見出しの形と `msgq` の定数。
    pub wire: MsgqWire,
    /// The stride the shared region's self-describing page table is written in — one
    /// `RmPhysAddr` per `RM_PAGE_SIZE` page (`ogkm-610: message_queue_cpu.c:295-316`,
    /// `ogkm-580: :273-294`, `ogkm-615.78.08: :287-312`).
    ///
    /// ★ **This is `RM_PAGE_SIZE`, a driver constant, and emphatically not the host CPU
    /// page size** (`src/nvidia/inc/kernel/gpu/mem_mgr/rm_page_size.h:38`:
    /// `#define RM_PAGE_SIZE 4096` — same path, same line, same text at `ogkm-580`,
    /// `ogkm-610` and `ogkm-615.78.08`). On an arm64 host with 64 KiB pages the guest's table
    /// is still written in 4 KiB strides.
    pub region_page_size: u32,
}

impl MsgqAbi {
    /// 位置の数え方。
    #[must_use]
    pub fn counting(&self) -> RingCounting {
        match self.wire.pointers {
            MsgqPointerWire::InBackingStore { .. } => RingCounting::Modular,
            MsgqPointerWire::Registers => RingCounting::Monotonic,
        }
    }
}

/// 列の位置の数え方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RingCounting {
    /// ≤ 610：位置は `msgCount` で割った余りで、満杯と空を分けるために一つ空けておく
    /// （`ogkm-610: msgq.c:490-496, 660-666`）。
    Modular,
    /// 615 から：位置は増え続ける数で、区画は `位置 % msgCount`。差が `msgCount` なら満杯
    /// （`ogkm-615.78.08: src/nvidia/inc/libraries/msgq/msgq_priv.h:55-63`、
    /// `src/nvidia/src/libraries/msgq/msgq.c:283-321, 398-428`）。
    Monotonic,
}

impl RingCounting {
    /// 受け手が読める数。
    ///
    /// # Errors
    ///
    /// [`GspFault::PeerWritePtrOutOfRange`]。
    pub fn available(
        self,
        write_ptr: u32,
        read_ptr: u32,
        count: MsgCount,
    ) -> Result<u32, GspFault> {
        match self {
            RingCounting::Modular => available_elements(write_ptr, read_ptr, count),
            RingCounting::Monotonic => {
                let d = write_ptr.wrapping_sub(read_ptr);
                if d > count.get() {
                    return Err(GspFault::PeerWritePtrOutOfRange {
                        value: write_ptr,
                        count: count.get(),
                    });
                }
                Ok(d)
            }
        }
    }

    /// 送り手が書ける数。
    ///
    /// # Errors
    ///
    /// [`GspFault::PeerReadPtrOutOfRange`]。
    pub fn free(self, read_ptr: u32, write_ptr: u32, count: MsgCount) -> Result<u32, GspFault> {
        match self {
            RingCounting::Modular => free_elements(read_ptr, write_ptr, count),
            RingCounting::Monotonic => {
                let d = write_ptr.wrapping_sub(read_ptr);
                if d > count.get() {
                    return Err(GspFault::PeerReadPtrOutOfRange {
                        value: read_ptr,
                        count: count.get(),
                    });
                }
                Ok(count.get() - d)
            }
        }
    }

    /// 位置 `p` を `n` 進める。
    #[must_use]
    pub fn advance(self, p: u32, n: u32, count: MsgCount) -> u32 {
        match self {
            RingCounting::Modular => {
                let sum = (u64::from(p) + u64::from(n)) % u64::from(count.get());
                u32::try_from(sum).unwrap_or(0)
            }
            RingCounting::Monotonic => p.wrapping_add(n),
        }
    }

    /// 結んだばかりの送り手の空きの数。`msgqTxCreate` が `txFree` に入れる値
    /// （`ogkm-610: msgq.c:258-261` は `msgCount - 1`、`ogkm-615.78.08: msgq.c:148-149` は `msgCount`）。
    #[must_use]
    pub fn fresh_free(self, count: MsgCount) -> u32 {
        match self {
            RingCounting::Modular => count.get() - 1,
            RingCounting::Monotonic => count.get(),
        }
    }
}

/// A ring's element count — **never zero, by type**.
///
/// `mode2_gsp_port_plan.md` §7-G2: the C artifact divides by `s->q_msgcount` with no
/// guard (`C:1615`), which a guest reaches by publishing a zeroed header — a SIGFPE in
/// QEMU. Here division by zero is not a check that can be forgotten; it is a value that
/// cannot be constructed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MsgCount(NonZeroU32);

impl MsgCount {
    /// Validate a guest-declared element count.
    ///
    /// # Errors
    ///
    /// [`GspFault::MsgCountZero`].
    pub fn new(n: u32) -> Result<MsgCount, GspFault> {
        NonZeroU32::new(n)
            .map(MsgCount)
            .ok_or(GspFault::MsgCountZero)
    }

    /// The count.
    #[must_use]
    pub fn get(self) -> u32 {
        self.0.get()
    }

    /// Reduce a ring position to a slot index. The only modulo in the crate.
    #[must_use]
    pub fn slot(self, n: u32) -> Slot {
        Slot(n % self.0.get())
    }
}

/// A validated slot index: always `< msgCount`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Slot(u32);

impl Slot {
    /// The index.
    #[must_use]
    pub fn index(self) -> u32 {
        self.0
    }
}

/// The `msgqTxHeader` a queue's producer publishes, decoded.
///
/// Not a `#[repr(C)]` mirror — decoding reads each field at the offset and width the
/// measured layout gives ([`MsgqWire`]). 615 からの版 2.0 の見出しには `writePtr`・`flags`・
/// `rxHdrOff` が無く、その三つは 0 として持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TxHeader {
    /// `version`（2.0 からは `versionMajor`）— must equal the wire's version or the peer
    /// refuses with `-9`.
    pub version: u32,
    /// `size` — the whole backing store, in bytes.
    pub size: u32,
    /// `msgSize` — one element, in bytes.
    pub msg_size: u32,
    /// `msgCount` — elements in the ring.
    pub msg_count: u32,
    /// `writePtr` — the producer's position, modulo `msgCount`（版 2.0 では無い）。
    pub write_ptr: u32,
    /// `flags` — carries `MSGQ_FLAGS_SWAP_RX`（版 2.0 では無い）。
    pub flags: u32,
    /// `rxHdrOff` — where the *consumer's* header sits in this backing store（版 2.0 では無い）。
    pub rx_hdr_off: u32,
    /// `entryOff` — where the elements start in this backing store.
    pub entry_off: u32,
}

fn get(bytes: &[u8], off: usize, width: usize) -> u32 {
    let mut b = [0u8; 4];
    b[..width].copy_from_slice(&bytes[off..off + width]);
    u32::from_le_bytes(b)
}

fn set(out: &mut [u8], off: usize, width: usize, v: u32) {
    out[off..off + width].copy_from_slice(&v.to_le_bytes()[..width]);
}

impl TxHeader {
    /// Decode a header from the guest's backing store.
    ///
    /// # Errors
    ///
    /// [`GspFault::Truncated`] if fewer than `wire.header_bytes` bytes are supplied.
    pub fn decode(wire: &MsgqWire, bytes: &[u8]) -> Result<TxHeader, GspFault> {
        if bytes.len() < wire.header_bytes {
            return Err(GspFault::Truncated {
                need: wire.header_bytes,
                have: bytes.len(),
            });
        }
        let (write_ptr, flags, rx_hdr_off) = match wire.pointers {
            MsgqPointerWire::InBackingStore {
                write_ptr_off,
                flags_off,
                rx_hdr_off_off,
                ..
            } => (
                get(bytes, write_ptr_off, 4),
                get(bytes, flags_off, 4),
                get(bytes, rx_hdr_off_off, 4),
            ),
            MsgqPointerWire::Registers => (0, 0, 0),
        };
        Ok(TxHeader {
            version: get(bytes, wire.version.off, wire.version.bytes),
            size: get(bytes, wire.size_off, 4),
            msg_size: get(bytes, wire.msg_size_off, 4),
            msg_count: get(bytes, wire.msg_count_off, 4),
            write_ptr,
            flags,
            rx_hdr_off,
            entry_off: get(bytes, wire.entry_off_off, 4),
        })
    }

    /// Encode a header for publication. 書かない欄（版 2.0 の `versionMinor` と `reserved`）は 0。
    #[must_use]
    pub fn encode(&self, wire: &MsgqWire) -> Vec<u8> {
        let mut out = vec![0u8; wire.header_bytes];
        set(&mut out, wire.version.off, wire.version.bytes, self.version);
        set(&mut out, wire.size_off, 4, self.size);
        set(&mut out, wire.msg_size_off, 4, self.msg_size);
        set(&mut out, wire.msg_count_off, 4, self.msg_count);
        set(&mut out, wire.entry_off_off, 4, self.entry_off);
        if let MsgqPointerWire::InBackingStore {
            write_ptr_off,
            flags_off,
            rx_hdr_off_off,
            ..
        } = wire.pointers
        {
            set(&mut out, write_ptr_off, 4, self.write_ptr);
            set(&mut out, flags_off, 4, self.flags);
            set(&mut out, rx_hdr_off_off, 4, self.rx_hdr_off);
        }
        out
    }
}

/// Run the guest's own `msgqRxLink` acceptance predicate against a header we are about
/// to publish.
///
/// Reproduced check-for-check from `ogkm-610: msgq.c:329-405` (`ogkm-580: :330-406`), in
/// the guest's order, with the guest's return codes. Two of the checks are *guest-local state*
/// and cannot be evaluated from here — `-1` (the handle is already linked) and `-5` (a null
/// backing store) — so they are absent from this function and present in [`RxLinkCode`] only
/// as vocabulary.
///
/// 版 2.0 の `-10` は `msgCount` の一致だけを見る（`ogkm-615.78.08: msgq.c:250-260`）。
/// `rxHdrOff` の項は位置が見出しにある版だけのもの。
///
/// `peer_tx_rx_hdr_off` is the **command** queue's `rxHdrOff`, not ours: check `-10`'s
/// middle term reads `pQueue->tx.rxHdrOff`, the local TX side's value, while every other
/// term reads the header under test (`ogkm-610: msgq.c:400-405`, `ogkm-580: :401-406`).
/// Reproduced as-is — it looks like an upstream `tx`/`rx` typo, but it is what ships and
/// what the guest will run.
///
/// # Errors
///
/// The exact [`RxLinkCode`] the guest would return.
pub fn rx_link_check(
    published: &TxHeader,
    peer_tx_rx_hdr_off: u32,
    size: u32,
    msg_size: u32,
    abi: &MsgqAbi,
) -> Result<(), RxLinkCode> {
    let wire = &abi.wire;
    if msg_size < wire.msg_size_min {
        return Err(RxLinkCode::MsgSizeBelowMin); // -2
    }
    if msg_size > size {
        return Err(RxLinkCode::MsgSizeAboveQueue); // -3
    }
    if size < published.entry_off.saturating_add(msg_size) {
        return Err(RxLinkCode::EntryOffTooLarge); // -6
    }
    if published.size != size {
        return Err(RxLinkCode::SizeMismatch); // -7
    }
    if published.msg_size != msg_size {
        return Err(RxLinkCode::MsgSizeMismatch); // -8
    }
    if published.version != wire.version.value {
        return Err(RxLinkCode::VersionMismatch); // -9
    }
    let derived_count = size
        .saturating_sub(published.entry_off)
        .checked_div(msg_size)
        .unwrap_or(0);
    let pointer_terms_ok = match wire.pointers {
        MsgqPointerWire::InBackingStore {
            rx_header_bytes, ..
        } => {
            let rx = u32::try_from(rx_header_bytes).unwrap_or(u32::MAX);
            published.rx_hdr_off >= u32::try_from(wire.header_bytes).unwrap_or(u32::MAX)
                && published.entry_off >= peer_tx_rx_hdr_off.saturating_add(rx)
        }
        MsgqPointerWire::Registers => true,
    };
    if !pointer_terms_ok || published.msg_count != derived_count {
        return Err(RxLinkCode::DerivedFieldsMismatch); // -10
    }
    Ok(())
}

/// Free elements in a ring we produce into, exactly as the peer computes it.
///
/// `free = readPtr + msgCount - writePtr - 1`, then one conditional subtraction of
/// `msgCount` (`ogkm-610: msgq.c:490-496`, `ogkm-580: :491-497`). The `-1` is what keeps a
/// full ring distinguishable from an empty one: `msgqRxGetReadAvailable` reduces modulo
/// `msgCount`, so exactly `msgCount` outstanding elements read as **0 available**
/// (`ogkm-610: msgq.c:660-666`, `ogkm-580: :661-667`).
///
/// The out-of-range guard mirrors `ogkm-610: msgq.c:485-488` (`ogkm-580: :486-489`), which
/// returns "no free space" for the same case; here it is a **named fault** instead,
/// because `readPtr` lives in guest-writable memory and §7-G5 requires every
/// guest-supplied scalar to be refused by
/// name rather than folded into a benign zero.
///
/// # Errors
///
/// [`GspFault::PeerReadPtrOutOfRange`].
pub fn free_elements(read_ptr: u32, write_ptr: u32, count: MsgCount) -> Result<u32, GspFault> {
    let n = count.get();
    if read_ptr >= n {
        return Err(GspFault::PeerReadPtrOutOfRange {
            value: read_ptr,
            count: n,
        });
    }
    // ★ Widened to `u64` for the addition alone. `MsgCount` admits any non-zero `u32`,
    // so `read_ptr + n` is representable only while `n <= 2^31` — and the guest supplies
    // both. Found by the `gsp_msgq` fuzz target (2026-08-01), which reaches it directly
    // because it constructs a `MsgCount` from a raw `u32` exactly as the type permits.
    //
    // ⚠ **Not reachable through `MsgqGeometry::bind` today**: `rx_link_check` requires
    // `msgCount == (size - entryOff) / msgSize` with `msgSize >= MSGQ_MSG_SIZE_MIN` (16),
    // so a bound ring's count is at most `u32::MAX / 16`. The widening is here anyway
    // because the precondition that saves it lives in a *different function*, is not
    // stated on this one, and a `pub fn` whose declared domain is `MsgCount` must be
    // total over `MsgCount`. The pre-widening failure was a panic under
    // `overflow-checks` and a WRAPPED count without them — and a wrong free-count
    // desynchronises the ring silently, which is worse than the panic.
    let n64 = u64::from(n);
    let mut free = u64::from(read_ptr) + n64 - u64::from(write_ptr % n) - 1;
    if free >= n64 {
        free -= n64;
    }
    // Cannot truncate: the reduction above leaves `free < n <= u32::MAX`.
    Ok(u32::try_from(free).unwrap_or(0))
}

/// Elements available to consume, exactly as the peer computes it.
///
/// `avail = writePtr + msgCount - readPtr`, one conditional subtraction, **no `-1`**
/// (`ogkm-610: msgq.c:660-666`, `ogkm-580: :661-667`). The guard is on the *peer's*
/// `writePtr` (`ogkm-610: msgq.c:655-658`, `ogkm-580: :656-659`) — hostile input to us in
/// precisely the way ours is to it.
///
/// # Errors
///
/// [`GspFault::PeerWritePtrOutOfRange`].
pub fn available_elements(write_ptr: u32, read_ptr: u32, count: MsgCount) -> Result<u32, GspFault> {
    let n = count.get();
    if write_ptr >= n {
        return Err(GspFault::PeerWritePtrOutOfRange {
            value: write_ptr,
            count: n,
        });
    }
    // Widened for the same reason as [`free_elements`]; see the note there.
    let n64 = u64::from(n);
    let mut avail = u64::from(write_ptr) + n64 - u64::from(read_ptr % n);
    if avail >= n64 {
        avail -= n64;
    }
    Ok(u32::try_from(avail).unwrap_or(0))
}

/// Our **position** in a ring we produce into (the status queue).
///
/// ★ Three counters are routinely confused, and naming them apart is half the work. This
/// type holds only the two that are *binding-scoped* — a ring position is meaningless
/// without the ring it indexes, so it dies with the binding. The per-message **sequence
/// number** is deliberately NOT here: it outlives a re-link by protocol
/// (`msgqRxLink` sets `rxReadPtr = 0` at `ogkm-610: msgq.c:435` / `ogkm-580: :436`, and
/// nothing in either GSP tree ever *assigns* `rxSeqNum` — it is only `++`'d,
/// `ogkm-610: message_queue_cpu.c:836`, `ogkm-580: :782`), so it lives on the FSM, where
/// survival is the rule rather than an oversight.
///
/// ★ One seam, and it does not change the above: at 610 the `++` is unconditional at the
/// `exit:` label; at 580 it sits in the `else` arm of `msgqRxMarkConsumed`, so a failed
/// mark-consumed leaves `rxSeqNum` where it was. Either way it is never reset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TxCursor {
    /// Ring position：位置が見出しにある版では `< msgCount`、版 2.0 では増え続ける数
    /// （[`RingCounting`]）。
    pub write_ptr: u32,
    /// ★ The producer's **cached** free-element count, exactly as `msgq` keeps it.
    ///
    /// `msgqTxCreate` seeds it `msgCount - 1` with the comment *"Allow adding queue
    /// messages before rx is linked"* (`ogkm-610: msgq.c:258-261`, `ogkm-580: :259-262`),
    /// and `msgqTxSubmitBuffers` consults the cache **first**, falling through to a live
    /// read of the peer's pointer only when the cache says there is not enough room
    /// (`ogkm-610: msgq.c:544-547`, `ogkm-580: :545-548`), then decrements it by the
    /// elements submitted (`ogkm-610: :579`, `ogkm-580: :580`).
    ///
    /// This is not an optimisation to be simplified away. At a **rebind** the peer's
    /// published read pointer still holds the *previous* life's value until the guest's
    /// own `msgqRxLink` zeroes it (`ogkm-610: msgq.c:435-437`, `ogkm-580: :436-438`) — and
    /// a stale `readPtr` of 1 computes `free == 0`, which would refuse the very
    /// `GSP_INIT_DONE` the guest is spinning for. The driver's own cache is what makes the
    /// first post after a bind
    /// legal, so the port keeps it.
    pub free_cache: u32,
}

impl TxCursor {
    /// A cursor for a freshly bound ring: position 0, [`RingCounting::fresh_free`] free.
    #[must_use]
    pub fn fresh(count: MsgCount, counting: RingCounting) -> TxCursor {
        TxCursor {
            write_ptr: 0,
            free_cache: counting.fresh_free(count),
        }
    }
}

/// Our position in a ring we consume from (the command queue). Binding-scoped, for the
/// same reason [`TxCursor`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RxCursor {
    /// Ring position（[`TxCursor::write_ptr`] と同じ数え方）。
    pub read_ptr: u32,
}

/// The validated geometry of one bound CPU↔GSP queue pair.
///
/// Constructed only by [`MsgqGeometry::bind`], which reads the guest's own command-queue
/// header and checks it with [`rx_link_check`]. Holds a [`RegionMap`], never a base
/// address (GSP-D8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MsgqGeometry {
    region: RegionMap,
    cmd_off: u64,
    stat_off: u64,
    header: TxHeader,
    msg_count: MsgCount,
    wire: MsgqWire,
}

impl MsgqGeometry {
    /// Read the guest's command-queue header out of the region and validate it.
    ///
    /// `cmd_off`/`stat_off` are the guest's `cmdQueueOffset`/`statQueueOffset` — **byte
    /// offsets into the region**, not addresses (`ogkm-610: kernel_gsp.c:5484-5485`,
    /// `ogkm-580: :4488-4489`, `ogkm-615.78.08: :6151-6152`).
    ///
    /// ⚠ 状態の列の大きさは、命令の列の見出しと同じと見なす：公開する見出しは CPU-RM の命令の列の
    /// 見出しの写しだから。615 では状態の列の大きさを registry で変えられる
    /// （`ogkm-615.78.08: message_queue_cpu.c:97-104`）が、初期化の引数はその大きさを渡さないので、
    /// 変えた構成はここで扱わない。
    ///
    /// # Errors
    ///
    /// [`GspFault::GeometryRejected`] with the code the guest's own `msgqRxLink` would
    /// return, [`GspFault::MsgCountZero`], [`GspFault::SwapRxNotAgreed`], or a region /
    /// guest-RAM refusal.
    pub fn bind(
        ram: &mut dyn GuestRam,
        region: RegionMap,
        cmd_off: u64,
        stat_off: u64,
        abi: &MsgqAbi,
    ) -> Result<MsgqGeometry, GspFault> {
        let wire = abi.wire;
        let mut buf = vec![0u8; wire.header_bytes];
        region.read(ram, cmd_off, &mut buf)?;
        let header = TxHeader::decode(&wire, &buf)?;

        // ★ Item 11 of the invariant list. `rxSwapped` is the AND of BOTH sides' flags
        // (`ogkm-610: msgq.c:411-412`, `ogkm-580: :412-413`); the guest always sets it in
        // its `msgqTxCreate` call (`ogkm-610: message_queue_cpu.c:174-180`,
        // `ogkm-580: :155-161`) and nouveau hardcodes it (`nv: r535/gsp.c:1171`). Without it
        // the read-pointer polarity flips and both sides deadlock **silently, with no
        // error**. 版 2.0 には `flags` も入れ替えも無い。
        if let MsgqPointerWire::InBackingStore { swap_rx_flag, .. } = wire.pointers
            && header.flags & swap_rx_flag == 0
        {
            return Err(GspFault::SwapRxNotAgreed {
                flags: header.flags,
            });
        }

        let msg_count = MsgCount::new(header.msg_count)?;

        // The header we are about to publish for the status queue is the guest's own,
        // with writePtr reset — the C's strategy (`C:3437-3444`), and not a shortcut:
        // it satisfies checks -7..-10 by construction for whatever parameters the guest
        // chose, and it carries the guest's `flags` across.
        let published = TxHeader {
            write_ptr: 0,
            ..header
        };
        rx_link_check(
            &published,
            header.rx_hdr_off,
            header.size,
            header.msg_size,
            abi,
        )
        .map_err(GspFault::GeometryRejected)?;

        let geom = MsgqGeometry {
            region,
            cmd_off,
            stat_off,
            header: published,
            msg_count,
            wire,
        };
        // Both queues must fit inside the region the guest described, or an element
        // access would resolve outside it. Checked once, here, so no later access can be
        // the first to discover it.
        let end = u64::from(geom.header.size);
        geom.region.runs(cmd_off, end)?;
        geom.region.runs(stat_off, end)?;
        Ok(geom)
    }

    /// The header this binding publishes for the status queue.
    #[must_use]
    pub fn published_header(&self) -> TxHeader {
        self.header
    }

    /// [`Self::published_header`] as the bytes written at the status queue's start.
    #[must_use]
    pub fn published_header_bytes(&self) -> Vec<u8> {
        self.header.encode(&self.wire)
    }

    /// The ring's element count.
    #[must_use]
    pub fn msg_count(&self) -> MsgCount {
        self.msg_count
    }

    /// 位置の数え方。
    #[must_use]
    pub fn counting(&self) -> RingCounting {
        match self.wire.pointers {
            MsgqPointerWire::InBackingStore { .. } => RingCounting::Modular,
            MsgqPointerWire::Registers => RingCounting::Monotonic,
        }
    }

    /// One element's size in bytes — the stride the ring was created with, which is also
    /// the driver's element-size floor (`RM_PAGE_SIZE` at 580, 610 and 615). This accessor
    /// reads no constant: it returns the `msgSize` the guest published.
    #[must_use]
    pub fn element_size(&self) -> u32 {
        self.header.msg_size
    }

    /// The region the queues live in.
    #[must_use]
    pub fn region(&self) -> &RegionMap {
        &self.region
    }

    /// 状態の列の見出しの位置（region の中のバイトの位置）。
    #[must_use]
    pub fn stat_header_off(&self) -> u64 {
        self.stat_off
    }

    /// 見出しの形。
    #[must_use]
    pub fn wire(&self) -> MsgqWire {
        self.wire
    }

    fn in_store(&self) -> Option<(usize, usize)> {
        match self.wire.pointers {
            MsgqPointerWire::InBackingStore {
                write_ptr_off,
                read_ptr_off,
                ..
            } => Some((write_ptr_off, read_ptr_off)),
            MsgqPointerWire::Registers => None,
        }
    }

    /// Offset of the guest's command-queue `writePtr`（位置が register にある版では `None`）。
    #[must_use]
    pub fn cmd_write_ptr_off(&self) -> Option<u64> {
        self.in_store().map(|(w, _)| self.cmd_off + w as u64)
    }

    /// Offset of our status-queue `writePtr`（同じく）。
    #[must_use]
    pub fn stat_write_ptr_off(&self) -> Option<u64> {
        self.in_store().map(|(w, _)| self.stat_off + w as u64)
    }

    /// Where the guest publishes **its** consumption of the status queue.
    ///
    /// With `MSGQ_FLAGS_SWAP_RX` agreed, each side writes the read pointer into *its own*
    /// backing store's rx header (`ogkm-610: msgq.c:416-419`, `ogkm-580: :417-420`), and
    /// the guest's own store is the command queue.
    #[must_use]
    pub fn peer_stat_read_ptr_off(&self) -> Option<u64> {
        self.in_store()
            .map(|(_, r)| self.cmd_off + u64::from(self.header.rx_hdr_off) + r as u64)
    }

    /// Where **we** publish our consumption of the command queue: the status queue's rx
    /// header.
    ///
    /// The C found this the expensive way — writing it to `cmd_base + rxHdrOff` instead
    /// left the guest seeing zero free space and reporting *"buffer is full"* once ~63
    /// command elements had accumulated (`C: src/qemu/nvkvm_gpu_emul.c:3352-3358`).
    #[must_use]
    pub fn cmd_read_ptr_ack_off(&self) -> Option<u64> {
        self.in_store()
            .map(|(_, r)| self.stat_off + u64::from(self.header.rx_hdr_off) + r as u64)
    }

    /// Offset of command-queue element `slot`.
    #[must_use]
    pub fn cmd_element_off(&self, slot: Slot) -> u64 {
        self.cmd_off
            + u64::from(self.header.entry_off)
            + u64::from(slot.index()) * u64::from(self.header.msg_size)
    }

    /// Offset of status-queue element `slot`.
    #[must_use]
    pub fn stat_element_off(&self, slot: Slot) -> u64 {
        self.stat_off
            + u64::from(self.header.entry_off)
            + u64::from(slot.index()) * u64::from(self.header.msg_size)
    }
}

kf_util::assert_send_sync!(
    MsgqAbi,
    RingCounting,
    MsgCount,
    Slot,
    TxHeader,
    TxCursor,
    RxCursor,
    MsgqGeometry
);
