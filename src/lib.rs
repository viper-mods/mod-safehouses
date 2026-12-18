//! Safehouses: use the story safehouses, motels, enterable houses, and Chapter 4 Hotel (Suite 701)
//! as your own.
//!
//! Features:
//! - **Sprint Indoors** (ON by default): sprint, jump and mantle inside safehouses, hotels,
//!   apartments (the Pegassi Towers Residence too), and interiors instead of a forced slow walk.
//! - **Instant Hotel Lobby <-> Room Fast Travel** (ON by default): skip elevators and stairs
//!   between hotel/apartment lobbies and upstairs rooms — built-in for Chapter 4 Hotel (Suite 701
//!   <-> Ground Floor Lobby) plus linkable on any built-in or custom safehouse!
//! - **Sleep & Save**, **Wardrobe** (3 persistent outfit slots + live clothes editor), **Heal &
//!   Ammo Refill**, **Clear Interior NPCs**, **Map Blips**, and **Driveway Vehicle Persistence**.
//! - **Launcher Settings UI** (`viper_safehouses.ui.html`) synced with
//!   `mods/viper-safehouses/settings.toml`.
//!
//! Console commands: `safe_list`, `safe_sleep`, `safe_go name`, `safe_heal`, `safe_clear`,
//! `safe_suite`, `safe_lobby`, `safe_warp`, `safe_sprint [on|off]`.

#![cfg_attr(not(test), no_std)]
#![cfg_attr(test, allow(dead_code))]

extern crate alloc;

mod config;
mod fast_travel;
mod indoor_sprint;

use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::RefCell;

use viper::appearance::{Item, Outfit};
use viper::controls;
use viper::menu::{Event, Menu, MenuHandler, Page, Row};
use viper::{Args, Blip, BlipType, Error, Flow, Game, Key, Mod, Model, Result, Vec3};

use config::Config;
use fast_travel::{
    LobbyRoomLink, PendingSettle, WarpTrigger, FLOOR_SETTLE_WINDOW_MS, HOTEL_ELEVATOR_B,
    HOTEL_LOBBY_ID, HOTEL_SUITE_701, HOTEL_SUITE_ID, WARP_COOLDOWN_MS,
};
use indoor_sprint::IndoorSprintState;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Interiors the game has for safehouses, motels and houses (interior position, not the door).
const BUILT_IN: &[(&str, &str, f32, f32, f32)] = &[
    (HOTEL_SUITE_ID, "Ch.4 Hotel - Suite 701", HOTEL_SUITE_701.x, HOTEL_SUITE_701.y, HOTEL_SUITE_701.z),
    (HOTEL_LOBBY_ID, "Ch.4 Hotel - Lobby", HOTEL_ELEVATOR_B.x, HOTEL_ELEVATOR_B.y, HOTEL_ELEVATOR_B.z),
    ("jason_house", "Jason's House", -2351.63, -5522.83, 8.42),
    ("watson_bay_1", "Watson Bay Safehouse", -2202.06, -5238.58, 3.50),
    ("watson_bay_2", "Watson Bay Safehouse (2)", -4582.70, -2945.79, 2.40),
    ("raul_houseboat", "Raul's Houseboat", -785.47, -1984.69, 1.31),
    ("kingfishers", "Kingfishers Stilt House", 79.04, -3049.01, 2.40),
    ("lake_view", "Lake View Cabin", -2019.21, 7045.94, 41.80),
    ("abandoned_cabin", "Abandoned Cabin", -4536.23, -2379.90, 2.92),
    ("winery_house", "Hillside Winery House", -3866.96, 5318.86, 56.51),
    ("ardler", "Ardler House", 1438.60, 2111.10, 5.00),
    ("calder", "Calder House", 1840.19, 347.09, 3.90),
    ("private_res", "Private Residence", -773.90, 1138.60, 3.10),
    ("house_ky34", "Residential House (Key Lento)", -2214.50, -5454.20, 3.60),
    ("house_ss42", "Residential House (Southside)", -1356.46, -726.73, 4.48),
    ("house_tw2", "Residential House (west coast)", -2799.80, -3328.70, 4.60),
    ("house_tw5", "Residential House (north)", -1419.20, 2989.10, 14.80),
    ("big_day", "Big Day Motel", -2787.20, 4519.99, 24.24),
    ("grayson", "Grayson Motel", -4238.50, 7337.77, 51.92),
    ("manatee", "Manatee Motel", -3018.10, -4118.74, 2.90),
    ("plaza_island", "Plaza Island Motel", -5151.67, -3125.22, 3.90),
    ("starlet", "Starlet Motel", -5338.86, 3504.67, 67.00),
    ("sunlite", "Sunlite Motel", 1914.70, 415.46, 7.72),
    ("sunrise", "Sunrise Motel", -947.42, -930.32, 3.20),
    ("velvet_palm", "Velvet Palm Motel", -1139.60, -971.80, 2.40),
];

const SLEEP_NEAR_HOUSE: f32 = 30.0;
const SLEEP_NEAR_BED: f32 = 3.0;
const DRIVEWAY_NEAR: f32 = 60.0;
const RESPAWN_RADIUS: f32 = 120.0;
const LEAVE_RADIUS: f32 = 250.0;
const CLEAR_NPC_RADIUS: f32 = 25.0;
const CLEAR_NPC_MAX_DZ: f32 = 4.0;
const SLEEP_HOURS: u32 = 8;

const PAGE_MAIN: u32 = 1;
const PAGE_HOUSE: u32 = 2;
const PAGE_WARDROBE: u32 = 3;
const PAGE_CLOTHES: u32 = 4;
const PAGE_HOTEL_TRAVEL: u32 = 5;

// Main page rows before the house list.
const ROW_SLEEP: usize = 0;
const ROW_WARDROBE: usize = 1;
const ROW_HEAL: usize = 2;
const ROW_CLEAR_NPCS: usize = 3;
const ROW_INSTANT_WARP: usize = 4;
const ROW_HOTEL_TRAVEL: usize = 5;
const ROW_SPRINT_INDOORS: usize = 6;
const ROW_HOTEL_FT_TOGGLE: usize = 7;
const ROW_PROMPTS: usize = 8;
const ROW_BLIPS: usize = 9;
const ROW_PARK: usize = 10;
const ROW_BED: usize = 11;
const ROW_ADD: usize = 12;
const ROW_LOG: usize = 13;
const ROW_HOUSES: usize = 14;

// House page rows.
const H_CLAIM: usize = 0;
const H_GO: usize = 1;
const H_WAYPOINT: usize = 2;
const H_SET_LOBBY: usize = 3;
const H_CLEAR_LOBBY: usize = 4;
const H_CLEAR_CAR: usize = 5;
const H_CLEAR_BED: usize = 6;
const H_REMOVE: usize = 7;

// Hotel & Lobby Fast Travel subpage rows.
const HT_CH4_SUITE: usize = 0;
const HT_CH4_LOBBY: usize = 1;
const HT_LINK_NEAREST: usize = 2;
const HT_CUSTOM_START: usize = 3;

// Wardrobe page rows.
const W_CLOTHES: usize = 0;
const W_SAVE_1: usize = 1;
const W_WEAR_1: usize = 2;
const W_SAVE_2: usize = 3;
const W_WEAR_2: usize = 4;
const W_SAVE_3: usize = 5;
const W_WEAR_3: usize = 6;

#[derive(Clone)]
struct House {
    id: String,
    name: String,
    at: Vec3,
    custom: bool,
}

#[derive(Clone, Copy)]
struct Driveway {
    model: u64,
    at: Vec3,
    heading: f32,
}

struct State {
    cfg: Config,
    sprint: IndoorSprintState,
    /// Houses shown on the main page, in row order (nearest first when the page was built).
    listed: Vec<House>,
    /// Custom lobby<->room links shown on the Hotel Fast Travel page.
    listed_links: Vec<LobbyRoomLink>,
    /// The house whose page is open.
    open: Option<House>,
    /// Blips we placed, so they can be removed.
    blips: Vec<Blip>,
    /// Driveway cars spawned this visit, by house id (true = already put back this visit).
    visited: Vec<(String, bool)>,
    /// Whether the Safehouses menu is currently open.
    menu_open: bool,
    /// Currently active proximity warp trigger key (for HUD prompt management).
    active_trigger_key: Option<String>,
    /// Edge-detection state for the polled Keyboard E / Controller Context interact inputs.
    interact_was_down: bool,
    /// Timestamp (ms) of the last proximity warp to prevent bounce-back.
    last_warp_ms: u64,
    /// Active post-warp interior floor settle guard.
    pending_settle: Option<PendingSettle>,
    /// Snapshot of what the player wore when opening the Clothes subpage.
    wardrobe_before: Option<Outfit>,
    /// Items currently listed on the Clothes subpage.
    wardrobe_items: Vec<Item>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            cfg: Config::default(),
            sprint: IndoorSprintState::default(),
            listed: Vec::new(),
            listed_links: Vec::new(),
            open: None,
            blips: Vec::new(),
            visited: Vec::new(),
            menu_open: false,
            active_trigger_key: None,
            interact_was_down: false,
            last_warp_ms: 0,
            pending_settle: None,
            wardrobe_before: None,
            wardrobe_items: Vec::new(),
        }
    }
}

type Shared = Rc<RefCell<State>>;

#[cfg(not(test))]
viper::register!(register);

fn register(m: &mut Mod) {
    m.author("VIper").description(
        "Claim safehouses, motels, houses & Ch.4 Hotel Suite 701: sprint indoors, instant lobby <-> room fast travel, sleep & save, wardrobe, heal/refill, NPC clearing, driveway cars",
    );
    let state: Shared = Rc::new(RefCell::new(State::default()));

    let s = state.clone();
    m.on_start(move |g| {
        let added = import_file(g);
        let cfg = Config::load(g);
        {
            let mut st = s.borrow_mut();
            st.cfg = cfg;
            indoor_sprint::init(&mut st.sprint, cfg.sprint_indoors);
        }
        let st_snap = s.borrow().sprint;
        viper::log!(
            "safehouses: v{} ready ({} house(s), {} claimed{}, sprint_indoors={}, sprint_sig={}, sprint_hook={}, sprint_shared={}, interior_gates={}/4 ({} left to another mod), hotel_ft={}, prompts={})",
            VERSION,
            houses(g).len(),
            houses(g).iter().filter(|h| owned(g, &h.id)).count(),
            if added > 0 { format!(", {added} added from houses.txt") } else { String::new() },
            cfg.sprint_indoors,
            st_snap.sig_ok,
            st_snap.hook_owned,
            st_snap.hook_shared_with_other_mod,
            st_snap.gates_installed,
            st_snap.gates_taken,
            cfg.hotel_fast_travel,
            cfg.lobby_auto_prompt,
        );
        refresh_blips(g, &s);

        let s_drive = s.clone();
        g.every(2000, move |g| {
            driveway_tick(g, &s_drive);
            Ok(Flow::Continue)
        });

        let s_tick = s.clone();
        g.every(30, move |g| {
            fast_tick(g, &s_tick);
            Ok(Flow::Continue)
        });

        Ok(())
    });

    let s = state.clone();
    m.on_unload(move |g| {
        clear_blips(g, &s);
        let mut st = s.borrow_mut();
        indoor_sprint::shutdown(&mut st.sprint);
        if st.active_trigger_key.take().is_some() {
            let _ = g.clear_help_text();
        }
        st.pending_settle = None;
        if let Some(o) = st.wardrobe_before.take() {
            o.release(g);
        }
        st.wardrobe_items.clear();
        Ok(())
    });

    let s_interact = state.clone();
    m.action("hotel_interact", Key::E, move |g| {
        try_proximity_warp(g, &s_interact, "Key::E");
        Ok(())
    });

    // Optional rebindable hotkeys (unbound by default so they never collide with other mods).
    {
        let s_warp = state.clone();
        m.unbound_action("hotel_lobby_room_warp", move |g| {
            trigger_contextual_warp(g, &s_warp, "hotkey")
        });
    }
    {
        let s_sprint = state.clone();
        m.unbound_action("toggle_sprint_indoors", move |g| {
            let next = !s_sprint.borrow().cfg.sprint_indoors;
            set_sprint_indoors(g, &s_sprint, next)?;
            g.notify(if next {
                "Safehouses: Sprint Indoors ON"
            } else {
                "Safehouses: Sprint Indoors OFF (vanilla indoor walk)"
            })
        });
    }

    // The launcher gives the menu a free key; F9 applies only when it has none.
    m.menu(Key::F9, SafeMenu { state: state.clone() });

    m.command("safe_list", "the houses and which are claimed", |g, _| {
        let list: Vec<String> = houses(g)
            .into_iter()
            .map(|h| format!("{}{}", h.name, if owned(g, &h.id) { " (claimed)" } else { "" }))
            .collect();
        Ok(Args::new().with(list.join(", ")))
    });
    m.command("safe_sleep", "sleep & save at a claimed house nearby", |g, _| {
        sleep(g)?;
        Ok(Args::new().with("slept"))
    });
    m.command("safe_heal", "heal to full health and refill all weapon ammo", |g, _| {
        heal_and_refill(g)?;
        Ok(Args::new().with("healed"))
    });
    m.command("safe_clear", "clear interior NPCs on your floor", |g, _| {
        let n = clear_interior_npcs(g)?;
        Ok(Args::new().with(format!("cleared {n} NPCs")))
    });
    {
        let s_suite = state.clone();
        m.command("safe_suite", "warp inside Ch.4 Hotel Suite 701", move |g, _| {
            warp_player(g, &s_suite, HOTEL_SUITE_701, "Warped to Ch.4 Hotel - Suite 701", "safe_suite")?;
            Ok(Args::new().with("at Ch.4 Hotel - Suite 701"))
        });
    }
    {
        let s_lobby = state.clone();
        m.command("safe_lobby", "instant-warp to Ch.4 Hotel Lobby", move |g, _| {
            warp_player(g, &s_lobby, HOTEL_ELEVATOR_B, "Warped down to Ch.4 Hotel - Lobby", "safe_lobby")?;
            Ok(Args::new().with("at Ch.4 Hotel - Lobby"))
        });
    }
    {
        let s_warp = state.clone();
        m.command("safe_warp", "instant contextual Lobby <-> Room fast travel", move |g, _| {
            trigger_contextual_warp(g, &s_warp, "safe_warp")?;
            Ok(Args::new().with("warped"))
        });
    }
    {
        let s_sprint = state.clone();
        m.command("safe_sprint", "toggle or set Sprint Indoors (on|off)", move |g, a| {
            let next = a
                .str(0)
                .and_then(config::parse_bool_arg)
                .unwrap_or_else(|| !s_sprint.borrow().cfg.sprint_indoors);
            set_sprint_indoors(g, &s_sprint, next)?;
            let st = s_sprint.borrow().sprint;
            Ok(Args::new().with(format!(
                "sprint_indoors={} hook_owned={} interior_gates={}/4 bypass_hits={} gate_hits={} ticks_lifted={}",
                next,
                st.hook_owned,
                st.gates_installed,
                indoor_sprint::hook_bypass_count(),
                indoor_sprint::gate_hit_count(),
                st.ticks_lifted
            )))
        });
    }
    {
        let s_go = state.clone();
        m.command("safe_go", "name: teleport to a house", move |g, a| {
            let want = a.str(0).ok_or(Error::InvalidArgument("safe_go name"))?.to_lowercase();
            let h = houses(g)
                .into_iter()
                .find(|h| h.id == want || h.name.to_lowercase().contains(&want))
                .ok_or(Error::NotFound)?;
            warp_player(g, &s_go, h.at, &format!("At {}", h.name), "safe_go")?;
            Ok(Args::new().with(format!("at {}", h.name)))
        });
    }
}

// ---- data ------------------------------------------------------------------------------------

fn houses(g: &Game) -> Vec<House> {
    let mut out: Vec<House> = BUILT_IN
        .iter()
        .map(|&(id, name, x, y, z)| House {
            id: id.to_string(),
            name: name.to_string(),
            at: Vec3::new(x, y, z),
            custom: false,
        })
        .collect();
    for (id, v) in g.store().with_prefix("house.") {
        let mut w = v.splitn(4, ' ');
        let (Some(x), Some(y), Some(z)) = (w.next(), w.next(), w.next()) else { continue };
        let (Ok(x), Ok(y), Ok(z)) = (x.parse::<f32>(), y.parse::<f32>(), z.parse::<f32>()) else { continue };
        let name = w.next().unwrap_or(&id).to_string();
        out.push(House { id, name, at: Vec3::new(x, y, z), custom: true });
    }
    out
}

fn custom_lobby_links(g: &Game) -> Vec<LobbyRoomLink> {
    let mut links = Vec::new();
    for h in houses(g) {
        if h.id == HOTEL_SUITE_ID || h.id == HOTEL_LOBBY_ID {
            continue;
        }
        if let Some(lobby) = fast_travel::custom_lobby(g, &h.id) {
            links.push(LobbyRoomLink {
                house_id: h.id,
                building_name: h.name,
                lobby,
                room: h.at,
            });
        }
    }
    links
}

fn owned(g: &Game, id: &str) -> bool {
    g.store().get_bool(&format!("owned.{id}")).unwrap_or(id == HOTEL_SUITE_ID)
}

fn bed(g: &Game, id: &str) -> Option<Vec3> {
    g.store().get_vec3(&format!("bed.{id}"))
}

fn driveway(g: &Game, id: &str) -> Option<Driveway> {
    let v = g.store().get(&format!("drive.{id}"))?;
    let w: Vec<&str> = v.split_whitespace().collect();
    let [m, x, y, z, h] = w[..] else { return None };
    let model = u64::from_str_radix(m.trim_start_matches("0x"), 16).ok()?;
    Some(Driveway {
        model,
        at: Vec3::new(x.parse().ok()?, y.parse().ok()?, z.parse().ok()?),
        heading: h.parse().ok()?,
    })
}

fn nearest_owned(g: &Game, at: Vec3, radius: f32) -> Option<House> {
    nearest(g, at, radius, true)
}

fn nearest(g: &Game, at: Vec3, radius: f32, only_owned: bool) -> Option<House> {
    houses(g)
        .into_iter()
        .filter(|h| !only_owned || owned(g, &h.id))
        .map(|h| (h.at.distance(at), h))
        .filter(|(d, _)| *d <= radius)
        .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(core::cmp::Ordering::Equal))
        .map(|(_, h)| h)
}

fn slug(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .collect();
    let s = s.trim_matches('_').to_string();
    if s.is_empty() { "house".to_string() } else { s }
}

fn add_custom(g: &Game, name: &str, at: Vec3) -> Result<String> {
    let base = format!("custom_{}", slug(name));
    let have = houses(g);
    let id = (1..)
        .map(|i| if i == 1 { base.clone() } else { format!("{base}_{i}") })
        .find(|id| !have.iter().any(|h| &h.id == id))
        .unwrap_or(base);
    g.store().set(&format!("house.{id}"), format!("{:.2} {:.2} {:.2} {}", at.x, at.y, at.z, name))?;
    Ok(id)
}

/// Adds the houses in `houses.txt` (`name x y z`, name without spaces or with `_`) not known yet.
fn import_file(g: &Game) -> usize {
    let Ok(text) = g.read_mod_text("houses.txt") else { return 0 };
    let known = houses(g);
    let mut added = 0;
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let w: Vec<&str> = line.split_whitespace().collect();
        if w.len() < 4 {
            continue;
        }
        let n = w.len();
        let (Ok(x), Ok(y), Ok(z)) = (w[n - 3].parse::<f32>(), w[n - 2].parse::<f32>(), w[n - 1].parse::<f32>()) else { continue };
        let name = w[..n - 3].join(" ").replace('_', " ");
        let at = Vec3::new(x, y, z);
        if known.iter().any(|h| h.at.distance(at) < 5.0) {
            continue;
        }
        if add_custom(g, &name, at).is_ok() {
            added += 1;
        }
    }
    added
}

// ---- settings helpers ------------------------------------------------------------------------

fn set_sprint_indoors(g: &Game, s: &Shared, on: bool) -> Result<()> {
    let cfg = {
        let mut st = s.borrow_mut();
        st.cfg.sprint_indoors = on;
        indoor_sprint::set_enabled(on, &mut st.sprint);
        st.cfg
    };
    let _ = cfg.save(g);
    viper::log!(
        "safehouses: sprint_indoors={} (hook_owned={}, bypass_hits={}, ticks_lifted={})",
        on,
        s.borrow().sprint.hook_owned,
        indoor_sprint::hook_bypass_count(),
        s.borrow().sprint.ticks_lifted,
    );
    Ok(())
}

// ---- wardrobe persistence --------------------------------------------------------------------

fn outfit_slot_items(g: &Game, slot: u8) -> Vec<Item> {
    let Some(raw) = g.store().get(&format!("outfit.slot{slot}")) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for entry in raw.split(',').filter(|s| !s.is_empty()) {
        let Some((h, v)) = entry.split_once(':') else { continue };
        let (Ok(hash), Ok(variant)) = (u32::from_str_radix(h, 16), u32::from_str_radix(v, 16)) else {
            continue;
        };
        items.push(Item { hash, variant });
    }
    items
}

fn save_outfit_slot(g: &Game, slot: u8) -> Result<()> {
    let me = g.player()?;
    let o = Outfit::of(g, &me)?;
    let items = o.items(g);
    o.release(g);
    if items.is_empty() {
        return Err(Error::Refused("no outfit items found on player"));
    }
    let encoded: Vec<String> = items.iter().map(|i| format!("{:x}:{:x}", i.hash, i.variant)).collect();
    g.store().set(&format!("outfit.slot{slot}"), encoded.join(","))?;
    viper::log!("safehouses: saved outfit slot {slot} ({} items)", items.len());
    g.notify(&format!("Saved outfit to Wardrobe Slot {slot} ({} items)", items.len()))
}

fn wear_outfit_slot(g: &Game, slot: u8) -> Result<()> {
    let items = outfit_slot_items(g, slot);
    if items.is_empty() {
        return g.notify(&format!("Wardrobe Slot {slot} is empty (save an outfit first)"));
    }
    let me = g.player()?;
    let o = Outfit::new(g)?;
    for item in items {
        let _ = o.add(g, item);
    }
    if o.items(g).is_empty() {
        o.release(g);
        return Err(Error::Refused("saved outfit items don't fit this character"));
    }
    let msg = format!("Wearing Wardrobe Slot {slot}");
    let res = o.apply(g, &me, move |g, r| {
        o.release(g);
        match r {
            Ok(()) => g.notify(&msg),
            Err(e) => g.notify(&format!("Wardrobe error: {e}")),
        }
    });
    if res.is_err() {
        o.release(g);
    }
    res
}

// ---- actions -----------------------------------------------------------------------------------

fn sleep(g: &Game) -> Result<()> {
    let me = g.player()?;
    if me.vehicle()?.is_some() {
        return Err(Error::Refused("get out of the vehicle to sleep"));
    }
    let here = me.position()?;
    let house = nearest_owned(g, here, SLEEP_NEAR_HOUSE)
        .or_else(|| {
            houses(g)
                .into_iter()
                .find(|h| owned(g, &h.id) && bed(g, &h.id).is_some_and(|b| b.distance(here) <= SLEEP_NEAR_BED))
        })
        .ok_or(Error::Refused("no claimed safehouse here (claim one in the menu)"))?;
    let (h, m) = g.clock();
    g.set_clock((h + SLEEP_HOURS) % 24, m)?;
    let _ = me.heal();
    let saved = viper::stats::autosave(g);
    viper::log!(
        "safehouses: slept at {} ({h:02}:{m:02} -> {:02}:{m:02}), save {}",
        house.name,
        (h + SLEEP_HOURS) % 24,
        if saved.is_ok() { "started" } else { "refused" }
    );
    g.notify(&match saved {
        Ok(()) => format!("Slept at {}. Game saved.", house.name),
        Err(_) => format!("Slept at {}. The game can't save right now.", house.name),
    })
}

fn heal_and_refill(g: &Game) -> Result<()> {
    let me = g.player()?;
    let _ = me.heal();
    let mut refilled = 0u32;
    for w in g.weapons() {
        let w = w.weapon;
        if w == viper::weapons::HANDS || me.has_weapon(w) != Ok(true) {
            continue;
        }
        if let (Ok(max), Ok(Some(_))) = (me.max_ammo(w), me.ammo_type(w)) {
            if me.set_ammo(w, max).is_ok() {
                refilled += 1;
            }
        }
    }
    if let Ok(Some(w)) = me.weapon_in_hand() {
        let _ = me.fill_clip(w);
    }
    viper::log!("safehouses: healed player & refilled {refilled} weapon(s)");
    g.notify(&format!("Healed & refilled {refilled} weapon(s)"))
}

fn clear_interior_npcs(g: &Game) -> Result<u32> {
    let me = g.player()?;
    let here = me.position()?;
    let mut removed = 0u32;
    for ped in g.nearby_peds(CLEAR_NPC_RADIUS)? {
        let Ok(pos) = ped.position() else { continue };
        if (pos.z - here.z).abs() > CLEAR_NPC_MAX_DZ {
            continue;
        }
        if ped.delete().is_ok() {
            removed += 1;
        }
    }
    viper::log!("safehouses: cleared {removed} interior NPC(s)");
    let _ = g.notify(&if removed == 0 {
        "No interior NPCs nearby".to_string()
    } else {
        format!("Cleared {removed} interior NPC(s)")
    });
    Ok(removed)
}

fn park_here(g: &Game) -> Result<()> {
    let me = g.player()?;
    let car = me.vehicle()?.ok_or(Error::Refused("drive the car you want to keep onto the spot first"))?;
    let at = car.position()?;
    let house = nearest_owned(g, at, DRIVEWAY_NEAR).ok_or(Error::Refused("no claimed safehouse within 60 m"))?;
    let model = car.model()?.hash();
    let heading = car.heading()?;
    g.store().set(&format!("drive.{}", house.id), format!("{model:x} {:.2} {:.2} {:.2} {heading:.4}", at.x, at.y, at.z))?;
    viper::log!("safehouses: driveway car for {}: model {model:#x} at ({:.2}, {:.2}, {:.2}) heading {heading:.3}", house.name, at.x, at.y, at.z);
    g.notify(&format!("This car now stays at {}", house.name))
}

fn record_bed(g: &Game) -> Result<()> {
    let at = g.player()?.position()?;
    let house = nearest_owned(g, at, DRIVEWAY_NEAR).ok_or(Error::Refused("no claimed safehouse within 60 m"))?;
    g.store().set_vec3(&format!("bed.{}", house.id), at)?;
    viper::log!("safehouses: bed for {} at ({:.2}, {:.2}, {:.2})", house.name, at.x, at.y, at.z);
    g.notify(&format!("Bed recorded for {}", house.name))
}

fn link_lobby_for_nearest(g: &Game) -> Result<()> {
    let at = g.player()?.position()?;
    let house = nearest(g, at, 120.0, false)
        .filter(|h| h.id != HOTEL_SUITE_ID && h.id != HOTEL_LOBBY_ID)
        .ok_or(Error::Refused("no safehouse within 120 m to link a lobby entrance"))?;
    fast_travel::set_custom_lobby(g, &house.id, at)?;
    viper::log!(
        "safehouses: linked lobby for {} ({}) at ({:.2}, {:.2}, {:.2})",
        house.name,
        house.id,
        at.x,
        at.y,
        at.z
    );
    g.notify(&format!("Linked lobby entrance for {}", house.name))
}

fn log_coordinates(g: &Game) -> Result<()> {
    viper::log!("safehouses: ---- houses.txt (custom houses) ----");
    for h in houses(g).iter().filter(|h| h.custom) {
        viper::log!("{} {:.2} {:.2} {:.2}", h.name.replace(' ', "_"), h.at.x, h.at.y, h.at.z);
    }
    viper::log!("safehouses: ---- beds, lobbies and driveways ----");
    for h in houses(g) {
        if let Some(b) = bed(g, &h.id) {
            viper::log!("bed {} {:.2} {:.2} {:.2}", h.name.replace(' ', "_"), b.x, b.y, b.z);
        }
        if let Some(l) = fast_travel::custom_lobby(g, &h.id) {
            viper::log!("lobby {} {:.2} {:.2} {:.2}", h.name.replace(' ', "_"), l.x, l.y, l.z);
        }
        if let Some(d) = driveway(g, &h.id) {
            viper::log!("driveway {} {:.2} {:.2} {:.2} heading {:.3}", h.name.replace(' ', "_"), d.at.x, d.at.y, d.at.z, d.heading);
        }
    }
    if let Ok(at) = g.player().and_then(|p| p.position()) {
        viper::log!("safehouses: you are at {:.2} {:.2} {:.2}", at.x, at.y, at.z);
    }
    g.notify("Coordinates written to viper.log")
}

// ---- instant lobby <-> room warps & indoor sprint 30 ms tick ---------------------------------

fn warp_player(g: &Game, s: &Shared, dst: Vec3, msg: &str, trigger: &str) -> Result<()> {
    let me = g.player()?;
    let from = me.position().unwrap_or(dst);
    let _ = g.clear_help_text();
    me.teleport(dst)?;
    let now = g.now_ms();
    {
        let mut st = s.borrow_mut();
        st.last_warp_ms = now;
        st.active_trigger_key = None;
        if st.cfg.floor_settle_guard {
            st.pending_settle = Some(PendingSettle {
                target: dst,
                until_ms: now.saturating_add(FLOOR_SETTLE_WINDOW_MS),
                rescues: 0,
            });
        }
    }
    viper::log!(
        "safehouses: warp via {} ({:.2}, {:.2}, {:.2}) -> ({:.2}, {:.2}, {:.2}): {}",
        trigger,
        from.x,
        from.y,
        from.z,
        dst.x,
        dst.y,
        dst.z,
        msg,
    );
    let _ = g.notify(msg);
    Ok(())
}

fn trigger_contextual_warp(g: &Game, s: &Shared, trigger: &str) -> Result<()> {
    if !s.borrow().cfg.hotel_fast_travel {
        return g.notify("Hotel Lobby <-> Room Fast Travel is OFF (enable in Safehouses menu)");
    }
    let me = g.player()?;
    if me.vehicle()?.is_some() {
        return g.notify("Exit your vehicle to use Lobby <-> Room Fast Travel");
    }
    let here = me.position().ok();
    let links = custom_lobby_links(g);
    let warp = fast_travel::resolve_contextual_warp(here, &links);
    warp_player(g, s, warp.destination, &warp.arrived_msg, trigger)
}

fn try_proximity_warp(g: &Game, s: &Shared, trigger: &str) {
    {
        let st = s.borrow();
        if !st.cfg.proximity_warps_active() || st.menu_open {
            return;
        }
    }
    let Ok(me) = g.player() else { return };
    if me.vehicle().ok().flatten().is_some() {
        return;
    }
    let Ok(here) = me.position() else { return };
    let links = custom_lobby_links(g);
    let Some(t) = fast_travel::detect_warp_trigger(here, &links) else { return };
    let now = g.now_ms();
    if now.saturating_sub(s.borrow().last_warp_ms) < WARP_COOLDOWN_MS {
        return;
    }
    let _ = warp_player(g, s, t.destination, &t.arrived_msg, trigger);
}

fn fast_tick(g: &Game, s: &Shared) {
    let Ok(me) = g.player() else { return };
    let now = g.now_ms();

    // 1. Interior floor settle guard (prevents falling through slowly streaming floors after warp).
    let settle_action = {
        let mut st = s.borrow_mut();
        if let Some(mut p) = st.pending_settle {
            if now > p.until_ms || p.rescues >= 3 {
                st.pending_settle = None;
                None
            } else if let Ok(cur) = me.position() {
                if fast_travel::needs_floor_rescue(cur, p.target) {
                    p.rescues += 1;
                    st.pending_settle = Some(p);
                    Some(p.target)
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        }
    };
    if let Some(target) = settle_action {
        let _ = me.teleport(target);
        viper::log!("safehouses: floor settle guard re-snapped player to ({:.2}, {:.2}, {:.2})", target.x, target.y, target.z);
    }

    // 2. Sprint Indoors upkeep (local player only, conflict-free with Open All Doors).
    let on_foot = me.vehicle().ok().flatten().is_none();
    let in_interior = me.interior().ok().flatten().is_some();
    if on_foot {
        let mut st = s.borrow_mut();
        let enabled = st.cfg.sprint_indoors;
        indoor_sprint::tick(g, &me, in_interior, enabled, &mut st.sprint);
    }

    // 3. Proximity Lobby <-> Room prompts & interact edge detection.
    let prox_active = s.borrow().cfg.proximity_warps_active();
    if !prox_active {
        let mut st = s.borrow_mut();
        if st.active_trigger_key.take().is_some() {
            let _ = g.clear_help_text();
        }
        st.interact_was_down = false;
        return;
    }

    let menu_open = s.borrow().menu_open;
    let here = if on_foot && !menu_open { me.position().ok() } else { None };
    let trigger = here.and_then(|pos| {
        let links = custom_lobby_links(g);
        fast_travel::detect_warp_trigger(pos, &links)
    });

    let key_e_down = viper::host::focused_window().is_some() && viper::host::async_key_down(b'E' as i32);
    let context_down = controls::pressed(g, controls::CONTEXT) || controls::just_pressed(g, controls::CONTEXT);
    let interact_down = key_e_down || context_down;

    let mut do_warp: Option<(WarpTrigger, &'static str)> = None;
    {
        let mut st = s.borrow_mut();
        let in_cooldown = now.saturating_sub(st.last_warp_ms) < WARP_COOLDOWN_MS;
        let prompt_trig = if in_cooldown { None } else { trigger.as_ref() };
        let next_key = prompt_trig.map(|t| t.key.clone());
        if next_key != st.active_trigger_key {
            match prompt_trig {
                Some(t) => {
                    let _ = g.help_text_until_cleared(&t.prompt);
                }
                None => {
                    let _ = g.clear_help_text();
                }
            }
            st.active_trigger_key = next_key;
        }
        if let Some(t) = trigger {
            if interact_down && !st.interact_was_down && !in_cooldown {
                st.last_warp_ms = now;
                st.active_trigger_key = None;
                let src = if key_e_down { "Key::E poll" } else { "INPUT_CONTEXT" };
                do_warp = Some((t, src));
            }
        }
        st.interact_was_down = interact_down;
    }

    if let Some((t, src)) = do_warp {
        let _ = warp_player(g, s, t.destination, &t.arrived_msg, src);
    }
}

// ---- blips and driveway cars -----------------------------------------------------------------------

fn clear_blips(g: &Game, s: &Shared) {
    for b in s.borrow_mut().blips.drain(..) {
        let _ = g.remove_blip(b);
    }
}

fn refresh_blips(g: &Game, s: &Shared) {
    clear_blips(g, s);
    if !s.borrow().cfg.map_blips {
        return;
    }
    for h in houses(g).into_iter().filter(|h| owned(g, &h.id)) {
        match g.add_blip(BlipType::LOCATION, h.at) {
            Ok(b) => {
                let _ = g.set_blip_name(b, &h.name);
                s.borrow_mut().blips.push(b);
            }
            Err(e) => viper::log!("safehouses: no blip for {}: {e:?}", h.name),
        }
    }
}

fn driveway_tick(g: &Game, s: &Shared) {
    let Ok(me) = g.player() else { return };
    let Ok(here) = me.position() else { return };
    for h in houses(g).into_iter().filter(|h| owned(g, &h.id)) {
        let Some(d) = driveway(g, &h.id) else { continue };
        let dist = here.distance(d.at);
        let done = s.borrow().visited.iter().any(|(id, v)| id == &h.id && *v);
        if dist > LEAVE_RADIUS {
            s.borrow_mut().visited.retain(|(id, _)| id != &h.id);
            continue;
        }
        if done || dist > RESPAWN_RADIUS {
            continue;
        }
        let occupied = g
            .nearby_vehicles(RESPAWN_RADIUS + 10.0)
            .map(|vs| vs.iter().any(|v| v.position().is_ok_and(|p| p.distance(d.at) < 4.0)))
            .unwrap_or(false)
            || me.vehicle().ok().flatten().and_then(|v| v.position().ok()).is_some_and(|p| p.distance(d.at) < 4.0);
        if occupied {
            s.borrow_mut().visited.push((h.id.clone(), true));
            continue;
        }
        match g.spawn_vehicle(Model::from_hash(d.model), d.at, d.heading) {
            Ok(_) => {
                viper::log!("safehouses: driveway car back at {}", h.name);
                s.borrow_mut().visited.push((h.id.clone(), true));
            }
            Err(Error::ModelStreaming) => {}
            Err(e) => {
                viper::log!("safehouses: driveway car for {} not spawned: {e:?}", h.name);
                s.borrow_mut().visited.push((h.id.clone(), true));
            }
        }
    }
}

// ---- menu --------------------------------------------------------------------------------------

struct SafeMenu {
    state: Shared,
}

impl SafeMenu {
    fn main_page(&self, g: &Game) -> Page {
        let here = g.player().and_then(|p| p.position()).ok();
        let mut list = houses(g);
        if let Some(h) = here {
            list.sort_by(|a, b| a.at.distance(h).partial_cmp(&b.at.distance(h)).unwrap_or(core::cmp::Ordering::Equal));
        }
        let near = here.and_then(|h| nearest_owned(g, h, SLEEP_NEAR_HOUSE));
        let near_detail = near.as_ref().map_or("not at a claimed house".to_string(), |h| h.name.clone());
        let links = custom_lobby_links(g);
        let ctx_warp = fast_travel::resolve_contextual_warp(here, &links);
        let cfg = self.state.borrow().cfg;

        let mut rows = alloc::vec![
            Row::action("Sleep & save")
                .detail(near_detail.clone())
                .description("Within 30 m of a claimed house (or 3 m of its bed): +8 hours, healed, autosave"),
            Row::submenu("Wardrobe / Outfit")
                .detail(near.as_ref().map_or(String::new(), |h| h.name.clone()))
                .description("Save/wear outfit slots or edit your current clothes"),
            Row::action("Heal & Refill")
                .description("Restore full health and top up ammo for all carried weapons"),
            Row::action("Clear Interior NPCs")
                .description("Remove NPCs inside your current safehouse floor (within 25 m)"),
            Row::action(ctx_warp.menu_label)
                .detail(ctx_warp.menu_detail)
                .description("Instant Lobby <-> Room shortcut (skips elevators & stairs; also bindable in Key Bindings)"),
            Row::submenu("Hotel & Lobby Fast Travel")
                .detail(format!("{} pair(s)", 1 + links.len()))
                .description("Direct jumps between Ch.4 Hotel Lobby & Suite 701 or link a lobby to any safehouse"),
            Row::toggle("Sprint Indoors", cfg.sprint_indoors)
                .description("Sprint, jump and mantle inside safehouses, hotels, and interiors (no forced slow-walk)"),
            Row::toggle("Hotel Lobby <-> Room Fast Travel", cfg.hotel_fast_travel)
                .description("Enable instant elevator-skip fast travel between hotel lobbies and upstairs rooms"),
            Row::toggle("Lobby & Elevator Prompts [E]", cfg.lobby_auto_prompt)
                .description("Show [E] / D-Pad Right warp prompts at Ch.4 Hotel elevators, Suite 701, and linked lobbies"),
            Row::toggle("Map blips for claimed houses", cfg.map_blips),
            Row::action("Park this car here").description("Keeps the car you're in on this spot of the nearest claimed house"),
            Row::action("Record the bed here").description("Stand at the bed of a claimed house"),
            Row::action("Add this spot as a safehouse").description("For houses not in the list; claim it after"),
            Row::action("Log coordinates").description("Writes custom houses, beds, lobbies and driveways to viper.log"),
        ];
        for h in &list {
            let dist = here.map_or(String::new(), |p| format!("{:.1} km", h.at.distance(p) / 1000.0));
            let tag = if owned(g, &h.id) { "claimed  " } else { "" };
            rows.push(Row::submenu(h.name.clone()).detail(format!("{tag}{dist}")));
        }
        self.state.borrow_mut().listed = list;
        Page::new(PAGE_MAIN, format!("Safehouses v{VERSION}"), rows)
    }

    fn hotel_travel_page(&self, g: &Game) -> Page {
        let links = custom_lobby_links(g);
        let mut rows = alloc::vec![
            Row::action("Ch.4 Hotel -> Suite 701 (7th Floor)")
                .detail("Room")
                .description("Instant elevator-skip straight into Chapter 4 Hotel Suite 701"),
            Row::action("Ch.4 Hotel -> Ground Floor Lobby")
                .detail("Lobby")
                .description("Instant elevator-skip down to Chapter 4 Hotel Lobby (Elevator B)"),
            Row::action("Link Lobby Entrance Here (Nearest House)")
                .description("Stand in any motel/apartment lobby within 120 m of a safehouse to pair Lobby <-> Room warps"),
        ];
        for link in &links {
            rows.push(
                Row::action(format!("{} -> Room", link.building_name))
                    .detail("Custom")
                    .description("Instant warp to this safehouse's room"),
            );
            rows.push(
                Row::action(format!("{} -> Lobby", link.building_name))
                    .detail("Custom")
                    .description("Instant warp to this safehouse's linked lobby entrance"),
            );
        }
        self.state.borrow_mut().listed_links = links;
        Page::new(PAGE_HOTEL_TRAVEL, "Hotel & Lobby Fast Travel", rows)
    }

    fn house_page(&self, g: &Game, h: &House) -> Page {
        let car = driveway(g, &h.id);
        let has_lobby = fast_travel::custom_lobby(g, &h.id).is_some();
        let mut rows = alloc::vec![
            Row::toggle("Claimed", owned(g, &h.id)).description("Free: a claimed house gets a blip, sleep & save and a driveway car"),
            Row::action("Go there"),
            Row::action("Set waypoint"),
            Row::action("Link lobby entrance here")
                .detail(if has_lobby { "linked" } else { "none" })
                .description("Pair your current spot as this safehouse's ground-floor lobby for instant Lobby <-> Room warps"),
            Row::action("Forget the lobby link").detail(if has_lobby { "set" } else { "none" }),
            Row::action("Forget the driveway car").detail(if car.is_some() { "set" } else { "none" }),
            Row::action("Forget the bed").detail(if bed(g, &h.id).is_some() { "set" } else { "none" }),
        ];
        if h.custom {
            rows.push(Row::action("Remove this house"));
        }
        self.state.borrow_mut().open = Some(h.clone());
        Page::new(PAGE_HOUSE, h.name.clone(), rows)
    }

    fn wardrobe_page(&self, g: &Game) -> Page {
        let slot_detail = |slot: u8| {
            let n = outfit_slot_items(g, slot).len();
            if n == 0 { "empty".to_string() } else { format!("{n} items") }
        };
        let rows = alloc::vec![
            Row::submenu("Edit current clothes").description("View worn items, take pieces off, or put everything back"),
            Row::action("Save current outfit -> Slot 1").description("Persist what you wear now to Slot 1"),
            Row::action("Wear Outfit Slot 1").detail(slot_detail(1)),
            Row::action("Save current outfit -> Slot 2").description("Persist what you wear now to Slot 2"),
            Row::action("Wear Outfit Slot 2").detail(slot_detail(2)),
            Row::action("Save current outfit -> Slot 3").description("Persist what you wear now to Slot 3"),
            Row::action("Wear Outfit Slot 3").detail(slot_detail(3)),
        ];
        Page::new(PAGE_WARDROBE, "Wardrobe", rows)
    }

    fn clothes_page(&self, g: &Game) -> Result<Page> {
        let me = g.player()?;
        {
            let mut st = self.state.borrow_mut();
            if let Some(o) = st.wardrobe_before.take() {
                o.release(g);
            }
        }
        let now = Outfit::of(g, &me)?;
        let items = now.items(g);
        {
            let mut st = self.state.borrow_mut();
            st.wardrobe_items = items.clone();
            st.wardrobe_before = Some(now);
        }
        let mut rows: Vec<Row> = items
            .iter()
            .map(|i| {
                Row::action(format!("Item {:08X}", i.hash))
                    .detail(format!("style {:08X}", i.variant))
                    .description("Select to take this piece off")
            })
            .collect();
        rows.push(Row::action("Put everything back").description("Restore what you wore when this page opened"));
        Ok(Page::new(PAGE_CLOTHES, "Current Clothes", rows))
    }
}

impl MenuHandler for SafeMenu {
    fn open(&mut self, g: &Game<'_>) -> Result<Page> {
        {
            let mut st = self.state.borrow_mut();
            st.menu_open = true;
            if st.active_trigger_key.take().is_some() {
                let _ = g.clear_help_text();
            }
        }
        Ok(self.main_page(g))
    }

    fn closed(&mut self, g: &Game<'_>) {
        let mut st = self.state.borrow_mut();
        st.menu_open = false;
        if let Some(o) = st.wardrobe_before.take() {
            o.release(g);
        }
        st.wardrobe_items.clear();
    }

    fn event(&mut self, g: &Game<'_>, menu: &mut Menu, event: Event) -> Result<()> {
        match event {
            Event::Toggled { page: PAGE_MAIN, row: ROW_SPRINT_INDOORS, on } => {
                set_sprint_indoors(g, &self.state, on)?;
                let _ = g.notify(if on {
                    "Sprint Indoors: ON"
                } else {
                    "Sprint Indoors: OFF"
                });
            }
            Event::Toggled { page: PAGE_MAIN, row: ROW_HOTEL_FT_TOGGLE, on } => {
                let cfg = {
                    let mut st = self.state.borrow_mut();
                    st.cfg.hotel_fast_travel = on;
                    if !on && st.active_trigger_key.take().is_some() {
                        let _ = g.clear_help_text();
                    }
                    st.cfg
                };
                let _ = cfg.save(g);
            }
            Event::Toggled { page: PAGE_MAIN, row: ROW_PROMPTS, on } => {
                let cfg = {
                    let mut st = self.state.borrow_mut();
                    st.cfg.lobby_auto_prompt = on;
                    if !on && st.active_trigger_key.take().is_some() {
                        let _ = g.clear_help_text();
                    }
                    st.cfg
                };
                let _ = cfg.save(g);
            }
            Event::Toggled { page: PAGE_MAIN, row: ROW_BLIPS, on } => {
                let cfg = {
                    let mut st = self.state.borrow_mut();
                    st.cfg.map_blips = on;
                    st.cfg
                };
                let _ = cfg.save(g);
                refresh_blips(g, &self.state);
            }
            Event::Selected { page: PAGE_MAIN, row } => match row {
                ROW_SLEEP => {
                    menu.close();
                    sleep(g)?;
                }
                ROW_WARDROBE => {
                    menu.push(self.wardrobe_page(g));
                }
                ROW_HEAL => {
                    heal_and_refill(g)?;
                }
                ROW_CLEAR_NPCS => {
                    clear_interior_npcs(g)?;
                }
                ROW_INSTANT_WARP => {
                    menu.close();
                    trigger_contextual_warp(g, &self.state, "menu")?;
                }
                ROW_HOTEL_TRAVEL => {
                    menu.push(self.hotel_travel_page(g));
                }
                ROW_PARK => park_here(g)?,
                ROW_BED => record_bed(g)?,
                ROW_ADD => {
                    let at = g.player()?.position()?;
                    menu.close();
                    let state = self.state.clone();
                    return g.ask_text("Name this safehouse", "My safehouse", move |g, answer| {
                        let Some(name) = answer.map(|a| a.trim().to_string()).filter(|a| !a.is_empty()) else { return Ok(()) };
                        let id = add_custom(g, &name, at)?;
                        g.store().set(&format!("owned.{id}"), true)?;
                        refresh_blips(g, &state);
                        viper::log!("safehouses: added {name} at {:.2} {:.2} {:.2}", at.x, at.y, at.z);
                        g.notify(&format!("{name} added and claimed"))
                    });
                }
                ROW_LOG => log_coordinates(g)?,
                r if r >= ROW_HOUSES => {
                    let h = self.state.borrow().listed.get(r - ROW_HOUSES).cloned();
                    if let Some(h) = h {
                        menu.push(self.house_page(g, &h));
                    }
                }
                _ => {}
            },
            Event::Selected { page: PAGE_HOTEL_TRAVEL, row } => match row {
                HT_CH4_SUITE => {
                    menu.close();
                    warp_player(g, &self.state, HOTEL_SUITE_701, "Warped up to Ch.4 Hotel - Suite 701", "menu_hotel_suite")?;
                }
                HT_CH4_LOBBY => {
                    menu.close();
                    warp_player(g, &self.state, HOTEL_ELEVATOR_B, "Warped down to Ch.4 Hotel - Lobby", "menu_hotel_lobby")?;
                }
                HT_LINK_NEAREST => {
                    link_lobby_for_nearest(g)?;
                    let p = self.hotel_travel_page(g);
                    if let Some(page) = menu.page_mut() {
                        page.set_rows(p.rows);
                    }
                }
                r if r >= HT_CUSTOM_START => {
                    let offset = r - HT_CUSTOM_START;
                    let link_idx = offset / 2;
                    let to_lobby = (offset % 2) == 1;
                    let maybe = self.state.borrow().listed_links.get(link_idx).cloned();
                    if let Some(link) = maybe {
                        menu.close();
                        if to_lobby {
                            warp_player(
                                g,
                                &self.state,
                                link.lobby,
                                &format!("Warped down to {} Lobby", link.building_name),
                                "menu_custom_lobby",
                            )?;
                        } else {
                            warp_player(
                                g,
                                &self.state,
                                link.room,
                                &format!("Warped up to {}", link.building_name),
                                "menu_custom_room",
                            )?;
                        }
                    }
                }
                _ => {}
            },
            Event::Selected { page: PAGE_WARDROBE, row } => match row {
                W_CLOTHES => {
                    menu.push(self.clothes_page(g)?);
                }
                W_SAVE_1 | W_SAVE_2 | W_SAVE_3 => {
                    let slot = match row {
                        W_SAVE_1 => 1,
                        W_SAVE_2 => 2,
                        _ => 3,
                    };
                    save_outfit_slot(g, slot)?;
                    let p = self.wardrobe_page(g);
                    if let Some(page) = menu.page_mut() {
                        page.set_rows(p.rows);
                    }
                }
                W_WEAR_1 | W_WEAR_2 | W_WEAR_3 => {
                    let slot = match row {
                        W_WEAR_1 => 1,
                        W_WEAR_2 => 2,
                        _ => 3,
                    };
                    wear_outfit_slot(g, slot)?;
                }
                _ => {}
            },
            Event::Selected { page: PAGE_CLOTHES, row } => {
                let item = self.state.borrow().wardrobe_items.get(row).copied();
                if let Some(item) = item {
                    let me = g.player()?;
                    let edited = Outfit::of(g, &me)?;
                    if let Err(e) = edited.remove(g, item.hash) {
                        edited.release(g);
                        return Err(e);
                    }
                    let msg = format!("Took off item {:08X}", item.hash);
                    let res = edited.apply(g, &me, move |g, r| {
                        edited.release(g);
                        match r {
                            Ok(()) => g.notify(&msg),
                            Err(e) => g.notify(&format!("Couldn't update clothes: {e}")),
                        }
                    });
                    if res.is_err() {
                        edited.release(g);
                    }
                    res?;
                } else if let Some(before) = self.state.borrow().wardrobe_before {
                    let me = g.player()?;
                    before.apply(g, &me, move |g, r| match r {
                        Ok(()) => g.notify("Put everything back"),
                        Err(e) => g.notify(&format!("Couldn't restore clothes: {e}")),
                    })?;
                }
            }
            Event::Toggled { page: PAGE_HOUSE, row: H_CLAIM, on } => {
                let Some(h) = self.state.borrow().open.clone() else { return Ok(()) };
                g.store().set(&format!("owned.{}", h.id), on)?;
                refresh_blips(g, &self.state);
                g.notify(&if on { format!("{} is yours", h.name) } else { format!("{} released", h.name) })?;
            }
            Event::Selected { page: PAGE_HOUSE, row } => {
                let Some(h) = self.state.borrow().open.clone() else { return Ok(()) };
                match row {
                    H_GO => {
                        menu.close();
                        warp_player(g, &self.state, h.at, &format!("At {}", h.name), "menu_house_go")?;
                    }
                    H_WAYPOINT => {
                        g.set_waypoint(h.at)?;
                        g.notify(&format!("Waypoint set: {}", h.name))?;
                    }
                    H_SET_LOBBY => {
                        let at = g.player()?.position()?;
                        fast_travel::set_custom_lobby(g, &h.id, at)?;
                        g.notify(&format!("Linked lobby entrance for {}", h.name))?;
                        let p = self.house_page(g, &h);
                        if let Some(page) = menu.page_mut() {
                            page.set_rows(p.rows);
                        }
                    }
                    H_CLEAR_LOBBY => {
                        fast_travel::clear_custom_lobby(g, &h.id);
                        let p = self.house_page(g, &h);
                        if let Some(page) = menu.page_mut() {
                            page.set_rows(p.rows);
                        }
                    }
                    H_CLEAR_CAR => {
                        g.store().remove(&format!("drive.{}", h.id));
                        let p = self.house_page(g, &h);
                        if let Some(page) = menu.page_mut() {
                            page.set_rows(p.rows);
                        }
                    }
                    H_CLEAR_BED => {
                        g.store().remove(&format!("bed.{}", h.id));
                        let p = self.house_page(g, &h);
                        if let Some(page) = menu.page_mut() {
                            page.set_rows(p.rows);
                        }
                    }
                    H_REMOVE if h.custom => {
                        for k in ["house", "owned", "bed", "drive", "lobby"] {
                            g.store().remove(&format!("{k}.{}", h.id));
                        }
                        refresh_blips(g, &self.state);
                        menu.close();
                        g.notify(&format!("{} removed", h.name))?;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fast_travel::{
        detect_warp_trigger, needs_floor_rescue, resolve_contextual_warp, LobbyRoomLink,
        TravelDirection, HOTEL_ELEVATOR_A, HOTEL_ELEVATOR_B, HOTEL_HALLWAY_DOOR, HOTEL_SUITE_701,
    };
    use indoor_sprint::{
        clear_motion_cap_bits, clear_sprint_cache_bits, effective_sprint_mask,
        MOTION_LOCO_CAP_MASK, SPRINT_RESTRICT_MASK_BASE,
    };

    #[test]
    fn config_defaults_and_proximity_gating() {
        let mut cfg = Config::default();
        assert!(cfg.sprint_indoors);
        assert!(cfg.hotel_fast_travel);
        assert!(cfg.lobby_auto_prompt);
        assert!(cfg.map_blips);
        assert!(cfg.floor_settle_guard);
        assert!(cfg.proximity_warps_active());

        cfg.lobby_auto_prompt = false;
        assert!(!cfg.proximity_warps_active());

        cfg.lobby_auto_prompt = true;
        cfg.hotel_fast_travel = false;
        assert!(!cfg.proximity_warps_active());
    }

    #[test]
    fn bool_arg_parser_accepts_standard_tokens() {
        assert_eq!(config::parse_bool_arg("on"), Some(true));
        assert_eq!(config::parse_bool_arg("TRUE"), Some(true));
        assert_eq!(config::parse_bool_arg("1"), Some(true));
        assert_eq!(config::parse_bool_arg("off"), Some(false));
        assert_eq!(config::parse_bool_arg("False"), Some(false));
        assert_eq!(config::parse_bool_arg("0"), Some(false));
        assert_eq!(config::parse_bool_arg("maybe"), None);
    }

    #[test]
    fn ch4_hotel_proximity_and_contextual_lobby_room_warps() {
        // Standing at Lobby Elevator A -> triggers warp to Suite 701.
        let trig_a = detect_warp_trigger(HOTEL_ELEVATOR_A, &[]).expect("elevator A trigger");
        assert_eq!(trig_a.destination, HOTEL_SUITE_701);

        // Standing at 7th floor hallway door -> enters Suite 701.
        let trig_hall = detect_warp_trigger(HOTEL_HALLWAY_DOOR, &[]).expect("hallway trigger");
        assert_eq!(trig_hall.destination, HOTEL_SUITE_701);

        // Standing at Suite 701 exit -> warps down to Lobby Elevator B.
        let trig_exit = detect_warp_trigger(HOTEL_SUITE_701, &[]).expect("suite exit trigger");
        assert_eq!(trig_exit.destination, HOTEL_ELEVATOR_B);

        // Anywhere across the hotel lobby (15 m away from elevators, same ground elevation) -> LobbyToRoom.
        let lobby_mid = Vec3::new(1965.0, 1595.0, 4.6);
        let cw_lobby = resolve_contextual_warp(Some(lobby_mid), &[]);
        assert_eq!(cw_lobby.direction, TravelDirection::LobbyToRoom);
        assert_eq!(cw_lobby.destination, HOTEL_SUITE_701);

        // Anywhere inside Suite 701 (10 m away from exit door, 7th floor elevation) -> RoomToLobby.
        let suite_bed = Vec3::new(2009.0, 1592.0, 25.8);
        let cw_suite = resolve_contextual_warp(Some(suite_bed), &[]);
        assert_eq!(cw_suite.direction, TravelDirection::RoomToLobby);
        assert_eq!(cw_suite.destination, HOTEL_ELEVATOR_B);

        // Far across Leonida -> defaults to Ch.4 Suite 701.
        let far = Vec3::new(-2351.0, -5522.0, 8.4);
        let cw_far = resolve_contextual_warp(Some(far), &[]);
        assert_eq!(cw_far.direction, TravelDirection::DefaultToSuite);
        assert_eq!(cw_far.destination, HOTEL_SUITE_701);
    }

    #[test]
    fn custom_lobby_room_links_match_both_directions() {
        let links = alloc::vec![LobbyRoomLink {
            house_id: String::from("sunlite"),
            building_name: String::from("Sunlite Motel"),
            lobby: Vec3::new(1910.0, 410.0, 3.0),
            room: Vec3::new(1914.7, 415.5, 11.5),
        }];

        // At custom lobby -> trigger & contextual warp point to upstairs room.
        let t_up = detect_warp_trigger(Vec3::new(1911.0, 410.5, 3.0), &links).expect("custom lobby trigger");
        assert_eq!(t_up.destination, links[0].room);
        let cw_up = resolve_contextual_warp(Some(Vec3::new(1902.0, 405.0, 3.2)), &links);
        assert_eq!(cw_up.direction, TravelDirection::LobbyToRoom);
        assert_eq!(cw_up.destination, links[0].room);

        // At custom upstairs room -> trigger & contextual warp point down to lobby.
        let t_dn = detect_warp_trigger(Vec3::new(1915.0, 415.0, 11.5), &links).expect("custom room trigger");
        assert_eq!(t_dn.destination, links[0].lobby);
        let cw_dn = resolve_contextual_warp(Some(Vec3::new(1920.0, 418.0, 11.7)), &links);
        assert_eq!(cw_dn.direction, TravelDirection::RoomToLobby);
        assert_eq!(cw_dn.destination, links[0].lobby);
    }

    #[test]
    fn floor_settle_guard_detects_vertical_drop_only() {
        let target = HOTEL_SUITE_701;
        assert!(!needs_floor_rescue(Vec3::new(target.x + 1.0, target.y, target.z - 0.5), target));
        assert!(needs_floor_rescue(Vec3::new(target.x + 0.5, target.y, target.z - 3.0), target));
        assert!(!needs_floor_rescue(Vec3::new(target.x + 20.0, target.y, target.z - 5.0), target));
    }

    #[test]
    fn indoor_sprint_masks_clear_only_locomotion_bits() {
        // Uninitialized engine global (all-ones) falls back safely to verified baseline mask.
        let mask = effective_sprint_mask([u32::MAX, u32::MAX, u32::MAX]);
        assert_eq!(mask, SPRINT_RESTRICT_MASK_BASE);

        // Preserves unrelated weapon restriction bits in w0/w1/w2 while stripping sprint bits.
        let weapon_bits = [0x08C0_0000, 0x0800_8000, 0x0000_0200];
        let combined = [
            weapon_bits[0] | SPRINT_RESTRICT_MASK_BASE[0],
            weapon_bits[1] | SPRINT_RESTRICT_MASK_BASE[1],
            weapon_bits[2] | SPRINT_RESTRICT_MASK_BASE[2],
        ];
        let (cleared, changed) = clear_sprint_cache_bits(combined, mask);
        assert!(changed);
        assert_eq!(cleared, weapon_bits);

        // Motion cap clearing preserves outdoor bits (e.g., bit 21 = 0x0020_0000).
        let outdoor_flag = 0x0020_0000;
        let (next_mot, mot_changed) = clear_motion_cap_bits(outdoor_flag | MOTION_LOCO_CAP_MASK);
        assert!(mot_changed);
        assert_eq!(next_mot, outdoor_flag);
    }
}
