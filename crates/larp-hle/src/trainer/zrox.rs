//! The Z-ROX trainer's features in the Cheats tab ([`Toggle`], [`Action`]).
//!
//! Ported from Z-ROX 0.2.7 (GPL-3.0-or-later, see `crates/zrox-rt/NOTICE`):
//! the calls are its runtime's (`zrox_rt::engine`, vendored in
//! `crates/zrox-rt`), at the addresses of `crates/zrox-layout`. Z-ROX patches
//! the game file; here the image is ours already, so its runtime is pointed
//! at our mapped base ([`zrox_rt::link::set_host_base`]) once every signature
//! of the layout is found in it ([`link`]). On another build none is offered.
//!
//! Everything runs on the game's update (the Cheats tab's task), as the rest
//! of `title_cheats`: toggles are made at once and kept by [`keep`].

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use crate::trainer::feed::{self, Action, Cheat, Outcome, Toggle};
use zrox_rt::command::{self, Args, Handle};
use zrox_rt::engine;
use zrox_rt::layout::game as g;
use zrox_rt::math::{self, Rotation, Vec3};

/// What [`link`] found (`Err`: why the trainer is not offered).
static LINKED: OnceLock<Result<(), String>> = OnceLock::new();

const NO_DAMAGE: [f32; g::damage::TYPES] = [0.0; g::damage::TYPES];
const FULL_DAMAGE: [f32; g::damage::TYPES] = [1.0; g::damage::TYPES];
/// The world's speed with slow motion on.
const SLOW: f32 = 0.3;
const FAST_RUN: f32 = 1.5;
const NOCLIP_SPEED: f32 = 10.0;
const NOCLIP_FAST: f32 = 40.0;
const NO_NPCS_RADIUS: f32 = 500.0;
const CLEAR_RADIUS: f32 = 100.0;
const BOOST_SPEED: f32 = 50.0;
const WEAPON_AMMO: u32 = 250;
/// How often the toggles are made again (the game resets some of them:
/// deaths, missions, character changes).
const KEEP_EVERY_MS: u64 = 1000;
const CLEAR_EVERY_MS: u64 = 250;
/// How long a teleport holds the player over the destination for its ground
/// to load; after that they go onto the height map's ground.
const TELEPORT_WAIT_MS: u64 = 20_000;
/// Height over the terrain the player is held at while the ground loads.
const TELEPORT_HIGH_M: f32 = 40.0;

/// Checks the layout's signatures in the image at `base`; on a match the
/// runtime is pointed at it. `same(at, bytes)`: whether the code at `at` is
/// `bytes` (as the loader left it).
pub(super) fn link(base: usize, same: impl Fn(usize, &[u8]) -> bool, read8: impl Fn(usize) -> Option<u64>) {
    let found = (|| {
        let build = &g::SUPPORTED;
        let mut differ: Vec<&str> = Vec::new();
        let mut checked = 0usize;
        let mut tls_rewritten = 0usize;
        for s in std::iter::once(&build.input_dispatch.site).chain(build.sites.iter()).filter(|s| s.is_known()) {
            checked += 1;
            if !same(base + s.rva as usize, s.bytes) {
                // Our loader rewrites the image's TLS reads (`mov r, gs:[0x58]`):
                // the code up to the first one must still be the layout's.
                let b = s.bytes;
                let tls = (0..b.len().saturating_sub(4))
                    .find(|&i| b[i] == 0x65 && b[i + 2] == 0x8b && b[i + 4] == 0x25 && b.get(i + 5).is_none_or(|&d| d == 0x58));
                // `victory_recomp::sync` replaces these with native equals.
                const RECOMPILED: [u32; 5] = [0x0000_4B40, 0x04D9_D9F0, 0x04D9_D900, 0x04D9_ED60, 0x04D9_EDF0];
                match tls {
                    _ if RECOMPILED.contains(&s.rva) => tls_rewritten += 1,
                    Some(at) if at >= 8 && same(base + s.rva as usize, &s.bytes[..at]) => tls_rewritten += 1,
                    _ => differ.push(s.name),
                }
            }
        }
        for v in build.vtable_slots {
            let at = read8(base + v.vtable as usize + v.slot as usize).unwrap_or(0);
            let ok = at == (base + v.target as usize) as u64 || at == build.preferred_base + v.target as u64;
            if !ok {
                differ.push(v.name);
            }
        }
        if !differ.is_empty() {
            tracing::info!(differ = differ.len(), checked, first = %differ.iter().take(12).copied().collect::<Vec<_>>().join(", "), "zrox: the game's code is not the build its layout knows");
            return Err(format!("Not offered: {} of the Z-ROX layout's signatures differ (another build of the game?).", differ.len()));
        }
        zrox_rt::link::set_host_base(base);
        tracing::info!(checked, tls_rewritten, vtables = build.vtable_slots.len(), "zrox: every signature of its layout found; the trainer cheats are offered");
        Ok(())
    })();
    let _ = LINKED.set(found);
}

/// Whether the trainer cheats can be made (`Err`: why not).
pub(super) fn allowed() -> Result<(), String> {
    LINKED.get().cloned().unwrap_or_else(|| Err("Not checked yet.".to_owned()))
}

fn linked() -> bool {
    LINKED.get().is_some_and(|l| l.is_ok())
}

/// The toggles kept on.
static ON: Mutex<Vec<Toggle>> = Mutex::new(Vec::new());
static ANY_ON: AtomicBool = AtomicBool::new(false);
/// The player's own damage multipliers, while invincible.
static SAVED_DAMAGE: Mutex<Option<(usize, [f32; g::damage::TYPES])>> = Mutex::new(None);
static LAST_KEEP: AtomicU64 = AtomicU64::new(0);
static LAST_CLEAR: AtomicU64 = AtomicU64::new(0);
static LAST_PED: AtomicU64 = AtomicU64::new(0);
static NOCLIP_LAST: AtomicU64 = AtomicU64::new(0);

/// A teleport holding the player over its destination until the ground there loads.
///
/// Every teleport so far stopped the game for good (play-20261204-202945,
/// 20261205-014235, -021015, -024814, -030229), wherever it went: the
/// landing held [`TELEPORT`] while it called the game, the game's call ran
/// its task queue on the same thread, our hook there asked whether anything
/// ticks ([`ticking`]) and waited on [`TELEPORT`] forever (hang dump of
/// 030229: `land_teleport` > the game > `title_queue_hook` > `point` >
/// `any_ticking` > `Mutex::lock_contended`). The state is now taken out of
/// the lock before any call into the game, and the hook does not run inside
/// one of our own cheats (`title_cheats`' `Busy`).
#[derive(Clone, Copy)]
struct Teleport {
    entity: usize,
    is_ped: bool,
    x: f32,
    y: f32,
    /// Where the player is held meanwhile.
    high: f32,
    since: u64,
}
static TELEPORT: Mutex<Option<Teleport>> = Mutex::new(None);
/// A teleport is on (read without [`TELEPORT`]'s lock, by the hook among others).
static TELEPORTING: AtomicBool = AtomicBool::new(false);


fn is_on(t: Toggle) -> bool {
    ON.lock().unwrap_or_else(|e| e.into_inner()).contains(&t)
}

/// Whether anything needs [`keep`].
pub(super) fn ticking() -> bool {
    ANY_ON.load(Relaxed) || TELEPORTING.load(Relaxed) || DRESSING_ON.load(Relaxed)
}

/// Whether [`keep`] is wanted on every update (not every quarter second).
pub(super) fn every_update() -> bool {
    TELEPORTING.load(Relaxed) || is_on(Toggle::Noclip)
}

fn set_on(t: Toggle, on: bool) {
    let mut list = ON.lock().unwrap_or_else(|e| e.into_inner());
    list.retain(|&x| x != t);
    if on {
        list.push(t);
    }
    ANY_ON.store(!list.is_empty(), Relaxed);
    feed::set_toggle(t, on);
}

/// Turns everything off (the Cheats tab turned off).
pub(super) fn all_off() {
    let on: Vec<Toggle> = ON.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let ped = if linked() { engine::local_ped() } else { 0 };
    for t in on {
        let _ = toggle(ped, t, false);
    }
}

fn handle(ped: usize) -> Handle {
    // SAFETY: by the caller, `ped` is the live player.
    Handle(unsafe { engine::script_handle(ped) })
}

/// The player's current vehicle (0: on foot).
fn vehicle_of(vehicle: usize) -> usize {
    if vehicle != 0 && engine::plausible(vehicle) { vehicle } else { 0 }
}

/// Turns `t` on or off for the player `ped` (0: none yet).
pub(super) fn toggle(ped: usize, t: Toggle, on: bool) -> Result<String, String> {
    if !linked() {
        return Err(allowed().err().unwrap_or_default());
    }
    if ped == 0 && on && !matches!(t, Toggle::SlowMotion | Toggle::NoNpcs) {
        return Err("No player in the world yet.".to_owned());
    }
    // SAFETY: `ped` is the game's local player ped (or 0, checked per call).
    unsafe {
        match t {
            Toggle::Invincible => {
                if ped != 0 {
                    if on {
                        make_invincible(ped);
                    } else {
                        let saved = SAVED_DAMAGE.lock().unwrap_or_else(|e| e.into_inner()).take();
                        match saved {
                            Some((p, values)) if p == ped => engine::set_damage_multipliers(ped, &values),
                            _ => engine::set_damage_multipliers(ped, &FULL_DAMAGE),
                        }
                    }
                }
            }
            Toggle::InfiniteAmmo => {
                if ped != 0 && !engine::set_infinite_ammo(ped, on) && on {
                    return Err("The player has no inventory yet.".to_owned());
                }
            }
            Toggle::InfiniteStamina => {
                if ped != 0 {
                    engine::set_infinite_stamina(ped, on);
                }
            }
            Toggle::FastRun => {
                if ped != 0 && !engine::set_run_multiplier(ped, if on { FAST_RUN.min(g::RUN_MULTIPLIER_MAX) } else { 1.0 }) && on {
                    return Err("The player has no run state yet.".to_owned());
                }
            }
            Toggle::NoRagdoll => {
                if ped != 0 {
                    set_can_ragdoll(ped, !on);
                }
            }
            Toggle::Noclip => {
                NOCLIP_LAST.store(super::millis_since_start(), Relaxed);
                if !on && ped != 0 {
                    let _ = engine::set_velocity(ped, Vec3::new(0.0, 0.0, 0.0));
                }
            }
            Toggle::SlowMotion => {
                if !engine::set_time_scale(if on { SLOW } else { 1.0 }) {
                    return Err("The game refused the time scale.".to_owned());
                }
            }
            Toggle::NoNpcs => {
                set_density(on);
                if on && ped != 0 {
                    let _ = clear_around(ped, 0, NO_NPCS_RADIUS);
                }
            }
            Toggle::CarryAll => {
                if ped != 0 && !engine::set_carry_limits_lifted(ped, on) && on {
                    return Err("The player has no inventory yet.".to_owned());
                }
            }
        }
    }
    set_on(t, on);
    Ok(format!("{}: {}.", t.label(), if on { "on" } else { "off" }))
}

unsafe fn make_invincible(ped: usize) {
    // SAFETY: by the caller.
    unsafe {
        let now = engine::damage_multipliers(ped);
        if now == Some(NO_DAMAGE) {
            return;
        }
        {
            let mut saved = SAVED_DAMAGE.lock().unwrap_or_else(|e| e.into_inner());
            if saved.is_none_or(|(p, _)| p != ped) {
                *saved = Some((ped, now.unwrap_or(FULL_DAMAGE)));
            }
        }
        engine::set_damage_multipliers(ped, &NO_DAMAGE);
    }
}

unsafe fn set_can_ragdoll(ped: usize, can: bool) {
    let mut a = Args::new();
    a.handle(handle(ped)).bool(can);
    // SAFETY: (ped handle, bool), the command's signature.
    unsafe { command::call(&g::SET_PED_CAN_RAGDOLL, &a, 0) };
}

fn set_density(none: bool) {
    // SAFETY: (f32) and () — the commands' signatures.
    unsafe {
        if none {
            let mut a = Args::new();
            a.f32(0.0);
            command::call(&g::SET_RANDOM_VEHICLE_DENSITY, &a, 0);
            command::call(&g::SET_PARKED_VEHICLE_DENSITY, &a, 0);
        } else {
            command::call(&g::RESET_RANDOM_VEHICLE_DENSITY, &Args::new(), 0);
            command::call(&g::RESET_PARKED_VEHICLE_DENSITY, &Args::new(), 0);
        }
    }
}

unsafe fn clear_around(ped: usize, vehicle: usize, radius: f32) -> (u32, u32) {
    // SAFETY: by the caller; `vehicle` is the player's or 0.
    unsafe { engine::clear_area(engine::position(ped), radius, ped, vehicle) }
}

/// Makes `a` for the player `ped` in `vehicle` (0: on foot).
pub(super) fn action(ped: usize, vehicle: usize, a: Action) -> Result<String, String> {
    if !linked() {
        return Err(allowed().err().unwrap_or_default());
    }
    if ped == 0 {
        return Err("No player in the world yet.".to_owned());
    }
    let vehicle = vehicle_of(vehicle);
    // SAFETY: `ped` is the live local player, `vehicle` its vehicle or 0.
    unsafe {
        match a {
            Action::TeleportToWaypoint => {
                let (x, y) = engine::waypoint().ok_or("No waypoint on the map.")?;
                start_teleport(ped, vehicle, x, y);
                Ok(format!("Teleporting to the waypoint ({x:.0}, {y:.0})."))
            }
            Action::ClearArea => {
                let (peds, vehicles) = clear_around(ped, vehicle, CLEAR_RADIUS);
                Ok(format!("Cleared {peds} people and {vehicles} vehicles within {CLEAR_RADIUS:.0} m."))
            }
            Action::SkipCutscene => match engine::skip_cutscenes(false) {
                0 => Err("No cutscene the game lets skip now.".to_owned()),
                n => Ok(format!("Skipped {n} cutscene(s).")),
            },
            Action::VehicleBoost => {
                if vehicle == 0 {
                    return Err("Not in a vehicle.".to_owned());
                }
                if engine::set_forward_speed(vehicle, BOOST_SPEED) {
                    Ok("Boost!".to_owned())
                } else {
                    Err("The vehicle has no physics.".to_owned())
                }
            }
            Action::GiveAllWeapons => {
                let inv = engine::inventory(ped);
                if inv == 0 {
                    return Err("The player has no inventory yet.".to_owned());
                }
                // Every weapon at once only fits with the carry limit off.
                if !is_on(Toggle::CarryAll) {
                    toggle(ped, Toggle::CarryAll, true)?;
                }
                let mut given = 0;
                for w in engine::weapon_items() {
                    if engine::weapon_exists(w.hash)
                        && engine::can_take_weapon(ped, w.hash)
                        && engine::add_weapon_item(inv, w.hash, WEAPON_AMMO)
                    {
                        given += 1;
                    }
                }
                if given == 0 {
                    Err("No weapon more the player can carry.".to_owned())
                } else {
                    Ok(format!("Gave {given} weapons ({WEAPON_AMMO} rounds each)."))
                }
            }
        }
    }
}

unsafe fn place(entity: usize, is_ped: bool, at: Vec3) {
    // SAFETY: by the caller.
    unsafe {
        if is_ped {
            engine::set_ped_position(entity, at, true);
        } else {
            let _ = engine::set_entity_position(entity, at, true);
        }
    }
}

/// The weapon list of the Cheats tab, by category (the game's own names).
pub(super) fn refresh_weapons() -> usize {
    if !linked() {
        return 0;
    }
    // The game's groups in the order the menu lists them.
    const ORDER: [(&str, &str); 12] = [
        ("Melee", "Melee"),
        ("Pistol", "Pistols"),
        ("Revolver", "Revolvers"),
        ("SMG", "SMGs"),
        ("Shotgun", "Shotguns"),
        ("Rifle", "Assault rifles"),
        ("Machine gun", "LMGs"),
        ("Sniper", "Sniper rifles"),
        ("Heavy", "Heavy"),
        ("Thrown", "Thrown"),
        ("Stun gun", "Stun guns"),
        ("", "Other"),
    ];
    let mut list: Vec<(usize, feed::ListedWeapon)> = engine::weapon_items()
        .into_iter()
        .filter(|w| engine::weapon_exists(w.hash))
        .map(|w| {
            let group = weapon_group(w.hash).unwrap_or(w.group);
            let game_group = g::WEAPON_GROUPS.iter().find(|&&(h, _)| h == group).map_or("", |&(_, n)| n);
            let order = ORDER.iter().position(|&(k, _)| k == game_group).unwrap_or(ORDER.len() - 1);
            let name = engine::text(w.name_label).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| format!("Weapon {:08x}", w.hash));
            (order, feed::ListedWeapon { hash: w.hash, name, group: ORDER[order].1.to_owned() })
        })
        .collect();
    research_groups();
    list.sort_by(|a, b| (a.0, a.1.name.to_lowercase()).cmp(&(b.0, b.1.name.to_lowercase())));
    list.dedup_by(|a, b| a.1.hash == b.1.hash);
    let n = list.len();
    feed::publish_listed_weapons(list.into_iter().map(|(_, w)| w).collect());
    n
}

fn weapon_info(hash: u32) -> usize {
    // SAFETY: `WeaponInfo* WeaponInfo_FindByHash(u32)`, verified at link.
    let find: extern "C" fn(u32) -> usize = unsafe { std::mem::transmute(zrox_rt::link::game_addr(g::WEAPON_INFO_FIND.rva)) };
    find(hash)
}

fn read_u64(at: usize) -> Option<usize> {
    super::read(at, 8).map(|b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])) as usize).filter(|&v| v != 0)
}

fn read_u32(at: usize) -> Option<u32> {
    super::read(at, 4).map(|b| u32::from_le_bytes(b.try_into().unwrap_or([0; 4])))
}

/// The weapon's group hash, from its shared info (`info + 0x28`), as the
/// carry-limit code reads it.
fn weapon_group(hash: u32) -> Option<u32> {
    let info = weapon_info(hash);
    if info == 0 {
        return None;
    }
    let shared = read_u64(info + g::WEAPON_INFO_WEAPON)?;
    let data = read_u64(shared + g::WEAPON_INFO_DATA)?;
    let group = read_u32(data + g::WEAPON_DATA_GROUP)?;
    g::WEAPON_GROUPS.iter().any(|&(h, _)| h == group).then_some(group)
}

/// Research: where the game's group hashes are, for the weapons whose group
/// the layout's path doesn't give.
fn research_groups() {
    static DONE: AtomicBool = AtomicBool::new(false);
    let items = engine::weapon_items();
    if items.is_empty() || DONE.swap(true, Relaxed) {
        return;
    }
    let found = items.iter().filter(|w| weapon_group(w.hash).is_some()).count();
    let mut hits: Vec<(String, usize)> = Vec::new();
    for w in items.iter().take(40) {
        let info = weapon_info(w.hash);
        if info == 0 {
            continue;
        }
        let roots = [
            ("info", Some(info)),
            ("data", read_u64(info + g::WEAPON_INFO_DATA)),
            ("shared", read_u64(info + g::WEAPON_INFO_WEAPON)),
            ("shared.data", read_u64(info + g::WEAPON_INFO_WEAPON).and_then(|s| read_u64(s + g::WEAPON_INFO_DATA))),
        ];
        for (what, root) in roots {
            let Some(root) = root else { continue };
            let Some(bytes) = super::read(root, 0x400) else { continue };
            for off in (0..0x400).step_by(4) {
                let v = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap_or([0; 4]));
                if g::WEAPON_GROUPS.iter().any(|&(h, _)| h == v) {
                    let key = format!("{what}+{off:#x}");
                    match hits.iter_mut().find(|(k, _)| *k == key) {
                        Some((_, n)) => *n += 1,
                        None => hits.push((key, 1)),
                    }
                }
            }
        }
    }
    hits.sort_by(|a, b| b.1.cmp(&a.1));
    let hits: Vec<String> = hits.iter().take(10).map(|(k, n)| format!("{k}x{n}")).collect();
    tracing::info!(weapons = items.len(), grouped = found, where_found = %hits.join(" "), "zrox: weapon groups (research)");
}

/// Gives the player `ped` the weapon `hash` with ammo.
/// The most cash one grant puts in (as Z-ROX's `give_cash`).
const MAX_CASH: u32 = 10_000_000;

/// Puts `amount` dollars straight into the player's inventory (Z-ROX's
/// `Ped::give_cash`): it lands on the next frame and the HUD shows it.
pub(super) fn give_cash(ped: usize, amount: u32) -> Result<String, String> {
    if !linked() {
        return Err(allowed().err().unwrap_or_default());
    }
    if ped == 0 {
        return Err("No player in the world yet.".to_owned());
    }
    if amount == 0 {
        return Err("Pick an amount above $0.".to_owned());
    }
    if engine::item_def(CASH).is_none() {
        return Err("The game defines no cash item.".to_owned());
    }
    // SAFETY: `ped` is the live local player; `CASH` is an item the game defines.
    unsafe {
        let inv = engine::inventory(ped);
        if inv == 0 {
            return Err("The player has no inventory yet.".to_owned());
        }
        let before = engine::item_count(inv, CASH);
        let mut left = amount;
        while left > 0 {
            let part = left.min(MAX_CASH);
            if !engine::give_items(inv, CASH, part) {
                return Err(format!("The wallet took {} of {}.", dollars(amount - left), dollars(amount)));
            }
            left -= part;
        }
        Ok(format!("+{} (cash was {}).", dollars(amount), dollars(before)))
    }
}

/// `joaat("CURRENCY_CASH")`.
const CASH: u32 = 0x7c40_7083;

fn dollars(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::from("$");
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub(super) fn give_weapon(ped: usize, hash: u32) -> Result<String, String> {
    if !linked() {
        return Err(allowed().err().unwrap_or_default());
    }
    if ped == 0 {
        return Err("No player in the world yet.".to_owned());
    }
    let name = feed::listed_weapons().into_iter().find(|w| w.hash == hash).map_or_else(|| format!("{hash:08x}"), |w| w.name);
    // SAFETY: `ped` is the live local player.
    unsafe {
        if !engine::weapon_exists(hash) {
            return Err(format!("The game has no weapon {name}."));
        }
        let inv = engine::inventory(ped);
        if inv == 0 {
            return Err("The player has no inventory yet.".to_owned());
        }
        let had = engine::find_item(inv, hash) != 0;
        let mut lifted = false;
        if !had && !engine::can_take_weapon(ped, hash) && !is_on(Toggle::CarryAll) {
            toggle(ped, Toggle::CarryAll, true)?;
            lifted = true;
        }
        if !engine::add_weapon_item(inv, hash, WEAPON_AMMO) && !had {
            return Err(format!("The inventory did not take {name}."));
        }
        Ok(format!(
            "{name}: {WEAPON_AMMO} rounds{}.",
            if lifted { " (carry limit lifted to fit it)" } else { "" }
        ))
    }
}

/// Of `hashes` (weapons the game has), those the player's inventory does not
/// hold; none while the trainer is not linked or there is no inventory yet.
pub(super) fn missing_weapons(ped: usize, hashes: &[u32]) -> Vec<u32> {
    if !linked() || ped == 0 {
        return Vec::new();
    }
    // SAFETY: `ped` is the live local player.
    unsafe {
        let inv = engine::inventory(ped);
        if inv == 0 {
            return Vec::new();
        }
        hashes.iter().copied().filter(|&h| engine::weapon_exists(h) && engine::find_item(inv, h) == 0).collect()
    }
}

/// Keeps the toggles on, flies noclip, and lands a teleport: on the game's
/// update, every quarter second (every update with noclip or a teleport).
pub(super) fn keep(ped: usize, vehicle: usize) {
    if !linked() || ped == 0 {
        return;
    }
    let now = super::millis_since_start();
    let vehicle = vehicle_of(vehicle);
    // SAFETY: `ped` is the live local player, `vehicle` its vehicle or 0.
    unsafe {
        land_teleport(now);
        step_dressing(now);
        if !ANY_ON.load(Relaxed) {
            return;
        }
        let on: Vec<Toggle> = ON.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if on.contains(&Toggle::Noclip) && vehicle == 0 {
            noclip_step(ped, now);
        }
        if on.contains(&Toggle::NoNpcs) && now.saturating_sub(LAST_CLEAR.load(Relaxed)) >= CLEAR_EVERY_MS {
            LAST_CLEAR.store(now, Relaxed);
            let _ = clear_around(ped, vehicle, NO_NPCS_RADIUS);
        }
        let new_ped = LAST_PED.swap(ped as u64, Relaxed) != ped as u64;
        if !new_ped && now.saturating_sub(LAST_KEEP.load(Relaxed)) < KEEP_EVERY_MS {
            return;
        }
        LAST_KEEP.store(now, Relaxed);
        for t in on {
            match t {
                Toggle::Invincible => make_invincible(ped),
                Toggle::InfiniteAmmo => {
                    let _ = engine::set_infinite_ammo(ped, true);
                }
                Toggle::InfiniteStamina => {
                    if !engine::infinite_stamina(ped) {
                        engine::set_infinite_stamina(ped, true);
                    }
                }
                Toggle::FastRun => {
                    let _ = engine::set_run_multiplier(ped, FAST_RUN.min(g::RUN_MULTIPLIER_MAX));
                }
                Toggle::NoRagdoll => {
                    if engine::ragdoll_blocked(ped) == Some(false) {
                        set_can_ragdoll(ped, false);
                    }
                }
                Toggle::SlowMotion => {
                    let _ = engine::set_time_scale(SLOW);
                }
                Toggle::NoNpcs => set_density(true),
                Toggle::CarryAll => {
                    if engine::carry_limits_lifted(ped) == Some(false) {
                        engine::set_carry_limits_lifted(ped, true);
                    }
                }
                Toggle::Noclip => {}
            }
        }
    }
}

/// Starts a teleport of the player (or their vehicle) to (x, y): they go there
/// at once, held over the ground (the world streams around them), and
/// [`land_teleport`] puts them down once the ground's collision is in.
///
/// # Safety
/// `ped` is the live local player, `vehicle` its vehicle or 0; on the game's thread.
unsafe fn start_teleport(ped: usize, vehicle: usize, x: f32, y: f32) {
    let (entity, is_ped) = if vehicle != 0 { (vehicle, false) } else { (ped, true) };
    let high = engine::terrain_height(x, y).map_or(300.0, |h| h.max(0.0) + TELEPORT_HIGH_M);
    let t = Teleport { entity, is_ped, x, y, high, since: super::millis_since_start() };
    // SAFETY: by the caller.
    unsafe {
        let from = engine::position(entity);
        tracing::info!(x, y, high, from_x = from.x, from_y = from.y, vehicle = !is_ped, "zrox: teleport asked; held over the destination until its ground loads");
        hold(&t);
        engine::request_collision_at(Vec3::new(x, y, high));
    }
    *TELEPORT.lock().unwrap_or_else(|e| e.into_inner()) = Some(t);
    TELEPORTING.store(true, Relaxed);
}

/// Teleports to a spot (whole metres), as the waypoint one does.
pub(super) fn teleport_to(ped: usize, vehicle: usize, x: i32, y: i32) -> Result<String, String> {
    if !linked() {
        return Err(allowed().err().unwrap_or_default());
    }
    if ped == 0 {
        return Err("No player in the world yet.".to_owned());
    }
    // SAFETY: `ped` is the live local player, `vehicle` its vehicle or 0.
    unsafe { start_teleport(ped, vehicle_of(vehicle), x as f32, y as f32) };
    Ok(format!("Teleporting to ({x}, {y})."))
}

/// Saves where the player is (or the waypoint) as a teleport spot.
pub(super) fn save_spot(ped: usize, waypoint: bool) -> Result<String, String> {
    if !linked() {
        return Err(allowed().err().unwrap_or_default());
    }
    let (x, y) = if waypoint {
        engine::waypoint().ok_or("No waypoint on the map.")?
    } else {
        if ped == 0 {
            return Err("No player in the world yet.".to_owned());
        }
        // SAFETY: `ped` is the live local player.
        let p = unsafe { engine::position(ped) };
        (p.x, p.y)
    };
    let (x, y) = (x.round() as i32, y.round() as i32);
    let mut name = feed::take_spot_name();
    if name.is_empty() {
        name = format!("Spot {}", feed::saved_spots().len() + 1);
    }
    feed::save_spot(feed::Spot { name: name.clone(), x, y }).map_err(|e| format!("Could not save: {e}"))?;
    Ok(format!("Saved \"{name}\" at ({x}, {y})."))
}

/// Finds teleport spots all over the map from the game's height map (always
/// loaded, the whole map): land is sampled on a grid, its extent cut in 3 x 3
/// regions, and each region gets the land point nearest its land's middle;
/// the highest point too. Once, when the height map answers.
pub(super) fn refresh_map_spots() {
    static DONE: AtomicBool = AtomicBool::new(false);
    if !linked() || DONE.load(Relaxed) {
        return;
    }
    const STEP: i32 = 250;
    const REACH: i32 = 15_000;
    let mut land: Vec<(i32, i32, f32)> = Vec::new();
    let mut y = -REACH;
    while y <= REACH {
        let mut x = -REACH;
        while x <= REACH {
            if let Some(h) = engine::terrain_height(x as f32, y as f32).filter(|h| *h > 2.0 && *h < 2000.0) {
                land.push((x, y, h));
            }
            x += STEP;
        }
        y += STEP;
    }
    if land.len() < 20 {
        return;
    }
    DONE.store(true, Relaxed);
    let (min_x, max_x) = (land.iter().map(|l| l.0).min().unwrap_or(0), land.iter().map(|l| l.0).max().unwrap_or(0));
    let (min_y, max_y) = (land.iter().map(|l| l.1).min().unwrap_or(0), land.iter().map(|l| l.1).max().unwrap_or(0));
    let w = ((max_x - min_x) / 3).max(1);
    let h = ((max_y - min_y) / 3).max(1);
    const ROWS: [&str; 3] = ["South", "Middle", "North"];
    const COLS: [&str; 3] = ["West", "", "East"];
    let mut spots = Vec::new();
    for row in (0..3).rev() {
        for col in 0..3 {
            let cell: Vec<_> = land
                .iter()
                .filter(|l| ((l.0 - min_x) / w).min(2) == col && ((l.1 - min_y) / h).min(2) == row)
                .collect();
            if cell.len() < 3 {
                continue;
            }
            let n = cell.len() as i64;
            let cx = (cell.iter().map(|l| i64::from(l.0)).sum::<i64>() / n) as i32;
            let cy = (cell.iter().map(|l| i64::from(l.1)).sum::<i64>() / n) as i32;
            let Some(best) = cell.iter().min_by_key(|l| i64::from(l.0 - cx).pow(2) + i64::from(l.1 - cy).pow(2)) else { continue };
            let name = match (ROWS[row as usize], COLS[col as usize]) {
                ("Middle", "") => "Map center".to_owned(),
                ("Middle", c) => format!("{c} (middle)"),
                (r, "") => r.to_owned(),
                (r, c) => format!("{r}-{}", c.to_ascii_lowercase()),
            };
            spots.push(feed::Spot { name, x: best.0, y: best.1 });
        }
    }
    if let Some(top) = land.iter().max_by(|a, b| a.2.total_cmp(&b.2)) {
        spots.push(feed::Spot { name: format!("Highest point ({:.0} m)", top.2), x: top.0, y: top.1 });
    }
    tracing::info!(
        land = land.len(),
        bounds = format_args!("x {min_x}..{max_x}, y {min_y}..{max_y}"),
        spots = %spots.iter().map(|s| format!("{} ({}, {})", s.name, s.x, s.y)).collect::<Vec<_>>().join("; "),
        "zrox: teleport spots from the height map"
    );
    feed::publish_map_spots(spots);
}

unsafe fn land_teleport(now: u64) {
    if !TELEPORTING.load(Relaxed) {
        return;
    }
    // Out of the lock before calling the game (see `Teleport`).
    let Some(t) = *TELEPORT.lock().unwrap_or_else(|e| e.into_inner()) else {
        TELEPORTING.store(false, Relaxed);
        return;
    };
    let waited = now.saturating_sub(t.since);
    // SAFETY: the entity was the live player (or its vehicle) a moment ago; on the game's thread.
    let done = unsafe {
        if !engine::plausible(t.entity) {
            tracing::info!("zrox: teleport dropped; the player (or vehicle) is gone");
            true
        } else {
            engine::request_collision_at(Vec3::new(t.x, t.y, t.high));
            let probe = engine::terrain_height(t.x, t.y).map_or(1000.0, |h| h.max(t.high) + 60.0);
            if let Some(z) = engine::ground_z(Vec3::new(t.x, t.y, probe)) {
                let lift = if t.is_ped { 1.0 } else { 1.5 };
                place(t.entity, t.is_ped, Vec3::new(t.x, t.y, z + lift));
                if !t.is_ped {
                    engine::set_forward_speed(t.entity, 0.0);
                }
                tracing::info!(x = t.x, y = t.y, z = z + lift, waited_ms = waited, "zrox: teleport on the ground");
                true
            } else if waited > TELEPORT_WAIT_MS {
                let z = engine::terrain_height(t.x, t.y).map_or(t.high, |h| h + 2.0);
                place(t.entity, t.is_ped, Vec3::new(t.x, t.y, z));
                tracing::info!(z, "zrox: the ground's collision did not come in time; put on the height map's ground");
                true
            } else {
                hold(&t);
                false
            }
        }
    };
    if done {
        let mut slot = TELEPORT.lock().unwrap_or_else(|e| e.into_inner());
        // Not a newer teleport asked meanwhile.
        if slot.is_some_and(|s| s.since == t.since) {
            *slot = None;
            TELEPORTING.store(false, Relaxed);
        }
    }
}

/// Keeps the teleported player (or vehicle) over the destination, still.
///
/// # Safety
/// `t.entity` is live; on the game's thread.
unsafe fn hold(t: &Teleport) {
    // SAFETY: by the caller.
    unsafe {
        place(t.entity, t.is_ped, Vec3::new(t.x, t.y, t.high));
        if !t.is_ped {
            engine::set_forward_speed(t.entity, 0.0);
        }
    }
}

/// Whether a key is down now (`GetAsyncKeyState`).
fn down(vk: u16) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    // SAFETY: a plain query.
    unsafe { GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 }
}

fn camera_rotation() -> Rotation {
    let mut a = Args::new();
    a.u32(2);
    // SAFETY: (i32 rotation order) -> Vec3, the command's signature.
    let v = unsafe { command::call(&g::GET_GAMEPLAY_CAM_ROT, &a, 2) }.vec3();
    Rotation { pitch: v.x, roll: v.y, yaw: v.z }
}

unsafe fn noclip_step(ped: usize, now: u64) {
    let last = NOCLIP_LAST.swap(now, Relaxed);
    let dt = (now.saturating_sub(last) as f32 / 1000.0).min(0.25);
    let fwd = math::look_direction(camera_rotation());
    let flat = Vec3::new(fwd.x, fwd.y, 0.0).length().max(1e-3);
    let right = Vec3::new(fwd.y / flat, -fwd.x / flat, 0.0);
    let axis = |plus: u16, minus: u16| f32::from(u8::from(down(plus))) - f32::from(u8::from(down(minus)));
    // W/S, D/A.
    let ahead = axis(0x57, 0x53);
    let side = axis(0x44, 0x41);
    let mut dir = fwd * ahead + right * side;
    if down(0x20) {
        dir = dir + Vec3::new(0.0, 0.0, 1.0);
    }
    if down(0xA2) || down(0x11) {
        dir = dir + Vec3::new(0.0, 0.0, -1.0);
    }
    let speed = if down(0xA0) || down(0x10) { NOCLIP_FAST } else { NOCLIP_SPEED };
    // SAFETY: by the caller.
    unsafe {
        let pos = engine::position(ped);
        engine::set_ped_position(ped, pos + dir * (speed * dt), true);
        let _ = engine::set_velocity(ped, Vec3::new(0.0, 0.0, 0.0));
        engine::set_ped_heading(ped, math::heading_of(fwd));
    }
}

// ---------------------------------------------------------------------------------------------
// Wardrobe: the game's own outfit commands (as Z-ROX's `appearance`)
// ---------------------------------------------------------------------------------------------
//
// Equipping one item straight onto the ped (`title_cheats`' old path, `FUN_1419e4e60`) is taken
// ("Equipped ... live") but the ped keeps its clothes: only face pieces showed it. The game
// dresses a ped from an outfit: what the ped wears is read into an outfit the trainer holds,
// the pick replaces the pieces in its slots, the outfit is streamed in and the ped is dressed
// from it ([`step_dressing`], over the next updates).

/// How long each stage (streaming, the ped changing) may take.
const DRESS_TIMEOUT_MS: u64 = 10_000;
/// The style every worn piece has by default: `joaat("base")`.
const BASE_VARIANT: u32 = 0x44E2_1C90;

#[derive(Clone, Copy)]
struct Dressing {
    outfit: u32,
    target: Handle,
    hash: u32,
    is_outfit: bool,
    /// The ped was told to wear it (else: streaming).
    applied: bool,
    since: u64,
}
static DRESSING: Mutex<Option<Dressing>> = Mutex::new(None);
static DRESSING_ON: AtomicBool = AtomicBool::new(false);

unsafe fn outfit_new() -> Option<u32> {
    // SAFETY: () -> u32.
    let h = unsafe { command::call(&g::OUTFIT_CREATE, &Args::new(), 1) }.u32();
    (h & 0xFFFF != 0xFFFF).then_some(h)
}

unsafe fn outfit_release(h: u32) {
    let mut a = Args::new();
    a.u32(h);
    // SAFETY: (u32 outfit).
    unsafe { command::call(&g::OUTFIT_RELEASE, &a, 0) };
}

unsafe fn outfit_edit(c: &zrox_rt::layout::Command, h: u32, value: u64) -> bool {
    let mut a = Args::new();
    a.u32(h).u64(value);
    // SAFETY: (u32 outfit, u64 item | variant << 32) -> bool.
    unsafe { command::call(c, &a, 1) }.bool()
}

unsafe fn outfit_request_id(h: u32) -> [u64; 2] {
    let mut a = Args::new();
    a.u32(h);
    // SAFETY: (u32 outfit) -> 12-byte request id in two slots.
    let r = unsafe { command::call(&g::OUTFIT_REQUEST_ID, &a, 2) };
    [r.0[0], r.0[1] & 0xFFFF_FFFF]
}

fn items_text(items: &[[u32; 2]], slot_of: &dyn Fn(u32) -> u32) -> String {
    items.iter().map(|i| format!("{:08x}/{}@{:08x}", i[0], i[1], slot_of(i[0]))).collect::<Vec<_>>().join(" ")
}

/// Dresses the player `ped` in item or outfit `hash`: what they wear stays, but for the pieces
/// in the slots the pick fills (`slot_of`: an item's slot, 0 unknown). Finishes on later updates.
pub(super) fn dress(ped: usize, hash: u32, is_outfit: bool, label: &str, slot_of: &dyn Fn(u32) -> u32) -> Result<String, String> {
    if !linked() {
        return Err(allowed().err().unwrap_or_default());
    }
    if ped == 0 {
        return Err("No player in the world yet.".to_owned());
    }
    let old = DRESSING.lock().unwrap_or_else(|e| e.into_inner()).take();
    // SAFETY: on the game's update, `ped` is the live local player; no lock of ours is held.
    unsafe {
        if let Some(d) = old {
            outfit_release(d.outfit);
        }
        let target = handle(ped);
        // The pieces the pick brings, learnt in an empty outfit (an item with its "base" style,
        // an outfit's hash brings all of its items).
        let pick = outfit_new().ok_or("The game has no free outfit.")?;
        let took = outfit_edit(&g::OUTFIT_ADD_ITEM, pick, u64::from(hash) | u64::from(BASE_VARIANT) << 32)
            || outfit_edit(&g::OUTFIT_ADD_ITEM, pick, u64::from(hash));
        let new_items = engine::outfit_items(pick).unwrap_or_default();
        outfit_release(pick);
        if !took || new_items.is_empty() {
            tracing::info!(hash = format_args!("{hash:08x}"), slot = format_args!("{:08x}", slot_of(hash)), took, "zrox: wardrobe pick not taken");
            return Err(format!("{label} does not fit this character."));
        }
        let o = outfit_new().ok_or("The game has no free outfit.")?;
        let mut a = Args::new();
        a.handle(target).u32(o);
        // SAFETY: (Handle ped, u32 outfit) -> bool.
        if !command::call(&g::OUTFIT_CAPTURE_PED, &a, 1).bool() {
            outfit_release(o);
            return Err("The player's clothes can't be read.".to_owned());
        }
        let before = engine::outfit_items(o).unwrap_or_default();
        // A slot holds one piece: what the pick replaces goes first.
        let new_slots: Vec<u32> = new_items.iter().map(|i| slot_of(i[0])).filter(|&s| s != 0).collect();
        let mut removed = 0usize;
        for b in &before {
            let replaced = new_items.iter().any(|n| n[0] == b[0]) || new_slots.contains(&slot_of(b[0]));
            if replaced && outfit_edit(&g::OUTFIT_REMOVE_ITEM, o, u64::from(b[0])) {
                removed += 1;
            }
        }
        let mut added = 0usize;
        for n in &new_items {
            if outfit_edit(&g::OUTFIT_ADD_ITEM, o, u64::from(n[0]) | u64::from(n[1]) << 32) {
                added += 1;
            }
        }
        let after = engine::outfit_items(o).unwrap_or_default();
        tracing::info!(
            hash = format_args!("{hash:08x}"),
            is_outfit,
            removed,
            added,
            pick = %items_text(&new_items, slot_of),
            before = %items_text(&before, slot_of),
            after = %items_text(&after, slot_of),
            "zrox: wardrobe outfit built"
        );
        if added == 0 {
            outfit_release(o);
            return Err(format!("The game did not take {label} into the outfit."));
        }
        if !engine::outfit_request(o) {
            outfit_release(o);
            return Err(format!("The game won't stream {label}."));
        }
        *DRESSING.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(Dressing { outfit: o, target, hash, is_outfit, applied: false, since: super::millis_since_start() });
        DRESSING_ON.store(true, Relaxed);
    }
    Ok(format!("Dressing in {label}..."))
}

/// Dresses the player once the outfit has streamed in, and says when they wear it.
///
/// # Safety
/// On the game's update.
unsafe fn step_dressing(now: u64) {
    if !DRESSING_ON.load(Relaxed) {
        return;
    }
    let Some(mut d) = *DRESSING.lock().unwrap_or_else(|e| e.into_inner()) else {
        DRESSING_ON.store(false, Relaxed);
        return;
    };
    let cheat = Cheat::EquipClothing { hash: d.hash, is_outfit: d.is_outfit };
    let late = now.saturating_sub(d.since) > DRESS_TIMEOUT_MS;
    let mut finish: Option<(Outcome, String)> = None;
    // SAFETY: by the caller; no lock of ours is held.
    unsafe {
        if !d.applied {
            let id = outfit_request_id(d.outfit);
            let mut a = Args::new();
            a.u64(id[0]).u64(id[1]);
            // SAFETY: (12-byte request id in two slots) -> bool.
            if command::call(&g::OUTFIT_REQUEST_IS_LOADED, &a, 1).bool() {
                let mut a = Args::new();
                a.handle(d.target).u64(id[0]).u64(id[1]).bool(false);
                // SAFETY: (Handle ped, 12-byte request id, bool) -> bool.
                if command::call(&g::PED_APPLY_OUTFIT_REQUEST, &a, 1).bool() {
                    d.applied = true;
                    d.since = now;
                    tracing::info!(hash = format_args!("{:08x}", d.hash), "zrox: wardrobe outfit streamed in, player dressed");
                } else {
                    finish = Some((Outcome::Refused, "The game would not dress the player.".to_owned()));
                }
            } else if late {
                finish = Some((Outcome::Refused, "The clothes did not stream in in time.".to_owned()));
            }
        } else {
            let mut a = Args::new();
            a.handle(d.target).u32(d.hash);
            // SAFETY: (Handle ped, u32 hash) -> bool.
            let wears = command::call(&g::PED_IS_WEARING, &a, 1).bool();
            if wears {
                finish = Some((Outcome::Applied, "Dressed.".to_owned()));
            } else if late {
                finish = Some((Outcome::Applied, "Dressed (the game does not list the piece as worn).".to_owned()));
            }
        }
        let mut slot = DRESSING.lock().unwrap_or_else(|e| e.into_inner());
        // A newer pick replaced this one meanwhile: leave it.
        if slot.is_some_and(|s| s.outfit != d.outfit) {
            return;
        }
        if let Some((outcome, msg)) = finish {
            *slot = None;
            drop(slot);
            DRESSING_ON.store(false, Relaxed);
            outfit_release(d.outfit);
            tracing::info!(hash = format_args!("{:08x}", d.hash), %msg, "zrox: wardrobe");
            feed::cheat_outcome(cheat, outcome, msg);
        } else {
            *slot = Some(d);
        }
    }
}

/// Of `hashes` (clothing items or outfits), those the game takes into what the player `ped`
/// wears: the ones that fit this character. `None` while the trainer is not linked or the
/// player's clothes can't be read.
pub(super) fn fitting(ped: usize, hashes: &[u32]) -> Option<std::collections::HashSet<u32>> {
    if !linked() || ped == 0 {
        return None;
    }
    let mut fits = std::collections::HashSet::new();
    // SAFETY: on the game's update.
    unsafe {
        for &h in hashes {
            let o = outfit_new()?;
            if outfit_edit(&g::OUTFIT_ADD_ITEM, o, u64::from(h) | u64::from(BASE_VARIANT) << 32) || outfit_edit(&g::OUTFIT_ADD_ITEM, o, u64::from(h)) {
                fits.insert(h);
            }
            outfit_release(o);
        }
    }
    Some(fits)
}
