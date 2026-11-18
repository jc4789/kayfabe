//! Axis A, assembled: build a [`GspAbi`] for one guest driver version.
//!
//! # ★★ This existed only in the test harness, and that was the finding
//!
//! `kf_gsp::GspFsm::new` takes a [`GspAbi`] — a bundle of the `msgq` constants, the
//! element layout, the RPC envelope and the init-args offsets. Every one of those is
//! already version-keyed data in `kayfabe-abi`. But the code that *assembled* them into a
//! `GspAbi` lived in `tests/src/gspworld.rs`, i.e. nothing that ships could construct the
//! value the FSM needs. Stage Q4 needs one, so the assembly moved here and the harness
//! delegates — which means the ~3 000 lines of existing GSP conformance tests now drive
//! **this** function, rather than a second assembly that could drift from it.
//!
//! # ★ What is genuinely a constant here, and what is not
//!
//! Two things are stated inline rather than read from a table, and both are marked. The
//! `msgq` library constants are compile-time in the driver at both vendored tags and their
//! citation is on the field. `RPC_HEADER_VERSION` likewise. Everything else — the element
//! layout, `queueElementSizeMax`, the init-args shape — comes from
//! [`kf_abi::versions::table_for`], which refuses below its floor rather than
//! nearest-neighbouring.

use kf_abi::DriverVersion;
use kf_abi::generated::matrix;
use kf_abi::generated::rpc as rpcids;
use kf_gsp::{FunctionCodes, GspAbi, GspFault};

/// The RPC function ids, **from the generated table** rather than transcribed.
///
/// ★ Every one of these is `NV_VGPU_MSG_FUNCTION_*` / `NV_VGPU_MSG_EVENT_*` as the
/// generator lifted it out of `ogkm`'s `rpc_global_enums.h` X-macro. Writing them out by
/// hand — which is what the test harness did — puts a second copy of an NVIDIA constant
/// outside the Axis-A quarantine, which decision #2 exists to prevent.
pub const FUNCTIONS: FunctionCodes = FunctionCodes {
    set_guest_system_info: rpcids::NV_VGPU_MSG_FUNCTION_SET_GUEST_SYSTEM_INFO,
    set_guest_system_info_ext: rpcids::NV_VGPU_MSG_FUNCTION_SET_GUEST_SYSTEM_INFO_EXT,
    free: rpcids::NV_VGPU_MSG_FUNCTION_FREE,
    dup_object: rpcids::NV_VGPU_MSG_FUNCTION_DUP_OBJECT,
    unloading_guest_driver: rpcids::NV_VGPU_MSG_FUNCTION_UNLOADING_GUEST_DRIVER,
    get_gsp_static_info: rpcids::NV_VGPU_MSG_FUNCTION_GET_GSP_STATIC_INFO,
    init_gsp_trace_crash_buffer: rpcids::NV_VGPU_MSG_FUNCTION_INIT_GSP_TRACE_CRASH_BUFFER,
    continuation_record: rpcids::NV_VGPU_MSG_FUNCTION_CONTINUATION_RECORD,
    gsp_set_system_info: rpcids::NV_VGPU_MSG_FUNCTION_GSP_SET_SYSTEM_INFO,
    set_registry: rpcids::NV_VGPU_MSG_FUNCTION_SET_REGISTRY,
    ecc_notifier_write_ack: rpcids::NV_VGPU_MSG_FUNCTION_ECC_NOTIFIER_WRITE_ACK,
    update_bar_pde: rpcids::NV_VGPU_MSG_FUNCTION_UPDATE_BAR_PDE,
    gsp_rm_control: rpcids::NV_VGPU_MSG_FUNCTION_GSP_RM_CONTROL,
    gsp_rm_alloc: rpcids::NV_VGPU_MSG_FUNCTION_GSP_RM_ALLOC,
    gsp_init_done: rpcids::NV_VGPU_MSG_EVENT_GSP_INIT_DONE,
    post_event: rpcids::NV_VGPU_MSG_EVENT_POST_EVENT,
    rc_triggered: rpcids::NV_VGPU_MSG_EVENT_RC_TRIGGERED,
    // ★ The ≤575.64.05 page-directory carriers (`V3_DRIVER_MATRIX.md` §6, the 575 `cuInit`
    // wall). The 580 generator never emitted them (no 580 guest sends them), so they are read
    // from the DRIVER MATRIX — measured 54 / 79 at all 29 tags, a build failure if a sweep
    // ever disagrees.
    set_page_directory: matrix::RPC_FUNCTIONS_NV_VGPU_MSG_FUNCTION_SET_PAGE_DIRECTORY
        .everywhere_u32(),
    unset_page_directory: matrix::RPC_FUNCTIONS_NV_VGPU_MSG_FUNCTION_UNSET_PAGE_DIRECTORY
        .everywhere_u32(),
};

/// Assemble the whole Axis-A bundle for a guest driver version.
///
/// # Errors
///
/// [`kf_abi::wire::AbiError::NoTableForVersion`] below the supported floor, or
/// whatever [`GspAbi::assemble`] refuses for a table row that does not describe a real
/// element. Both arrive as a [`GspFault`], which already has a `From` for each — the GSP
/// crate's own fault type is the vocabulary the only consumer speaks.
/// ★ There is no nearest-neighbour fallback: answering a driver with another version's
/// element layout is a wire disagreement that surfaces as a checksum failure inside the
/// guest, with nothing on this side saying why.
pub fn gsp_abi_for(version: DriverVersion) -> Result<GspAbi, GspFault> {
    GspAbi::assemble(kf_abi::versions::table_for(version)?, FUNCTIONS)
}
