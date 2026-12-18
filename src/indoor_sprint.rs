//! Conflict-free GTA VI (`1.0.2.1`) Sprint Indoors override.
//!
//! GTA VI forces walk-only locomotion inside safehouses, hotels, and interiors via:
//! - `CPlayerRestrictionCache` (`*(usize*)(PED_COMPONENT_51 + 0x1080)`), 96-bit bitmask at
//!   `+0x18`, `+0x1C`, `+0x20` queried by `IsSprintBlocked` (`0x009F_5140`).
//! - `ApplyMotionRestrictions` (`0x009F_4FA1`), which mirrors indoor locomotion restriction bits
//!   from `[cache + 0x1C]` into `CPedMotionData + 0x16C` (`0x0001_0CE0`) and activates scripted
//!   walk speed caps at `CPedMotionData + 0x1628` (`< 3.0 m/s`).
//! - The interior-location path, independent of that record: where the ped's location is an
//!   interior (`IsLocationInInterior`, `0x04D9_D7A0`), the intention update's "may sprint"
//!   (`0x040D_F9E0`), the ped-level "may sprint" (`0x00BC_2050`) and the ped movement mode
//!   (`0x00C9_7180`) refuse sprint, and jump / mantle stay off unless the interior grants the
//!   free-movement bits (`intent + 0x441`, set by `0x009F_4E30` from `0x009F_5600`). The Pegassi
//!   Towers Residence (lobby and penthouse) uses this path with an all-clear record, so clearing the
//!   record alone never reached it. The four calls are redirected for the local player only.
//!
//! **Multi-mod coexistence:**
//! - Installs the `CallSite` redirect at `0x009F_4FA1` ONLY if the stock 5-byte call is present.
//!   If another mod (such as Open All Doors) has already hooked `0x009F_4FA1`, we leave its hook
//!   untouched (`AlreadyPatched`) and rely on our 30 ms direct upkeep on `CPlayerRestrictionCache`,
//!   `CPedMotionData + 0x16C/+0x1628`, and `INPUT_SPRINT`.
//! - Never modifies weapon-restriction bits, so other mods controlling indoor weapons are unaffected.
//! - The interior gates are separate `call` sites: each is installed only if stock, never the shared
//!   functions they call, and they are removed while Sprint Indoors is off.
//! - Cleanly restores our own 5-byte call sites (if we installed them) on `on_unload`.

use core::ffi::c_void;
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use viper::controls;
use viper::{Game, Ped};
use viper_rt::hooks::{self, CallSite, HookStatus};
use viper_rt::link::game_addr;

/// `PedComponent51* (u32 ecs_id)` — player component holding `CPlayerRestrictionCache*` at `+0x1080`.
const RVA_PED_COMP_51: u32 = 0x04DA_6540;
const PROLOGUE_PED_COMP_51: [u8; 4] = [0x89, 0xC8, 0x25, 0x00];

/// `CPedMotionData* (u32 ecs_id)` — ped locomotion component holding restriction flags at `+0x16C`.
const RVA_PED_MOTION: u32 = 0x04D9_F7C0;
const PROLOGUE_PED_MOTION: [u8; 4] = [0x89, 0xC8, 0x25, 0x00];

/// Engine's runtime 96-bit sprint-block bitmask read by `IsSprintBlocked` (`0x009F_5194`).
const RVA_GLOBAL_SPRINT_MASK: u32 = 0x099A_A0D4;

/// Verified direct `call rel32` site inside `ApplyMotionRestrictions` calling `IsSprintBlocked`.
const CALL_APPLY_MOTION_IS_SPRINT_BLOCKED: u32 = 0x009F_4FA1;
const RVA_IS_SPRINT_BLOCKED: u32 = 0x009F_5140;
const ORIG_CALL_IS_SPRINT_BLOCKED: [u8; 5] = [0xE8, 0x9A, 0x01, 0x00, 0x00];

const PED_ECS_ID_OFF: usize = 0x9C;
const MOTION_CTX_PED_OFF: usize = 0x450;
const COMP51_RESTRICTION_CACHE_OFF: usize = 0x1080;
const CACHE_FLAGS_W0_OFF: usize = 0x18;
const CACHE_FLAGS_W1_OFF: usize = 0x1C;
const CACHE_FLAGS_W2_OFF: usize = 0x20;
const MOTION_RESTRICT_FLAGS_OFF: usize = 0x16C;
const MOTION_SCRIPT_CAP_ACTIVE_OFF: usize = 0x1628;
const MOTION_SCRIPT_CAP_VALUE_OFF: usize = 0x162C;

/// Verified baseline 96-bit mask of indoor sprint / walk-cap bits in `CPlayerRestrictionCache`.
pub const SPRINT_RESTRICT_MASK_BASE: [u32; 3] = [0x0000_0000, 0x0021_186E, 0x0020_0080];

/// Indoor locomotion-cap bits mirrored into `CPedMotionData + 0x16C` (`0x009F_4FB9`).
pub const MOTION_LOCO_CAP_MASK: u32 = 0x0001_0CE0;

static SPRINT_INDOORS_ON: AtomicBool = AtomicBool::new(false);
static LOCAL_PLAYER_ECS_ID: AtomicU32 = AtomicU32::new(0);
static HOOK_OWNED: AtomicBool = AtomicBool::new(false);
static BYPASS_HITS: AtomicU32 = AtomicU32::new(0);
static mut PATCHED_CALL_BYTES: [u8; 5] = [0; 5];

/// The game's local player ped pointer (`g_LocalPlayerPed`), read live by the interior hooks.
const RVA_LOCAL_PLAYER_PED: u32 = 0x0AB5_6E38;
const PED_LOCATION_OFF: usize = 0xA0;

/// `IsLocationInInterior(location, location >> 16)`: true when a ped stands in an interior (the
/// Pegassi Towers lobby and penthouse among them).
const RVA_IS_INTERIOR_LOCATION: u32 = 0x04D9_D7A0;
/// `InteriorAllowsFreeMovement(intent)`: when true for the ped's interior, the per-frame update
/// `0x009F_4E30` sets the intention bits `+0x441` bit 0 (jump allowed) and bit 1 (mantle allowed).
const RVA_INTERIOR_FREE_MOVEMENT: u32 = 0x009F_5600;
const INTENT_PED_OFF: usize = 0x450;

/// Interior gates: each is a direct `call` whose answer refuses sprint, jump or mantle indoors.
/// Only these call sites are redirected (never the shared functions), so every other system that
/// asks "is this an interior?" keeps the game's answer, and no byte another mod patches is touched.
struct Gate {
    call_rva: u32,
    original_rva: u32,
    replacement: *const c_void,
}
const GATE_COUNT: usize = 4;
static GATE_OWNED: [AtomicBool; GATE_COUNT] =
    [AtomicBool::new(false), AtomicBool::new(false), AtomicBool::new(false), AtomicBool::new(false)];
static mut GATE_PATCHED: [[u8; 5]; GATE_COUNT] = [[0; 5]; GATE_COUNT];
static GATE_HITS: AtomicU32 = AtomicU32::new(0);

fn gates() -> [Gate; GATE_COUNT] {
    [
        // "may sprint" in the intention update (0x040D_F9E0): refuses inside an interior.
        Gate { call_rva: 0x040D_FA59, original_rva: RVA_IS_INTERIOR_LOCATION, replacement: interior_gate as *const c_void },
        // ped-level "may sprint" (0x00BC_2050): refuses inside an interior.
        Gate { call_rva: 0x00BC_208F, original_rva: RVA_IS_INTERIOR_LOCATION, replacement: interior_gate as *const c_void },
        // ped movement mode (0x00C9_7180): forces the indoor walk mode inside an interior.
        Gate { call_rva: 0x00C9_7204, original_rva: RVA_IS_INTERIOR_LOCATION, replacement: interior_gate as *const c_void },
        // jump / mantle permission bits (0x009F_4E30 -> 0x009F_5600).
        Gate { call_rva: 0x009F_4F12, original_rva: RVA_INTERIOR_FREE_MOVEMENT, replacement: interior_free_movement as *const c_void },
    ]
}

#[inline]
unsafe fn local_player_ped() -> usize {
    let slot = game_addr(RVA_LOCAL_PLAYER_PED);
    if slot < 0x10000 {
        return 0;
    }
    rd::<usize>(slot)
}

/// Replacement for the interior test at the sprint gates: "not an interior" for the local player's
/// own location while Sprint Indoors is on, the game's answer for everything else.
unsafe extern "C" fn interior_gate(location: u32, high: u32) -> u8 {
    let orig: unsafe extern "C" fn(u32, u32) -> u8 =
        core::mem::transmute(game_addr(RVA_IS_INTERIOR_LOCATION));
    let r = orig(location, high);
    if r != 0 && SPRINT_INDOORS_ON.load(Ordering::Relaxed) {
        let ped = local_player_ped();
        if ped >= 0x10000 && rd::<u32>(ped + PED_LOCATION_OFF) == location {
            GATE_HITS.fetch_add(1, Ordering::Relaxed);
            return 0;
        }
    }
    r
}

/// Replacement for `InteriorAllowsFreeMovement` in the jump/mantle bit update: true for the local
/// player while Sprint Indoors is on. The game then sets and clears the bits itself (set while
/// the player is in an interior, cleared when they leave it).
unsafe extern "C" fn interior_free_movement(intent: usize) -> u8 {
    let orig: unsafe extern "C" fn(usize) -> u8 =
        core::mem::transmute(game_addr(RVA_INTERIOR_FREE_MOVEMENT));
    if SPRINT_INDOORS_ON.load(Ordering::Relaxed) && intent >= 0x10000 {
        let ped = local_player_ped();
        if ped >= 0x10000 && rd::<usize>(intent + INTENT_PED_OFF) == ped {
            GATE_HITS.fetch_add(1, Ordering::Relaxed);
            return 1;
        }
    }
    orig(intent)
}

/// Installs each interior gate on its own; a site another mod already took is left alone.
/// Returns (installed, already taken by another mod).
fn install_gates(base: usize, size: usize) -> (u8, u8) {
    let (mut installed, mut taken) = (0u8, 0u8);
    for (i, g) in gates().iter().enumerate() {
        if GATE_OWNED[i].load(Ordering::Acquire) {
            installed += 1;
            continue;
        }
        let call = [CallSite { call_rva: g.call_rva, original_rva: g.original_rva, replacement: g.replacement }];
        match unsafe { hooks::redirect_with_tail_jumps(base, size, &call, &[]) } {
            Ok(HookStatus::Installed) => {
                unsafe { GATE_PATCHED[i] = rd(base + g.call_rva as usize) };
                GATE_OWNED[i].store(true, Ordering::Release);
                installed += 1;
            }
            Ok(HookStatus::AlreadyPatched) | Err(_) => taken += 1,
        }
    }
    (installed, taken)
}

/// Puts back the stock `call` at every gate this mod installed.
fn restore_gates(base: usize, size: usize) {
    for (i, g) in gates().iter().enumerate() {
        if !GATE_OWNED[i].swap(false, Ordering::AcqRel) {
            continue;
        }
        let from = base + g.call_rva as usize;
        let rel = (base + g.original_rva as usize).wrapping_sub(from + 5) as u32;
        let r = rel.to_le_bytes();
        let stock = [0xE8, r[0], r[1], r[2], r[3]];
        unsafe {
            let patched = GATE_PATCHED[i];
            let _ = hooks::patch_bytes(base, size, g.call_rva, &stock, &patched, false);
        }
    }
}

/// Cumulative count of interior-gate answers changed for the local player.
pub fn gate_hit_count() -> u32 {
    GATE_HITS.load(Ordering::Relaxed)
}

/// Tracks live indoor sprint override status.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IndoorSprintState {
    pub sig_ok: bool,
    pub hook_owned: bool,
    pub hook_shared_with_other_mod: bool,
    pub actively_lifting: bool,
    pub ticks_lifted: u32,
    /// Interior gates installed by this mod / left to another mod that took the site first.
    pub gates_installed: u8,
    pub gates_taken: u8,
}

#[inline]
unsafe fn rd<T: Copy>(addr: usize) -> T {
    ptr::read_unaligned(addr as *const T)
}

#[inline]
unsafe fn wr<T>(addr: usize, val: T) {
    ptr::write_unaligned(addr as *mut T, val);
}

#[inline]
fn prologue_matches(rva: u32, expected: [u8; 4]) -> bool {
    let addr = game_addr(rva);
    if addr == 0 {
        return false;
    }
    let got: [u8; 4] = unsafe { rd(addr) };
    got == expected
}

/// Verifies the GTA VI `1.0.2.1` prologues needed for indoor sprint lifting.
pub fn verify_signatures() -> bool {
    prologue_matches(RVA_PED_COMP_51, PROLOGUE_PED_COMP_51)
        && prologue_matches(RVA_PED_MOTION, PROLOGUE_PED_MOTION)
}

/// Combines the engine's runtime sprint-block mask with the verified baseline locomotion mask,
/// ignoring all-ones words if the engine global has not initialized yet.
#[inline]
pub const fn effective_sprint_mask(engine_global: [u32; 3]) -> [u32; 3] {
    let w0 = if engine_global[0] == u32::MAX {
        SPRINT_RESTRICT_MASK_BASE[0]
    } else {
        engine_global[0] | SPRINT_RESTRICT_MASK_BASE[0]
    };
    let w1 = if engine_global[1] == u32::MAX {
        SPRINT_RESTRICT_MASK_BASE[1]
    } else {
        engine_global[1] | SPRINT_RESTRICT_MASK_BASE[1]
    };
    let w2 = if engine_global[2] == u32::MAX {
        SPRINT_RESTRICT_MASK_BASE[2]
    } else {
        engine_global[2] | SPRINT_RESTRICT_MASK_BASE[2]
    };
    [w0, w1, w2]
}

/// Clears only sprint/walk-cap bits from a 96-bit `CPlayerRestrictionCache` mask, preserving all
/// weapon and unrelated zone flags intact.
#[inline]
pub const fn clear_sprint_cache_bits(cur: [u32; 3], mask: [u32; 3]) -> ([u32; 3], bool) {
    let next = [cur[0] & !mask[0], cur[1] & !mask[1], cur[2] & !mask[2]];
    let changed = next[0] != cur[0] || next[1] != cur[1] || next[2] != cur[2];
    (next, changed)
}

/// Clears only indoor locomotion-cap bits in `CPedMotionData + 0x16C`, preserving outdoor flags.
#[inline]
pub const fn clear_motion_cap_bits(cur_mot16c: u32) -> (u32, bool) {
    let cleared = (cur_mot16c & MOTION_LOCO_CAP_MASK) != 0;
    (cur_mot16c & !MOTION_LOCO_CAP_MASK, cleared)
}

/// Hook for `IsSprintBlocked` (`0x009F_5140`) at call site `0x009F_4FA1`.
unsafe extern "C" fn hooked_is_sprint_blocked(ctx: usize) -> u8 {
    let orig: unsafe extern "C" fn(usize) -> u8 =
        core::mem::transmute(game_addr(RVA_IS_SPRINT_BLOCKED));

    if SPRINT_INDOORS_ON.load(Ordering::Relaxed) && ctx >= 0x10000 {
        let local_id = LOCAL_PLAYER_ECS_ID.load(Ordering::Relaxed);
        if local_id != 0 {
            let ped = rd::<usize>(ctx + MOTION_CTX_PED_OFF);
            if ped >= 0x10000 && rd::<u32>(ped + PED_ECS_ID_OFF) == local_id {
                let get_mot: extern "C" fn(u32) -> usize =
                    core::mem::transmute(game_addr(RVA_PED_MOTION));
                let mot = get_mot(local_id);
                if mot >= 0x10000 {
                    let cur_16c = rd::<u32>(mot + MOTION_RESTRICT_FLAGS_OFF);
                    let (next_16c, _) = clear_motion_cap_bits(cur_16c);
                    if next_16c != cur_16c {
                        wr(mot + MOTION_RESTRICT_FLAGS_OFF, next_16c);
                    }
                }
                BYPASS_HITS.fetch_add(1, Ordering::Relaxed);
                return 0;
            }
        }
    }

    orig(ctx)
}

/// Installs the `IsSprintBlocked` call-site hook if stock bytes are present, or coexists cleanly
/// with another mod that already hooked `0x009F_4FA1`.
pub fn init(st: &mut IndoorSprintState, enabled: bool) {
    SPRINT_INDOORS_ON.store(enabled, Ordering::Release);
    st.sig_ok = verify_signatures();
    if !st.sig_ok {
        return;
    }
    let base = hooks::game_base();
    let size = hooks::game_size();
    if base == 0 {
        return;
    }
    if enabled {
        let (installed, taken) = install_gates(base, size);
        st.gates_installed = installed;
        st.gates_taken = taken;
    }
    if HOOK_OWNED.load(Ordering::Acquire) {
        st.hook_owned = true;
        return;
    }
    let calls = [CallSite {
        call_rva: CALL_APPLY_MOTION_IS_SPRINT_BLOCKED,
        original_rva: RVA_IS_SPRINT_BLOCKED,
        replacement: hooked_is_sprint_blocked as *const c_void,
    }];
    match unsafe { hooks::redirect_with_tail_jumps(base, size, &calls, &[]) } {
        Ok(HookStatus::Installed) => {
            unsafe {
                PATCHED_CALL_BYTES = rd(base + CALL_APPLY_MOTION_IS_SPRINT_BLOCKED as usize);
            }
            HOOK_OWNED.store(true, Ordering::Release);
            st.hook_owned = true;
            st.hook_shared_with_other_mod = false;
        }
        Ok(HookStatus::AlreadyPatched) => {
            // Another mod (e.g., Open All Doors) owns 0x009F_4FA1; coexist via direct upkeep.
            st.hook_owned = false;
            st.hook_shared_with_other_mod = true;
        }
        Err(_) => {
            st.hook_owned = false;
            st.hook_shared_with_other_mod = false;
        }
    }
}

/// Updates the lock-free toggle immediately.
/// The interior gates are installed only while Sprint Indoors is on: off, the game's own bytes are
/// back, so another mod patching the same interior checks sees the stock code.
pub fn set_enabled(enabled: bool, st: &mut IndoorSprintState) {
    SPRINT_INDOORS_ON.store(enabled, Ordering::Release);
    let base = hooks::game_base();
    if enabled {
        if st.sig_ok && base != 0 {
            let (installed, taken) = install_gates(base, hooks::game_size());
            st.gates_installed = installed;
            st.gates_taken = taken;
        }
    } else {
        st.actively_lifting = false;
        if base != 0 {
            restore_gates(base, hooks::game_size());
        }
        st.gates_installed = 0;
        st.gates_taken = 0;
    }
}

/// Disables the gate and restores stock bytes at `0x009F_4FA1` ONLY if this mod installed them.
pub fn shutdown(st: &mut IndoorSprintState) {
    SPRINT_INDOORS_ON.store(false, Ordering::Release);
    LOCAL_PLAYER_ECS_ID.store(0, Ordering::Release);
    st.actively_lifting = false;

    {
        let base = hooks::game_base();
        if base != 0 {
            restore_gates(base, hooks::game_size());
        }
    }
    if HOOK_OWNED.swap(false, Ordering::AcqRel) {
        let base = hooks::game_base();
        let size = hooks::game_size();
        if base != 0 {
            unsafe {
                let expected = PATCHED_CALL_BYTES;
                let _ = hooks::patch_bytes(
                    base,
                    size,
                    CALL_APPLY_MOTION_IS_SPRINT_BLOCKED,
                    &ORIG_CALL_IS_SPRINT_BLOCKED,
                    &expected,
                    false,
                );
            }
        }
    }
    st.hook_owned = false;
}

/// Cumulative count of `IsSprintBlocked` hook bypasses.
pub fn hook_bypass_count() -> u32 {
    BYPASS_HITS.load(Ordering::Relaxed)
}

unsafe fn get_ped_ecs_id(ped: &Ped<'_>) -> Option<u32> {
    let addr = ped.entity().address();
    if addr < 0x10000 {
        return None;
    }
    Some(rd::<u32>(addr + PED_ECS_ID_OFF))
}

unsafe fn read_engine_sprint_mask() -> [u32; 3] {
    let addr = game_addr(RVA_GLOBAL_SPRINT_MASK);
    if addr < 0x10000 {
        return SPRINT_RESTRICT_MASK_BASE;
    }
    effective_sprint_mask([rd::<u32>(addr), rd::<u32>(addr + 4), rd::<u32>(addr + 8)])
}

/// Runs lightweight direct sprint-restriction upkeep on the local player (every 30 ms).
pub fn tick(g: &Game<'_>, ped: &Ped<'_>, in_interior: bool, enabled: bool, st: &mut IndoorSprintState) {
    SPRINT_INDOORS_ON.store(enabled, Ordering::Relaxed);
    if !enabled || !st.sig_ok {
        st.actively_lifting = false;
        return;
    }

    let Some(ecs_id) = (unsafe { get_ped_ecs_id(ped) }) else {
        return;
    };
    LOCAL_PLAYER_ECS_ID.store(ecs_id, Ordering::Relaxed);

    let mut lifted = false;

    // 1. Clear sprint restriction bits in `CPlayerRestrictionCache`.
    let get_c51: extern "C" fn(u32) -> usize =
        unsafe { core::mem::transmute(game_addr(RVA_PED_COMP_51)) };
    let c51 = get_c51(ecs_id);
    if c51 >= 0x10000 {
        let cache = unsafe { rd::<usize>(c51 + COMP51_RESTRICTION_CACHE_OFF) };
        if cache >= 0x10000 {
            let cur = unsafe {
                [
                    rd::<u32>(cache + CACHE_FLAGS_W0_OFF),
                    rd::<u32>(cache + CACHE_FLAGS_W1_OFF),
                    rd::<u32>(cache + CACHE_FLAGS_W2_OFF),
                ]
            };
            let mask = unsafe { read_engine_sprint_mask() };
            let (next, changed) = clear_sprint_cache_bits(cur, mask);
            if changed {
                unsafe {
                    wr(cache + CACHE_FLAGS_W0_OFF, next[0]);
                    wr(cache + CACHE_FLAGS_W1_OFF, next[1]);
                    wr(cache + CACHE_FLAGS_W2_OFF, next[2]);
                }
                lifted = true;
            }
        }
    }

    // 2. Clear mirrored locomotion-cap bits & scripted indoor walk cap in `CPedMotionData`.
    let get_mot: extern "C" fn(u32) -> usize =
        unsafe { core::mem::transmute(game_addr(RVA_PED_MOTION)) };
    let mot = get_mot(ecs_id);
    if mot >= 0x10000 {
        let cur_16c = unsafe { rd::<u32>(mot + MOTION_RESTRICT_FLAGS_OFF) };
        let (next_16c, cleared_mot) = clear_motion_cap_bits(cur_16c);
        if cleared_mot {
            unsafe { wr(mot + MOTION_RESTRICT_FLAGS_OFF, next_16c) };
            lifted = true;
        }
        if in_interior {
            let cap_on = unsafe { rd::<u8>(mot + MOTION_SCRIPT_CAP_ACTIVE_OFF) };
            let cap_val = unsafe { rd::<f32>(mot + MOTION_SCRIPT_CAP_VALUE_OFF) };
            if cap_on != 0 && cap_val.is_finite() && cap_val < 3.0 {
                unsafe { wr::<u8>(mot + MOTION_SCRIPT_CAP_ACTIVE_OFF, 0) };
                lifted = true;
            }
        }
    }

    if in_interior {
        controls::enable(g, controls::SPRINT);
    }

    st.actively_lifting = lifted;
    if lifted {
        st.ticks_lifted = st.ticks_lifted.saturating_add(1);
    }
}

