//! Axis A: the **robust-channel** event a GSP sends when it has serviced a fault.
//!
//! `docs/design/simulated_gpu_fault.md`. This module owns exactly one thing — the bytes
//! of `rpc_rc_triggered_v17_02` (ゲストの版ごとに測った形：[`RcTriggered::encode`]) — and it owns them because it is the quarantine
//! (decision #2): the layout is an NVIDIA `#[repr(C)]`, so no crate above may state a
//! field offset for it.
//!
//! ## Why THIS message is the fault shape, and not a fault-buffer entry
//!
//! Stated here because a reader arriving from the hardware side will expect the other
//! answer. On a GSP-enabled driver the RC path is **run on the GSP and reported to the
//! CPU by RPC** — the vendor's own comment on the receiver says so in as many words:
//!
//! > *"RC error handling ("Channel Teardown sequence") is executed in GSP-RM. Client
//! > notifications, OS interaction etc happen in CPU-RM (Kernel RM)."*
//! > (`ogkm-580: src/nvidia/src/kernel/gpu/gsp/kernel_gsp.c:541-545`)
//!
//! In Mode 2 **we are the GSP**, so this event is not an approximation of what hardware
//! would do — it is the message the component we are impersonating is the one to send.
//! The full argument, including what the hardware fault buffer would have cost, is in
//! the design note.
//!
//! ## ★ The journal is EMPTY, deliberately
//!
//! `rcJournalBuffer[]` is a flexible tail of `RmRCCommonJournal_RECORD` +
//! `RmRcDiag_RECORD` pairs which the receiver copies into the system-wide journal
//! (`ogkm-580: kernel_gsp.c:596-641`). The loop is `for (i = 0; i <
//! rcJournalBufferSize / recordSize; i++)`, so a size of zero runs it zero times — an
//! honest "no diagnostic records" rather than a fabricated register dump. We have no
//! register dump: nothing was read off any silicon. Inventing one would put invented
//! numbers into the guest's OCA journal, which is the exact class of lie this project
//! refuses.

use kf_arch::ids::EngineKind;

use crate::DriverVersion;
use crate::generated::matrix::RPC_RC_TRIGGERED_V;
use crate::generated::rpc::{NV2080_ENGINE_TYPE_COPY0, NV2080_ENGINE_TYPE_GRAPHICS};
use crate::matrix::{LayoutError, Resolved};

/// `RC_NOTIFIER_SCOPE_CHANNEL` — notify the faulting channel only.
///
/// ★ **Hand-written, and these two are the only numbers in this module that are.** The
/// values live in an `enum`, not a `#define` (`ogkm-580:
/// src/nvidia/generated/g_kernel_rc_nvoc.h:75-76`, `RC_NOTIFIER_SCOPE_CHANNEL = 0`,
/// `RC_NOTIFIER_SCOPE_TSG` next), and the generator scans `#define`s. That is the same
/// reason [`crate::transcribed`] exists, and the same fix applies: teaching the parser
/// enums deletes both constants.
pub const RC_NOTIFIER_SCOPE_CHANNEL: u32 = 0;

/// `RC_NOTIFIER_SCOPE_TSG` — notify every channel in the faulting channel's TSG.
///
/// ★★ **This is what the driver's own MMU-fault handler passes**, and it is why the
/// emitter defaults to it rather than to the narrower [`RC_NOTIFIER_SCOPE_CHANNEL`]:
/// `kgmmuServiceMmuFault_GV100` sets the notifier with
/// `krcErrorSetNotifier(…, ROBUST_CHANNEL_FIFO_ERROR_MMU_ERR_FLT, rmEngineType,
/// RC_NOTIFIER_SCOPE_TSG)` (`ogkm-580:
/// src/nvidia/src/kernel/gpu/mmu/arch/volta/kern_gmmu_gv100.c:2127-2131`).
///
/// The reason it is the right scope and not merely the copied one: a TSG is a *timeslice
/// group*, and the hardware's own non-replayable behaviour is "fault and switch" — the
/// faulting context is switched out as a unit. A TSG belongs to one application's context,
/// so widening from channel to TSG does not reach another application; narrowing it would
/// leave sibling channels of a dead context believing they are still runnable.
///
/// ⚠ The receiver's TSG walk is itself conditional — it falls back to a one-channel list
/// unless subcontexts are supported and the GPU is not a vGPU host
/// (`ogkm-580: src/nvidia/src/kernel/gpu/rc/kernel_rc_notification.c:266-289`) — so this
/// value is a *request*, not a guarantee, and the caller must not reason from it.
pub const RC_NOTIFIER_SCOPE_TSG: u32 = 1;

/// The physical function's `gfid`. Zero is the PF, and `IS_GFID_PF(0)` is what makes the
/// receiver look the channel up at all (`ogkm-580: kernel_gsp.c:585-593`) — a non-zero
/// gfid is an SR-IOV virtual function, which this device is not.
pub const GFID_PF: u32 = 0;

/// Which `nv2080EngineType` an engine routes an RC event to — or **no answer**.
///
/// ★★ `None` is the load-bearing variant, and it exists because of what the receiver
/// does with a wrong one. `_kgspRpcRCTriggered` converts the field with
/// `gpuGetRmEngineType` and then calls `kfifoGetChidMgrFromType(…, rmEngineType,
/// &pChidMgr)`, **returning early on any failure** (`ogkm-580: kernel_gsp.c:578-583`).
/// A wrong engine therefore produces a message that is parsed, rejected and dropped:
/// the guest is not told, and *we* have recorded a delivery that never happened. That is
/// strictly worse than not sending — a silent success on the emitter's side.
///
/// So the mapping is total in the type and partial in fact:
///
/// - a GR context (compute or graphics) is [`NV2080_ENGINE_TYPE_GRAPHICS`], exactly;
/// - a **copy engine** has no answer here. `NV2080_ENGINE_TYPE_COPY0` is the base of a
///   range (`…COPY0` = 9, one id per instance) and nothing in this port carries a CE
///   *instance*: `kf_arch::ids::EngineKind::Ce` is a routing tag with no index
///   behind it. Adding the base and hoping is a guess about which engine faulted, in a
///   field whose whole purpose is attribution.
/// - the video engines and [`EngineKind::Other`] are the same case for the same reason.
///
/// The consequence is stated plainly rather than hidden: **a CE-attributed fault is not
/// emitted today**, and the caller must escalate it as an operator-visible refusal
/// instead of pretending. That is a gap with a name, which is the shape a gap is allowed
/// to have here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineRoute(u32);

impl EngineRoute {
    /// The `nv2080EngineType` this route names.
    #[must_use]
    pub fn code(self) -> u32 {
        self.0
    }

    /// ★ P5c: the route for a channel whose `nv2080EngineType` the guest ITSELF declared at
    /// allocation (`NV_CHANNEL_ALLOC_PARAMS.engineType`, resolved through its group for
    /// `ENGINE_TYPE_NULL`) — the exact engine and instance the receiver's `gpuGetRmEngineType`
    /// maps back. This is the instance [`EngineRoute::for_engine`] lacks for a copy engine: it
    /// is the guest's own statement, not a guess. `None` for `NV2080_ENGINE_TYPE_NULL` (0).
    #[must_use]
    pub fn declared(nv2080_engine_type: u32) -> Option<Self> {
        (nv2080_engine_type != 0).then_some(EngineRoute(nv2080_engine_type))
    }

    /// The route for `kind`, or `None` when no honest code exists (see the type docs).
    #[must_use]
    pub fn for_engine(kind: EngineKind) -> Option<Self> {
        match kind {
            EngineKind::GrCompute | EngineKind::GrGraphics => {
                Some(EngineRoute(NV2080_ENGINE_TYPE_GRAPHICS))
            }
            // Named, not defaulted: the copy-engine range STARTS here and the instance
            // is what we do not have. Kept as a reachable citation so a future stage
            // that learns the instance edits one arm.
            EngineKind::Ce => {
                let _base = NV2080_ENGINE_TYPE_COPY0;
                None
            }
            EngineKind::NvEnc | EngineKind::NvDec | EngineKind::Other => None,
        }
    }
}

/// One `RC_TRIGGERED` event, in field terms.
///
/// Every field is either a number the caller already held when it refused (the channel,
/// the address) or a constant from this crate. There is deliberately no `Default`: a
/// zeroed RC event names channel 0 on engine `NV2080_ENGINE_TYPE_NULL` with exception
/// type 0, which is a well-formed message about the wrong thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RcTriggered {
    /// `nv2080EngineType` — from [`EngineRoute`].
    pub engine: EngineRoute,
    /// `chid` — the faulting channel's id in the guest's own runlist.
    pub chid: u32,
    /// `exceptType` — a `ROBUST_CHANNEL_*` code; the number a kernel log prints as `Xid`.
    pub except_type: u32,
    /// `scope` — [`RC_NOTIFIER_SCOPE_CHANNEL`].
    pub scope: u32,
    /// `mmuFaultAddrLo`/`Hi`, as one address.
    pub mmu_fault_addr: u64,
    /// `mmuFaultType` — an `NV_PFAULT_FAULT_TYPE_*` code. **Axis B**: supplied by the
    /// chip's [`kf_arch::fault::MmuFaultCodes`], never named here.
    pub mmu_fault_type: u32,
}

/// `RC_CHANNEL_INFO_TYPE_CHANNEL_INFO`：`rcChannelInfoType` のこの値で、受け手は `chid` から
/// channel を引く（`ogkm-615.78.08: kernel_gsp.c:746-752`）。列挙の最初の項で 0
/// （`inc/kernel/gpu/rc/rc_channel_info.h:29-33`）。もう一方の `_INSTBLK` は instance block の
/// 番地で引く形で、kf3 は番地を持たないので使わない。
pub const RC_CHANNEL_INFO_TYPE_CHANNEL_INFO: u32 = 0;

impl RcTriggered {
    /// ゲストの版 `version` で測った `rpc_rc_triggered_v` の形（`[matrix]` の
    /// `RPC_RC_TRIGGERED_V`）に、欄の名前で書く。journal は空なので、長さは `sizeof` そのもの。
    ///
    /// 形は版ごとに違う：48 バイト（565.57.01〜610.57.04）、64（615.x、`rcChannelInfoType` と
    /// instance block の三つの欄が入り、`rcJournalBufferSize` が +44 から +60 へ動く）、68（620）。
    /// 一つの形を全部の版に送ると、受け手は自分の版の位置で `rcJournalBufferSize` を読み、
    /// 送った本体の外の値で journal の写しを回す（`kernel_gsp.c:785`）。
    ///
    /// 書く値が 0 でない欄がその版に無ければ、名前を付けて断る（`gfid`、`mmuFault*` は古い版に
    /// 無い）。値が 0 の欄は、無ければ書かない。
    ///
    /// # Errors
    /// 測っていない版、struct の無い版、値を持つ欄の無い版は [`LayoutError`]。
    pub fn encode(&self, version: DriverVersion) -> Result<Vec<u8>, LayoutError> {
        let lay = Resolved::of(&RPC_RC_TRIGGERED_V, version)?;
        let mut out = vec![0u8; lay.size()];
        let fields: [(&'static str, u32); 9] = [
            ("nv2080EngineType", self.engine.code()),
            ("chid", self.chid),
            ("gfid", GFID_PF),
            ("exceptType", self.except_type),
            ("scope", self.scope),
            ("mmuFaultAddrLo", self.mmu_fault_addr as u32),
            ("mmuFaultAddrHi", (self.mmu_fault_addr >> 32) as u32),
            ("mmuFaultType", self.mmu_fault_type),
            ("rcChannelInfoType", RC_CHANNEL_INFO_TYPE_CHANNEL_INFO),
        ];
        for (path, value) in fields {
            let at = if value == 0 {
                match lay.maybe(path) {
                    Some(f) => f,
                    None => continue,
                }
            } else {
                lay.need(path)?
            };
            let r = at
                .range()
                .filter(|r| r.len() == 4 && r.end <= out.len())
                .ok_or(LayoutError::Missing(crate::matrix::MissingField {
                    strukt: lay.strukt,
                    path,
                    version,
                }))?;
            out[r].copy_from_slice(&value.to_le_bytes());
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> DriverVersion {
        DriverVersion::parse(s).expect("a version")
    }

    fn ev() -> RcTriggered {
        RcTriggered {
            engine: EngineRoute::for_engine(EngineKind::GrCompute).expect("GR routes"),
            chid: 0x1234_5678,
            except_type: 31,
            scope: RC_NOTIFIER_SCOPE_CHANNEL,
            mmu_fault_addr: 0xdead_beef_cafe_0000,
            mmu_fault_type: 2,
        }
    }

    /// 欄は版ごとに測った位置へ入り、それ以外の所は 0 のまま。
    #[test]
    fn fields_land_where_the_guest_version_measures_them() {
        for (ver, size, journal_size_at) in
            [("610.57.04", 48, 44), ("615.78.08", 64, 60), ("580.159.04", 48, 44)]
        {
            let b = ev().encode(v(ver)).expect("measured");
            assert_eq!(b.len(), size, "{ver}: sizeof(rpc_rc_triggered_v)");
            let lay = Resolved::of(&RPC_RC_TRIGGERED_V, v(ver)).expect("layout");
            let rd = |p: &str| {
                let o = lay.maybe(p).expect(p).off();
                u32::from_le_bytes(b[o..o + 4].try_into().expect("4 bytes"))
            };
            assert_eq!(rd("nv2080EngineType"), NV2080_ENGINE_TYPE_GRAPHICS);
            assert_eq!(rd("chid"), 0x1234_5678);
            assert_eq!(rd("exceptType"), 31);
            assert_eq!(rd("mmuFaultAddrLo"), 0xcafe_0000);
            assert_eq!(rd("mmuFaultAddrHi"), 0xdead_beef);
            assert_eq!(rd("mmuFaultType"), 2);
            assert_eq!(
                lay.maybe("rcJournalBufferSize").expect("size").off(),
                journal_size_at,
                "{ver}"
            );
            assert_eq!(rd("rcJournalBufferSize"), 0, "{ver}: 空の journal");
        }
        let b = ev().encode(v("615.78.08")).expect("615");
        assert_eq!(&b[44..48], &[0; 4], "615 の rcChannelInfoType は CHANNEL_INFO");
    }

    /// 値を持つ欄がその版に無ければ断る（545 には mmuFault の欄が無い）。値が 0 なら書かない。
    #[test]
    fn a_stated_value_without_a_field_is_refused_by_name() {
        let old = v("545.23.08");
        assert!(matches!(
            ev().encode(old),
            Err(LayoutError::Missing(m)) if m.path == "mmuFaultAddrLo"
        ));
        let quiet = RcTriggered {
            mmu_fault_addr: 0,
            mmu_fault_type: 0,
            ..ev()
        };
        let b = quiet.encode(old).expect("545 without a fault address");
        assert_eq!(b.len(), 20);
    }

    /// ★ The engine map is partial, and the partiality is asserted rather than assumed.
    #[test]
    fn only_gr_has_an_honest_engine_route() {
        assert!(EngineRoute::for_engine(EngineKind::GrCompute).is_some());
        assert!(EngineRoute::for_engine(EngineKind::GrGraphics).is_some());
        for k in [
            EngineKind::Ce,
            EngineKind::NvEnc,
            EngineKind::NvDec,
            EngineKind::Other,
        ] {
            assert_eq!(
                EngineRoute::for_engine(k),
                None,
                "{k:?} has no instance behind it; a guessed engine is a dropped message"
            );
        }
    }
}
