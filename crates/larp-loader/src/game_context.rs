//! What the player is doing, read from the title's own input actions
//! (method from the Vertex native KBM kit): an action that is live
//! (+0x158 bit 1) belongs to the current context. Read only, through
//! `ReadProcessMemory` (a freed array fails a read, it does not fault).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// The title's action array: count, then a pointer to actions of 0x160 bytes
/// (Series 1.0.2.1), each with its name hash at +0x128.
const ACTION_COUNT: usize = 0xab7_7bd4;
const ACTION_ARRAY: usize = 0xab7_7bd8;

/// The actions that tell play, a vehicle and an open radial wheel.
const PLAY: u32 = joaat("INPUT_MOVE_UP_ONLY");
const SEAT: u32 = joaat("INPUT_VEH_HORN");
const VEHICLE: [u32; 2] = [joaat("INPUT_VEH_ACCELERATE"), joaat("INPUT_VEH_CAR_ACCELERATE")];
/// Helicopters (fly) and planes; boats.
const AIR: [u32; 2] = [joaat("INPUT_VEH_FLY_THROTTLE_UP"), joaat("INPUT_VEH_PLANE_THROTTLE_UP")];
const BOAT: [u32; 1] = [joaat("INPUT_VEH_BOAT_ACCELERATE")];
const WHEEL: [u32; 3] =
    [joaat("INPUT_RADIAL_MENU_SLOT_NAV_NEXT"), joaat("INPUT_RADIAL_MENU_SLOT_NAV_PREV"), joaat("INPUT_SELECT_NEXT_WHEEL")];

static BASE: AtomicUsize = AtomicUsize::new(0);
/// The player's current vehicle (`CVehicle*`).
const PLAYER_VEHICLE: usize = 0xab7_60c8;
/// In an entity: its model info (`CVehicleModelInfo*` for a vehicle).
const ENTITY_MODEL: usize = 0x20;
/// In `CVehicleModelInfo`: the vehicle class (`& 0x1f`, `VEH_CLASS_n`).
const MODEL_CLASS: usize = 0x3da;
/// Bicycles (the BMX's class, the log of 2026-12-05).
const CLASS_CYCLES: u8 = 13;
const CLASS_BOATS: u8 = 14;
const CLASS_HELICOPTERS: u8 = 15;
const CLASS_PLANES: u8 = 16;
const CLASS_MILITARY: u8 = 19;
/// Vehicle vtables (RVAs) known to be ground vehicles: the tank's.
const GROUND_VTABLES: [usize; 1] = [0x651_0ac0];
/// Vehicle vtables (RVAs) known to fly: the Lazer jet's (the log, 2026-12-04).
const AIR_VTABLES: [usize; 1] = [0x651_21d0];

/// The class of the player's current vehicle (`None`: not readable). The
/// game keeps every vehicle action live in any vehicle (a boat's included
/// the flying ones), so the class is what tells air and water apart.
fn vehicle_class(base: usize) -> Option<u8> {
    let veh = read::<usize>(base + PLAYER_VEHICLE).filter(|&v| v != 0)?;
    let model = read::<usize>(veh + ENTITY_MODEL).filter(|&m| m != 0)?;
    let class = read::<u8>(model + MODEL_CLASS)? & 0x1f;
    (class <= 22).then_some(class)
}
/// The reader found the actions: the flags below mean something.
static READY: AtomicBool = AtomicBool::new(false);
static IN_VEHICLE: AtomicBool = AtomicBool::new(false);
static IN_WHEEL: AtomicBool = AtomicBool::new(false);
static IN_MENU: AtomicBool = AtomicBool::new(false);
static IN_SEAT: AtomicBool = AtomicBool::new(false);
static IN_AIR: AtomicBool = AtomicBool::new(false);
static IN_BOAT: AtomicBool = AtomicBool::new(false);
static ON_BICYCLE: AtomicBool = AtomicBool::new(false);

/// The title's shop menu actions (D-pad / left stick left and right through
/// a shop's items), live in shops and wardrobes only (logged; a shop with
/// live menu tabs is a tab menu all the same).
const SHOP: [u32; 4] = [
    joaat("INPUT_SHOP_MENU_LEFT"),
    joaat("INPUT_SHOP_MENU_RIGHT"),
    joaat("INPUT_SHOP_MENU_STICK_LEFT"),
    joaat("INPUT_SHOP_MENU_STICK_RIGHT"),
];
/// The title's menu tab actions (LB / RB): the map's, and the pause menu's
/// (only FRONTEND_LB / RB live there, the log of 2026-12-05).
const MENU_TABS: [u32; 4] = [
    joaat("INPUT_GAME_MENU_TAB_LEFT"),
    joaat("INPUT_GAME_MENU_TAB_RIGHT"),
    joaat("INPUT_FRONTEND_LB"),
    joaat("INPUT_FRONTEND_RB"),
];
static IN_TAB_MENU: AtomicBool = AtomicBool::new(false);
/// Research: in a vehicle, these actions' flags (live, pressed) are logged
/// when they change: which one LB (RMB, Tab) works, aim or the wheel.
const WATCHED: [&str; 8] = [
    "INPUT_VEH_CAR_AIM",
    "INPUT_VEH_AIM",
    "INPUT_VEH_BOAT_AIM",
    "INPUT_VEH_PASSENGER_AIM",
    "INPUT_OPEN_WHEEL_MENU",
    "INPUT_VEH_CAR_ATTACK",
    "INPUT_RADIAL_MENU_NAV_LR",
    "INPUT_VEH_SELECT_NEXT_WEAPON",
];

/// The map's own actions (its cursor, its accept).
const MAP: [u32; 2] = [joaat("INPUT_FRONTEND_MAP_MOVE_LR"), joaat("INPUT_MAP_MENU_ACCEPT")];
static IN_MAP: AtomicBool = AtomicBool::new(false);

/// The map is open: the mouse pans it.
pub fn in_map() -> bool {
    READY.load(Ordering::Relaxed) && IN_MAP.load(Ordering::Relaxed)
}

/// A menu with tabs that is no shop (pause menu, map, settings): the menu
/// keys' table (Q / E the tabs).
pub fn tab_menu() -> bool {
    READY.load(Ordering::Relaxed) && IN_TAB_MENU.load(Ordering::Relaxed)
}

/// In an aircraft (helicopter, plane), as the title's actions say.
pub fn in_air() -> bool {
    READY.load(Ordering::Relaxed) && IN_AIR.load(Ordering::Relaxed)
}

/// On a bicycle, as its class says.
pub fn on_bicycle() -> bool {
    READY.load(Ordering::Relaxed) && ON_BICYCLE.load(Ordering::Relaxed)
}

/// On a boat, as the title's actions say.
pub fn in_boat() -> bool {
    READY.load(Ordering::Relaxed) && IN_BOAT.load(Ordering::Relaxed)
}

/// In a vehicle's seat while its drive actions are off: hotwiring and the
/// like, where the title reads both sticks as positions.
pub fn seat_minigame() -> bool {
    READY.load(Ordering::Relaxed) && IN_SEAT.load(Ordering::Relaxed) && !IN_VEHICLE.load(Ordering::Relaxed)
}

/// The camera's own right stick actions. The title keeps them live on foot,
/// in every vehicle and in its menus (the logs of 2026-12-04), and lets go of
/// them while the stick is a position in a minigame, as when hotwiring.
const LOOK: [u32; 2] = [joaat("INPUT_LOOK_LR"), joaat("INPUT_LOOK_UD")];
/// A menu that has the right stick: no minigame, the stick scrolls there.
const MENU_STICK: [u32; 2] = [joaat("INPUT_GAME_MENU_RIGHT_AXIS_X"), joaat("INPUT_GAME_MENU_RIGHT_AXIS_Y")];
/// So many readings in a row (30 ms each) make a minigame: a change of
/// context may let the camera's actions go for a moment.
const DOOR_READINGS: u32 = 3;
static AT_DOOR: AtomicBool = AtomicBool::new(false);

/// On foot with the right stick taken from the camera: opening a car with the
/// slim jim or the key cloner, where the stick is held at an angle until the
/// ring is full. On unless `SAS_DOOR_MINIGAME=0`.
pub fn door_minigame() -> bool {
    READY.load(Ordering::Relaxed) && AT_DOOR.load(Ordering::Relaxed)
}

/// What [`door_minigame`] goes by: the state as it was read, and how many
/// readings in a row it has held.
#[derive(Clone, Copy, Default)]
struct Door {
    /// The camera's actions were found, and neither is live.
    look_off: bool,
    seat: bool,
    vehicle: bool,
    wheel: bool,
    /// A menu with tabs, a shop, the map, or one that has the right stick.
    menu: bool,
}

/// The readings in a row that are a minigame's, with this one.
fn door_readings(before: u32, d: Door) -> u32 {
    if d.look_off && !d.seat && !d.vehicle && !d.wheel && !d.menu { before.saturating_add(1) } else { 0 }
}

/// In a vehicle, as the title's actions say; `None` until they can be read.
pub fn in_vehicle() -> Option<bool> {
    READY.load(Ordering::Relaxed).then(|| IN_VEHICLE.load(Ordering::Relaxed))
}

/// A radial wheel (weapons, radio) is open.
pub fn in_wheel() -> bool {
    READY.load(Ordering::Relaxed) && IN_WHEEL.load(Ordering::Relaxed)
}

/// A menu (pause, map) is open.
pub fn in_menu() -> bool {
    READY.load(Ordering::Relaxed) && IN_MENU.load(Ordering::Relaxed)
}

const fn joaat(name: &str) -> u32 {
    let bytes = name.as_bytes();
    let mut h: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        h = h.wrapping_add(bytes[i].to_ascii_lowercase() as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

fn read<T: Copy + Default>(at: usize) -> Option<T> {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut v = T::default();
    let mut got = 0usize;
    // SAFETY: our own process; an unmapped page makes the call fail.
    let ok = unsafe {
        ReadProcessMemory(GetCurrentProcess(), at as *const _, (&mut v as *mut T).cast(), size_of::<T>(), &mut got)
    };
    (ok != 0 && got == size_of::<T>()).then_some(v)
}

/// The action with name hash `id` (`cached` is kept between calls); 0: none.
fn find(base: usize, id: u32, cached: &mut usize) -> usize {
    if *cached != 0 && read::<u32>(*cached + 0x128) == Some(id) {
        return *cached;
    }
    // A full search reads every action: at most once a second for an id not found.
    static TRIED: std::sync::Mutex<Vec<(u32, std::time::Instant)>> = std::sync::Mutex::new(Vec::new());
    {
        let mut tried = TRIED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = std::time::Instant::now();
        if let Some(t) = tried.iter_mut().find(|(i, _)| *i == id) {
            if now.duration_since(t.1).as_millis() < 1000 {
                return 0;
            }
            t.1 = now;
        } else {
            tried.push((id, now));
        }
    }
    let (Some(count), Some(array)) = (read::<u32>(base + ACTION_COUNT), read::<usize>(base + ACTION_ARRAY)) else {
        return 0;
    };
    if count == 0 || count > 4096 || array == 0 {
        return 0;
    }
    *cached = (0..count as usize).map(|i| array + i * 0x160).find(|&a| read::<u32>(a + 0x128) == Some(id)).unwrap_or(0);
    *cached
}

fn live(action: usize) -> bool {
    action != 0 && read::<u32>(action + 0x158).is_some_and(|f| f & 2 != 0)
}

/// Starts the reader (on unless `VICTORY_GAME_CONTEXT=0`).
pub fn start(base: usize) {
    if std::env::var_os("VICTORY_GAME_CONTEXT").is_some_and(|v| v == "0") {
        return;
    }
    BASE.store(base, Ordering::Relaxed);
    let _ = std::thread::Builder::new().name("game context".into()).spawn(move || {
        let mut play_at = 0;
        let mut seat_at = 0;
        let mut veh_at = [0usize; 2];
        let mut wheel_at = [0usize; 3];
        let mut air_at = [0usize; 2];
        let mut boat_at = [0usize; 1];
        let mut shop_at = [0usize; SHOP.len()];
        let mut menu_tabs_at = [0usize; MENU_TABS.len()];
        let mut map_at = [0usize; MAP.len()];
        let mut look_at = [0usize; LOOK.len()];
        let mut menu_stick_at = [0usize; MENU_STICK.len()];
        let mut at_door = 0u32;
        let door_on = std::env::var_os("SAS_DOOR_MINIGAME").is_none_or(|v| v != "0");
        let mut watched_at = [0usize; WATCHED.len()];
        let mut was_watched = String::new();
        let mut was_shop = (false, false);
        let mut was = (false, false, false, false, false, false);
        let mut was_class = None;
        // A tank's (the log, 2026-12-04): ground before any car is driven.
        let mut ground_vtables: Vec<usize> = GROUND_VTABLES.iter().map(|rva| base + rva).collect();
        let mut air_vtables: Vec<usize> = AIR_VTABLES.iter().map(|rva| base + rva).collect();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(30));
            let play = find(base, PLAY, &mut play_at);
            if play == 0 {
                continue;
            }
            let seat = live(find(base, SEAT, &mut seat_at));
            IN_SEAT.store(seat, Ordering::Relaxed);
            let menu = !live(play) && !seat;
            let mut air = !menu && AIR.iter().zip(air_at.iter_mut()).any(|(&id, at)| live(find(base, id, at)));
            let mut boat = !menu && !air && BOAT.iter().zip(boat_at.iter_mut()).any(|(&id, at)| live(find(base, id, at)));
            let veh = air || boat || (!menu && VEHICLE.iter().zip(veh_at.iter_mut()).any(|(&id, at)| live(find(base, id, at))));
            let class = if veh { vehicle_class(base) } else { None };
            // Military ones (the Lazer jet, tanks) may fly or not: the
            // vehicle's own type (its vtable, a plane's or a car's) tells,
            // learnt from the planes and cars of other classes; until one
            // is known, the title's actions.
            let vtable = if veh { read::<usize>(base + PLAYER_VEHICLE).filter(|&v| v != 0).and_then(|v| read::<usize>(v)).unwrap_or(0) } else { 0 };
            if veh && class.is_none() {
                // Not readable (yet: some cars never): a ground vehicle. Every
                // vehicle keeps the flying actions live, so they do not tell.
                air = false;
                boat = false;
            }
            if let Some(c) = class {
                if c == CLASS_MILITARY {
                    if ground_vtables.contains(&vtable) {
                        air = false;
                    } else if air_vtables.contains(&vtable) {
                        air = true;
                    }
                    boat = false;
                } else {
                    air = c == CLASS_HELICOPTERS || c == CLASS_PLANES;
                    boat = c == CLASS_BOATS;
                    let learnt = if air { &mut air_vtables } else { &mut ground_vtables };
                    if vtable != 0 && !boat && !learnt.contains(&vtable) && learnt.len() < 8 {
                        learnt.push(vtable);
                    }
                }
            }
            if class != was_class {
                if let Some(c) = class {
                    // The model's hash (archetype +0x60, as Z-ROX reads it) and the vehicle's type.
                    let hash = read::<usize>(base + PLAYER_VEHICLE)
                        .and_then(|v| read::<usize>(v + ENTITY_MODEL))
                        .and_then(|m| read::<u64>(m + 0x60))
                        .unwrap_or(0);
                    tracing::info!(
                        class = c,
                        air,
                        boat,
                        model = format_args!("{hash:#018x}"),
                        vtable = format_args!("{:#x}", vtable.wrapping_sub(base)),
                        "game context: the vehicle's class"
                    );
                }
                was_class = class;
            }
            IN_AIR.store(air, Ordering::Relaxed);
            IN_BOAT.store(boat, Ordering::Relaxed);
            ON_BICYCLE.store(veh && class == Some(CLASS_CYCLES), Ordering::Relaxed);
            let wheel = !menu && WHEEL.iter().zip(wheel_at.iter_mut()).any(|(&id, at)| live(find(base, id, at)));
            let shop = SHOP.iter().zip(shop_at.iter_mut()).any(|(&id, at)| live(find(base, id, at)));
            // A shop whose tabs are live (the tattoo shop's LB / RB) is a tab
            // menu too, so Q / E step them as their caps say; a shop without
            // live tabs keeps the on-foot table (E stays Y).
            let tab_menu =
                menu && MENU_TABS.iter().zip(menu_tabs_at.iter_mut()).any(|(&id, at)| live(find(base, id, at)));
            IN_TAB_MENU.store(tab_menu, Ordering::Relaxed);
            larp_core::frontend::set_menu_keys(tab_menu);
            if veh {
                let now: Vec<String> = WATCHED
                    .iter()
                    .zip(watched_at.iter_mut())
                    .filter_map(|(n, at)| {
                        let a = find(base, joaat(n), at);
                        let f = if a == 0 { None } else { read::<u32>(a + 0x158) }?;
                        (f & 3 != 0).then(|| format!("{}{}", &n[6..], if f & 1 != 0 { "(pressed)" } else { "" }))
                    })
                    .collect();
                let now = now.join(" ");
                if now != was_watched {
                    tracing::info!(live = %now, "game context: vehicle weapon actions");
                    was_watched = now;
                }
            }
            let map = menu && MAP.iter().zip(map_at.iter_mut()).any(|(&id, at)| live(find(base, id, at)));
            if map != IN_MAP.swap(map, Ordering::Relaxed) {
                tracing::info!(map, "game context: the map");
            }
            if (shop, tab_menu) != was_shop {
                tracing::info!(shop, menu, tab_menu, "game context: shop / tab menu");
                was_shop = (shop, tab_menu);
            }
            let look = [find(base, LOOK[0], &mut look_at[0]), find(base, LOOK[1], &mut look_at[1])];
            at_door = door_readings(
                at_door,
                Door {
                    look_off: look.iter().all(|&a| a != 0 && !live(a)),
                    seat,
                    vehicle: veh,
                    wheel,
                    menu: shop
                        || tab_menu
                        || map
                        || MENU_STICK.iter().zip(menu_stick_at.iter_mut()).any(|(&id, at)| live(find(base, id, at))),
                },
            );
            let door = door_on && at_door >= DOOR_READINGS;
            if door != AT_DOOR.swap(door, Ordering::Relaxed) {
                tracing::info!(door, menu, "game context: the right stick is a minigame's (a car's door)");
            }
            IN_MENU.store(menu, Ordering::Relaxed);
            IN_VEHICLE.store(veh, Ordering::Relaxed);
            IN_WHEEL.store(wheel, Ordering::Relaxed);
            READY.store(true, Ordering::Relaxed);
            if was != (seat, menu, veh, wheel, air, boat) {
                tracing::info!(menu, vehicle = veh, seat, wheel, air, boat, "game context (the title's own actions)");
                was = (seat, menu, veh, wheel, air, boat);
            }
        }
    });
}

/// Research: logs the names of the actions live right now, and those
/// that went live or quiet since the last time (names from the Vertex kit).
pub fn dump_live() {
    static NAMES: &str = include_str!("game_actions.txt");
    static LAST: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());
    let base = BASE.load(Ordering::Relaxed);
    let (Some(count), Some(array)) = (read::<u32>(base + ACTION_COUNT), read::<usize>(base + ACTION_ARRAY)) else {
        return;
    };
    let name = |id: u32| {
        NAMES
            .lines()
            .find_map(|l| l.split_once(' ').filter(|(h, _)| u32::from_str_radix(h, 16).ok() == Some(id)).map(|(_, n)| n.to_owned()))
            .unwrap_or_else(|| format!("{id:08x}"))
    };
    let live_ids: Vec<u32> = (0..count.min(4096) as usize)
        .map(|i| array + i * 0x160)
        .filter(|&a| live(a))
        .filter_map(|a| read::<u32>(a + 0x128))
        .collect();
    let mut last = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let came: Vec<String> = live_ids.iter().filter(|id| !last.contains(id)).map(|&id| name(id)).collect();
    let went: Vec<String> = last.iter().filter(|id| !live_ids.contains(id)).map(|&id| name(id)).collect();
    tracing::info!(live = live_ids.len(), came = %came.join(" "), went = %went.join(" "), "live actions");
    *last = live_ids;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many readings of `d` in a row make a minigame, of at most ten.
    fn after(d: Door) -> Option<usize> {
        let mut n = 0;
        (1..=10).find(|_| {
            n = door_readings(n, d);
            n >= DOOR_READINGS
        })
    }

    #[test]
    fn the_stick_at_a_car_door_is_a_minigame() {
        let door = Door { look_off: true, ..Door::default() };
        assert_eq!(after(door), Some(DOOR_READINGS as usize));
        // The camera has the stick, or something else does.
        for other in [
            Door::default(),
            Door { seat: true, ..door },
            Door { vehicle: true, ..door },
            Door { wheel: true, ..door },
            Door { menu: true, ..door },
        ] {
            assert_eq!(after(other), None);
        }
        // It ends at the first reading with the camera's actions back.
        assert_eq!(door_readings(50, Door::default()), 0);
    }

    #[test]
    fn the_actions_are_the_titles() {
        let names = include_str!("game_actions.txt");
        for id in LOOK.iter().chain(&MENU_STICK) {
            assert!(names.contains(&format!("{id:08X} INPUT_")), "{id:08X}");
        }
    }
}
