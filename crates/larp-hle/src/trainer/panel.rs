//! The trainer's panel over the game (SAS): F1 shows and hides it, F6
//! teleports to the map's waypoint at any time. Driven like larp's settings
//! menu (`crate::settings`): Up/Down choose, Enter does it, Left/Right pick a
//! value, Tab / Page Up / Page Down (or Left/Right on a plain row) turn the
//! page, Esc goes back. While it is open, and until everything is let go
//! after it closes, the title is given no pad or keyboard input. What it asks
//! for goes to the trainer (`super::feed::request_cheat`), made on the game's
//! update. Drawn by `larp_gpu::overlay`; never together with the settings
//! menu.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use larp_gpu::overlay::{self, Band, Panel, Row, Span, Tone};

use super::feed::{self, Action, Cheat, Outcome, Toggle};
use crate::settings::{BACK, CONFIRM, DOWN, LEFT, NEXT_PAGE, PREV_PAGE, RIGHT, TOGGLE, UP};

/// F6: teleport to the waypoint, open or not.
pub const TELEPORT: u32 = 0x400;

const DIRECTIONS: u32 = UP | DOWN | LEFT | RIGHT;
const REPEAT_AFTER: Duration = Duration::from_millis(350);
const REPEAT_EVERY: Duration = Duration::from_millis(80);
/// While open, the panel is drawn again this often (outcomes come later).
const REDRAW_EVERY: Duration = Duration::from_millis(250);
/// An outcome is shown this long.
const OUTCOME_FOR: Duration = Duration::from_secs(8);

const COLUMNS: u16 = 76;
const VISIBLE: usize = 14;
const LABEL_AT: u16 = 2;
const VALUE_AT: u16 = 40;
const ABOUT_ROWS: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Flag {
    NeverWanted,
    VehicleGod,
    FreezeTime,
    RevealMap,
    WeatherLock,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pick {
    Cash,
    Weather,
    Hour,
    TimeScale,
    Gravity,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum List {
    Vehicles,
    Weapons,
    SavedSpots,
    MapSpots,
    Outfits,
    Clothes,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Item {
    Toggle(Toggle),
    Flag(Flag),
    Do(&'static str, &'static str, Cheat),
    Pick(Pick),
    List(List),
}

const PLAYER: &[Item] = &[
    Item::Toggle(Toggle::Invincible),
    Item::Toggle(Toggle::InfiniteAmmo),
    Item::Toggle(Toggle::InfiniteStamina),
    Item::Toggle(Toggle::FastRun),
    Item::Toggle(Toggle::NoRagdoll),
    Item::Toggle(Toggle::Noclip),
    Item::Do("Heal", "Health back to full.", Cheat::Heal),
    Item::Do("Clear wanted level", "No stars.", Cheat::ClearWanted),
    Item::Do("Wanted level +1", "One star more.", Cheat::WantedUp),
    Item::Do("Wanted level -1", "One star less.", Cheat::WantedDown),
    Item::Flag(Flag::NeverWanted),
    Item::Pick(Pick::Cash),
];

const VEHICLE: &[Item] = &[
    Item::List(List::Vehicles),
    Item::Do("Repair vehicle", "Your vehicle repaired and cleaned.", Cheat::RepairVehicle),
    Item::Flag(Flag::VehicleGod),
    Item::Do("Flip upright", "Puts your vehicle back on its wheels.", Cheat::FlipVehicle),
    Item::Do("Boost", "A push forward for your vehicle.", Cheat::Action(Action::VehicleBoost)),
    Item::Do("Warp into last vehicle", "Into the driver seat of the vehicle spawned last.", Cheat::WarpIntoLastVehicle),
    Item::Do("Delete vehicle", "Removes your vehicle (or the one spawned last).", Cheat::DeleteVehicle),
    Item::Do("Refresh lists", "Reads the game's vehicle, weapon, weather and wardrobe lists again.", Cheat::RefreshCatalogs),
];

const WORLD: &[Item] = &[
    Item::Pick(Pick::Weather),
    Item::Flag(Flag::WeatherLock),
    Item::Do("Next weather", "The world moves on to the next weather.", Cheat::NextWeather),
    Item::Pick(Pick::Hour),
    Item::Flag(Flag::FreezeTime),
    Item::Pick(Pick::TimeScale),
    Item::Toggle(Toggle::SlowMotion),
    Item::Pick(Pick::Gravity),
    Item::Toggle(Toggle::NoNpcs),
    Item::Do("Clear area", "Clears people, traffic and fires around you.", Cheat::Action(Action::ClearArea)),
    Item::Do("Skip cutscene", "Ends the cutscene that plays now.", Cheat::Action(Action::SkipCutscene)),
    Item::Flag(Flag::RevealMap),
];

const TELEPORTS: &[Item] = &[
    Item::Do("Teleport to waypoint (F6)", "Set a waypoint on the map first; the world loads around it, then you land on the ground.", Cheat::Action(Action::TeleportToWaypoint)),
    Item::List(List::SavedSpots),
    Item::List(List::MapSpots),
    Item::Do("Save where I am", "Adds this place to your spots (teleports.ini).", Cheat::SaveSpot(false)),
    Item::Do("Save the waypoint", "Adds the map's waypoint to your spots (teleports.ini).", Cheat::SaveSpot(true)),
];

const WEAPONS: &[Item] = &[
    Item::Do("Give all weapons", "Every weapon, with ammo (lifts the carry limit).", Cheat::Action(Action::GiveAllWeapons)),
    Item::List(List::Weapons),
    Item::Toggle(Toggle::CarryAll),
    Item::Do("Refresh lists", "Reads the game's vehicle, weapon, weather and wardrobe lists again.", Cheat::RefreshCatalogs),
];

const WARDROBE: &[Item] = &[
    Item::List(List::Outfits),
    Item::List(List::Clothes),
    Item::Do("Refresh lists", "Reads the wardrobe of the character you play now.", Cheat::RefreshCatalogs),
];

const PAGES: [(&str, &[Item]); 6] = [
    ("Player", PLAYER),
    ("Vehicle", VEHICLE),
    ("World", WORLD),
    ("Teleport", TELEPORTS),
    ("Weapons", WEAPONS),
    ("Wardrobe", WARDROBE),
];

const CASH: [u32; 5] = [1_000, 10_000, 100_000, 1_000_000, 10_000_000];
const TIME_SCALES: [f32; 6] = [0.25, 0.5, 1.0, 1.5, 2.0, 3.0];
const GRAVITIES: [(&str, f32); 4] = [("Normal", -9.8), ("Moon", -1.62), ("Zero-G", 0.0), ("Reverse", 9.8)];

/// A list opened from a row: its entries, cursor and first shown.
struct Open {
    list: List,
    at: usize,
    top: usize,
}

struct State {
    open: bool,
    page: usize,
    cursor: [usize; PAGES.len()],
    top: [usize; PAGES.len()],
    list: Option<Open>,
    /// Per [`Pick`]: the value chosen.
    picks: [usize; 5],
    weather_lock: bool,
    held: u32,
    repeat: Option<(u32, Instant)>,
    swallow: bool,
    shown: Option<Instant>,
}

static STATE: Mutex<State> = Mutex::new(State {
    open: false,
    page: 0,
    cursor: [0; PAGES.len()],
    top: [0; PAGES.len()],
    list: None,
    // 12:00, 1.0x, normal gravity.
    picks: [0, 0, 12, 2, 0],
    weather_lock: false,
    held: 0,
    repeat: None,
    swallow: false,
    shown: None,
});

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the panel is shown (the mouse then turns nothing).
pub fn is_open() -> bool {
    super::enabled() && state().open
}

/// The panel's share of a poll of the input: `held`, the actions held now
/// (with [`TOGGLE`] for F1 and [`TELEPORT`] for F6), and whether anything at
/// all is pressed. True if the title is to get no input from this poll.
pub fn input(held: u32, anything: bool) -> bool {
    if !super::enabled() {
        return false;
    }
    let mut s = state();
    let pressed = held & !s.held;
    s.held = held;
    if pressed & TELEPORT != 0 {
        feed::request_cheat(Cheat::Action(Action::TeleportToWaypoint));
    }
    if pressed & TOGGLE != 0 {
        if s.open {
            close(&mut s);
        } else {
            s.open = true;
            s.swallow = false;
            show(&mut s);
        }
        return true;
    }
    if !s.open {
        if s.swallow && anything {
            return true;
        }
        s.swallow = false;
        return false;
    }
    let now = Instant::now();
    let mut act = pressed;
    match s.repeat {
        _ if pressed & DIRECTIONS != 0 => {
            let d = pressed & DIRECTIONS;
            s.repeat = Some((d & d.wrapping_neg(), now + REPEAT_AFTER));
        }
        Some((d, _)) if held & d == 0 => s.repeat = None,
        Some((d, at)) if now >= at => {
            act |= d;
            s.repeat = Some((d, now + REPEAT_EVERY));
        }
        _ => {}
    }
    if act & !TELEPORT != 0 {
        act_on(&mut s, act);
    }
    if s.open && (act != 0 || s.shown.is_none_or(|t| now.duration_since(t) >= REDRAW_EVERY)) {
        show(&mut s);
    }
    true
}

fn close(s: &mut State) {
    s.open = false;
    s.list = None;
    s.repeat = None;
    s.swallow = true;
    s.shown = None;
    overlay::hide();
}

/// Moves `at` (and `top`, to keep it in view) through `n` entries.
fn step(at: &mut usize, top: &mut usize, n: usize, act: u32) {
    if n == 0 {
        *at = 0;
        *top = 0;
        return;
    }
    let page = VISIBLE - 1;
    if act & UP != 0 {
        *at = (*at + n - 1) % n;
    } else if act & DOWN != 0 {
        *at = (*at + 1) % n;
    } else if act & PREV_PAGE != 0 {
        *at = at.saturating_sub(page);
    } else if act & NEXT_PAGE != 0 {
        *at = (*at + page).min(n - 1);
    }
    *at = (*at).min(n - 1);
    if *at < *top {
        *top = *at;
    } else if *at >= *top + VISIBLE {
        *top = *at + 1 - VISIBLE;
    }
}

fn act_on(s: &mut State, act: u32) {
    if let Some(open) = s.list.as_mut() {
        let entries = entries(open.list);
        if act & BACK != 0 || act & LEFT != 0 {
            s.list = None;
        } else if act & CONFIRM != 0 || act & RIGHT != 0 {
            if let Some(e) = entries.get(open.at) {
                feed::request_cheat(e.cheat);
            }
        } else {
            step(&mut open.at, &mut open.top, entries.len(), act);
        }
        return;
    }
    let page = s.page;
    let items = PAGES[page].1;
    let at = s.cursor[page].min(items.len() - 1);
    let item = items[at];
    if act & BACK != 0 {
        close(s);
        return;
    }
    if let Item::Pick(p) = item
        && act & (LEFT | RIGHT) != 0
    {
        let n = pick_count(p);
        if n > 0 {
            let v = &mut s.picks[p as usize];
            *v = if act & LEFT != 0 { (*v + n - 1) % n } else { (*v + 1) % n };
        }
        return;
    }
    if act & (LEFT | PREV_PAGE) != 0 && act & (UP | DOWN) == 0 {
        s.page = (page + PAGES.len() - 1) % PAGES.len();
        return;
    }
    if act & (RIGHT | NEXT_PAGE) != 0 && act & (UP | DOWN) == 0 {
        s.page = (page + 1) % PAGES.len();
        return;
    }
    if act & CONFIRM != 0 {
        match item {
            Item::Toggle(t) => feed::request_cheat(Cheat::Toggle(t, !feed::toggle(t))),
            Item::Flag(Flag::WeatherLock) => {
                s.weather_lock = !s.weather_lock;
                let w = feed::weathers();
                if !w.entries.is_empty() {
                    feed::request_cheat(Cheat::SetWeather { index: w.current_to, lock: s.weather_lock });
                }
            }
            Item::Flag(f) => {
                if let Some(c) = flag_cheat(f, !flag_on(s, f)) {
                    feed::request_cheat(c);
                }
            }
            Item::Do(_, _, c) => feed::request_cheat(c),
            Item::Pick(p) => {
                if let Some(c) = pick_cheat(s, p) {
                    feed::request_cheat(c);
                }
            }
            Item::List(l) => s.list = Some(Open { list: l, at: 0, top: 0 }),
        }
        return;
    }
    let (mut at, mut top) = (s.cursor[page], s.top[page]);
    step(&mut at, &mut top, items.len(), act & (UP | DOWN));
    s.cursor[page] = at;
    s.top[page] = top;
}

fn flag_on(s: &State, f: Flag) -> bool {
    match f {
        Flag::NeverWanted => feed::never_wanted(),
        Flag::VehicleGod => feed::vehicle_god_mode(),
        Flag::FreezeTime => feed::freeze_time(),
        Flag::RevealMap => feed::reveal_map(),
        Flag::WeatherLock => s.weather_lock,
    }
}

fn flag_cheat(f: Flag, on: bool) -> Option<Cheat> {
    Some(match f {
        Flag::NeverWanted => Cheat::NeverWanted(on),
        Flag::VehicleGod => Cheat::VehicleGodMode(on),
        Flag::FreezeTime => Cheat::FreezeTime(on),
        Flag::RevealMap => Cheat::RevealMap(on),
        Flag::WeatherLock => return None,
    })
}

fn flag_text(f: Flag) -> (&'static str, &'static str) {
    match f {
        Flag::NeverWanted => ("Never wanted", "The wanted level kept at zero."),
        Flag::VehicleGod => ("Vehicle god mode", "Your vehicle kept repaired."),
        Flag::FreezeTime => ("Freeze time", "The clock stops."),
        Flag::RevealMap => ("Reveal map", "The whole map uncovered, on the pause map and the minimap."),
        Flag::WeatherLock => ("Lock weather", "The weather set here stays (applies to the weather now, and to the next one set)."),
    }
}

fn pick_count(p: Pick) -> usize {
    match p {
        Pick::Cash => CASH.len(),
        Pick::Weather => feed::weathers().entries.len(),
        Pick::Hour => 24,
        Pick::TimeScale => TIME_SCALES.len(),
        Pick::Gravity => GRAVITIES.len(),
    }
}

fn pick_cheat(s: &State, p: Pick) -> Option<Cheat> {
    let v = s.picks[p as usize];
    Some(match p {
        Pick::Cash => Cheat::GiveCash(CASH[v.min(CASH.len() - 1)]),
        Pick::Weather => {
            let w = feed::weathers();
            Cheat::SetWeather { index: w.entries.get(v)?.index, lock: s.weather_lock }
        }
        Pick::Hour => Cheat::SetTime { hour: v.min(23) as u8, minute: 0 },
        Pick::TimeScale => Cheat::SetTimeScale(TIME_SCALES[v.min(TIME_SCALES.len() - 1)].to_bits()),
        Pick::Gravity => Cheat::SetGravity(GRAVITIES[v.min(GRAVITIES.len() - 1)].1.to_bits()),
    })
}

fn pick_text(p: Pick) -> (&'static str, &'static str) {
    match p {
        Pick::Cash => ("Give cash", "Straight into your wallet; Left/Right choose the amount."),
        Pick::Weather => ("Set weather", "Left/Right choose, Enter sets it (Lock weather keeps it)."),
        Pick::Hour => ("Set time", "Left/Right choose the hour, Enter sets the clock."),
        Pick::TimeScale => ("Game speed", "How fast the whole world runs; Enter sets it."),
        Pick::Gravity => ("Gravity", "Left/Right choose, Enter sets it."),
    }
}

fn pick_value(s: &State, p: Pick) -> String {
    let v = s.picks[p as usize];
    match p {
        Pick::Cash => {
            let n = CASH[v.min(CASH.len() - 1)].to_string();
            let mut out = String::new();
            for (i, c) in n.chars().enumerate() {
                if i > 0 && (n.len() - i) % 3 == 0 {
                    out.push(',');
                }
                out.push(c);
            }
            format!("${out}")
        }
        Pick::Weather => feed::weathers().entries.get(v).map_or_else(|| "(not read yet)".to_owned(), |e| e.name.clone()),
        Pick::Hour => format!("{:02}:00", v.min(23)),
        Pick::TimeScale => format!("{}x", TIME_SCALES[v.min(TIME_SCALES.len() - 1)]),
        Pick::Gravity => GRAVITIES[v.min(GRAVITIES.len() - 1)].0.to_owned(),
    }
}

fn list_text(l: List) -> (&'static str, &'static str) {
    match l {
        List::Vehicles => ("Spawn vehicle", "Any vehicle of the game's list; you are seated in it."),
        List::Weapons => ("Give weapon", "One weapon with 250 rounds."),
        List::SavedSpots => ("My spots", "The places you saved (teleports.ini); Enter teleports there."),
        List::MapSpots => ("Map spots", "Places found all over the map; Enter teleports there."),
        List::Outfits => ("Outfits", "Whole outfits of the character you play now."),
        List::Clothes => ("Clothes", "Single clothing items of the character you play now."),
    }
}

/// A row of an opened list.
struct Entry {
    label: String,
    right: String,
    cheat: Cheat,
}

fn entries(l: List) -> Vec<Entry> {
    let e = |label: String, right: String, cheat: Cheat| Entry { label, right, cheat };
    match l {
        List::Vehicles => {
            let mut v: Vec<Entry> = feed::vehicles()
                .into_iter()
                .map(|v| e(v.display_label(), v.class_name.clone(), Cheat::SpawnVehicle { hash: v.hash, warp_in: true }))
                .collect();
            v.sort_by(|a, b| a.label.to_lowercase().cmp(&b.label.to_lowercase()));
            v
        }
        List::Weapons => {
            let listed = feed::listed_weapons();
            if listed.is_empty() {
                feed::weapons()
                    .into_iter()
                    .map(|w| e(w.name, w.category, Cheat::GiveWeapon { hash: w.hash, equip: true }))
                    .collect()
            } else {
                listed.into_iter().map(|w| e(w.name, w.group, Cheat::GiveListedWeapon(w.hash))).collect()
            }
        }
        List::SavedSpots => feed::saved_spots()
            .into_iter()
            .map(|p| e(p.name, format!("({}, {})", p.x, p.y), Cheat::TeleportTo(p.x, p.y)))
            .collect(),
        List::MapSpots => feed::map_spots()
            .into_iter()
            .map(|p| e(p.name, format!("({}, {})", p.x, p.y), Cheat::TeleportTo(p.x, p.y)))
            .collect(),
        List::Outfits => feed::clothing()
            .outfits
            .into_iter()
            .map(|c| e(c.name, c.category, Cheat::EquipClothing { hash: c.hash, is_outfit: true }))
            .collect(),
        List::Clothes => feed::clothing()
            .items
            .into_iter()
            .map(|c| e(c.name, c.category, Cheat::EquipClothing { hash: c.hash, is_outfit: false }))
            .collect(),
    }
}

/// The cheat a list's entries make (its kind).
fn list_kind(l: List) -> Cheat {
    match l {
        List::Vehicles => Cheat::SpawnVehicle { hash: 0, warp_in: true },
        List::Weapons => Cheat::GiveListedWeapon(0),
        List::SavedSpots | List::MapSpots => Cheat::TeleportTo(0, 0),
        List::Outfits | List::Clothes => Cheat::EquipClothing { hash: 0, is_outfit: false },
    }
}

/// The cheat a row makes, for whether it is offered.
fn item_kind(s: &State, item: Item) -> Option<Cheat> {
    match item {
        Item::Toggle(t) => Some(Cheat::Toggle(t, true)),
        Item::Flag(Flag::WeatherLock) => Some(Cheat::SetWeather { index: 0, lock: true }),
        Item::Flag(f) => flag_cheat(f, true),
        Item::Do(_, _, c) => Some(c),
        Item::Pick(Pick::Weather) => Some(Cheat::SetWeather { index: 0, lock: false }),
        Item::Pick(p) => pick_cheat(s, p),
        Item::List(l) => Some(list_kind(l)),
    }
}

/// Whether the trainer offers `cheat` (`Err`: why not).
fn offered(cheat: Cheat) -> Result<(), String> {
    match feed::cheats().each {
        None => Err("Not checked yet: the game's code is compared once it has loaded.".to_owned()),
        Some(each) => each
            .into_iter()
            .find(|e| e.0 == cheat.kind())
            .map_or_else(|| Err("Not offered.".to_owned()), |e| e.1),
    }
}

/// The newest outcome, while it is fresh.
fn last_outcome() -> Option<(Outcome, String)> {
    feed::cheats()
        .done
        .into_iter()
        .filter(|d| d.3.elapsed() < OUTCOME_FOR)
        .max_by_key(|d| d.3)
        .map(|d| (d.1, format!("{}: {}", d.0.label(), d.2)))
}

fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
    Span { column, text: text.into(), tone }
}

fn row(band: Band, spans: Vec<Span>) -> Row {
    Row { band, spans }
}

fn rule() -> Row {
    row(Band::Rule, Vec::new())
}

/// At most `width` characters of `text`.
fn cut(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        text.to_owned()
    } else {
        let mut t: String = text.chars().take(width.saturating_sub(1)).collect();
        t.push('~');
        t
    }
}

/// Words of `text` in lines of at most `width` characters.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().expect("one line at least");
        if line.is_empty() {
            line.push_str(word);
        } else if line.chars().count() + 1 + word.chars().count() <= width {
            line.push(' ');
            line.push_str(word);
        } else {
            lines.push(word.to_owned());
        }
    }
    lines
}

fn show(s: &mut State) {
    s.shown = Some(Instant::now());
    let mut rows = Vec::new();
    // The title and the page tabs.
    let mut title = vec![span(1, "SAS Trainer", Tone::Heading)];
    let tabs: u16 = PAGES.iter().map(|p| p.0.len() as u16 + 3).sum();
    let mut column = (COLUMNS - 1).saturating_sub(tabs);
    for (i, (name, _)) in PAGES.iter().enumerate() {
        let (text, tone) = if i == s.page { (format!("[{name}]"), Tone::Value) } else { (format!(" {name} "), Tone::Dim) };
        let w = text.len() as u16 + 1;
        title.push(span(column, text, tone));
        column += w;
    }
    rows.push(row(Band::Title, title));
    let (about, kind, count_line);
    if let Some(open) = s.list.as_ref() {
        let list = entries(open.list);
        let (name, text) = list_text(open.list);
        count_line = format!("{name}: {}/{}", (open.at + 1).min(list.len()), list.len());
        rows.push(row(Band::Plain, vec![span(1, count_line.clone(), Tone::Dim)]));
        rows.push(rule());
        for slot in 0..VISIBLE {
            let Some(e) = list.get(open.top + slot) else {
                if slot == 0 && list.is_empty() {
                    rows.push(row(
                        Band::Plain,
                        vec![span(LABEL_AT, "Nothing yet: read from the game once you are in the world (Refresh lists).", Tone::Dim)],
                    ));
                } else {
                    rows.push(row(Band::Plain, Vec::new()));
                }
                continue;
            };
            let selected = open.top + slot == open.at;
            rows.push(row(
                if selected { Band::Selected } else { Band::Plain },
                vec![
                    span(LABEL_AT, cut(&e.label, (VALUE_AT - LABEL_AT - 2) as usize), if selected { Tone::Heading } else { Tone::Text }),
                    span(VALUE_AT, cut(&e.right, (COLUMNS - VALUE_AT - 1) as usize), Tone::Dim),
                ],
            ));
        }
        about = text.to_owned();
        kind = Some(list_kind(open.list));
    } else {
        let items = PAGES[s.page].1;
        let at = s.cursor[s.page].min(items.len() - 1);
        let top = s.top[s.page];
        count_line = format!("{}/{}", at + 1, items.len());
        rows.push(row(Band::Plain, vec![span(1, "F1 close   F6 teleport to waypoint", Tone::Dim), span(COLUMNS - 8, count_line.clone(), Tone::Dim)]));
        rows.push(rule());
        for slot in 0..VISIBLE {
            let Some(&item) = items.get(top + slot) else {
                rows.push(row(Band::Plain, Vec::new()));
                continue;
            };
            let selected = top + slot == at;
            let ok = item_kind(s, item).is_none_or(|c| offered(c).is_ok());
            let label_tone = if !ok { Tone::Dim } else if selected { Tone::Heading } else { Tone::Text };
            let (label, value, value_tone) = match item {
                Item::Toggle(t) => {
                    let on = feed::toggle(t);
                    (t.label().to_owned(), if on { "ON" } else { "off" }.to_owned(), if on { Tone::Now } else { Tone::Dim })
                }
                Item::Flag(f) => {
                    let on = flag_on(s, f);
                    (flag_text(f).0.to_owned(), if on { "ON" } else { "off" }.to_owned(), if on { Tone::Now } else { Tone::Dim })
                }
                Item::Do(label, _, _) => (label.to_owned(), String::new(), Tone::Dim),
                Item::Pick(p) => (pick_text(p).0.to_owned(), format!("< {} >", pick_value(s, p)), Tone::Value),
                Item::List(l) => (list_text(l).0.to_owned(), "Enter: open list >".to_owned(), Tone::Dim),
            };
            rows.push(row(
                if selected { Band::Selected } else { Band::Plain },
                vec![span(LABEL_AT, label, label_tone), span(VALUE_AT, value, value_tone)],
            ));
        }
        let item = items[at];
        about = match item {
            Item::Toggle(t) => t.hint().to_owned(),
            Item::Flag(f) => flag_text(f).1.to_owned(),
            Item::Do(_, about, _) => about.to_owned(),
            Item::Pick(p) => pick_text(p).1.to_owned(),
            Item::List(l) => list_text(l).1.to_owned(),
        };
        kind = item_kind(s, item);
    }
    rows.push(rule());
    let mut lines = wrap(&about, (COLUMNS - 2) as usize);
    lines.resize(ABOUT_ROWS, String::new());
    for line in lines.into_iter().take(ABOUT_ROWS) {
        rows.push(row(Band::Plain, vec![span(1, line, Tone::Text)]));
    }
    // Why the selected row is not offered, else the newest outcome.
    let status = match kind.map(offered) {
        Some(Err(why)) => Some((Tone::Fixed, format!("Not offered: {why}"))),
        _ => last_outcome().map(|(o, text)| {
            let tone = match o {
                Outcome::Applied => Tone::Now,
                Outcome::Waiting => Tone::Later,
                Outcome::Refused => Tone::Fixed,
            };
            (tone, text)
        }),
    };
    let (tone, status) = status.unwrap_or((Tone::Dim, String::new()));
    rows.push(row(Band::Plain, vec![span(1, cut(&status, (COLUMNS - 2) as usize), tone)]));
    rows.push(rule());
    let hints = if s.list.is_some() {
        "Up/Down move   PgUp/PgDn jump   Enter do it   Esc/Left back   F1 hide"
    } else {
        "Up/Down move   Enter do   Left/Right value or page   Tab page   Esc close"
    };
    rows.push(row(Band::Plain, vec![span(1, hints, Tone::Dim)]));
    overlay::show(Panel { columns: COLUMNS, rows });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_fits_and_has_rows() {
        for (name, items) in PAGES {
            assert!(!items.is_empty(), "{name}");
            assert!(items.len() <= VISIBLE * 2, "{name}");
        }
        let tabs: u16 = PAGES.iter().map(|p| p.0.len() as u16 + 3).sum();
        assert!(tabs + 14 < COLUMNS);
    }

    #[test]
    fn steps_wrap_and_stay_in_view() {
        let (mut at, mut top) = (0, 0);
        step(&mut at, &mut top, 30, UP);
        assert_eq!((at, top), (29, 29 + 1 - VISIBLE));
        step(&mut at, &mut top, 30, DOWN);
        assert_eq!(at, 0);
        assert_eq!(top, 0);
        step(&mut at, &mut top, 0, DOWN);
        assert_eq!((at, top), (0, 0));
    }

    #[test]
    fn cash_reads_with_commas() {
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let was = s.picks[Pick::Cash as usize];
        s.picks[Pick::Cash as usize] = 3;
        assert_eq!(pick_value(&s, Pick::Cash), "$1,000,000");
        s.picks[Pick::Cash as usize] = was;
    }
}
