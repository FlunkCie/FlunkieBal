//! The eframe app: state, input, camera, scene building, online glue. Screens live in `ui.rs`.

use crate::arenas::{self, ArenaKey, Env};
use crate::audio::{Audio, Cue};
use crate::game::{self, AMode, Drill, Foot, Game, Mode, Person, Sfx, StatEv, State, ThrowSpec};
use crate::gfx::{DrawList, FrameData, Gfx, Globals, SceneCallback};
use crate::model::Model;
use crate::cine::SpecMode;
use crate::net::{self, FromServer, Input, Net, ToServer};
use crate::save::{self, MatchRec, Save, XpResult};
use crate::scene::{self, hex, Cam, Look, SceneOpts};
use crate::social::Got;
use crate::voice;
use egui::{pos2, vec2, Color32, FontFamily, FontId, Pos2, Rect};
use glam::{vec3, Mat4, Vec3};
use std::collections::HashMap;
use std::sync::Arc;

pub(crate) const MOUSE: u64 = u64::MAX;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum View {
    Menu,
    Club,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Screen {
    Home,
    Play,
    Playing,
    Paused,
    Over,
    TrainOver,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Sheet {
    None,
    Profile,
    Stats,
    Progress,
    Train,
    Settings,
    Friends,
    /// log in or sign up (the web version)
    Account,
    /// tell us what went wrong
    Bug,
    /// hats for coins
    Shop,
    /// the top players
    Board,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PlayStep {
    Choose,
    Cpu,
    Hot,
    Online,
    /// a tournament on your own: picking its size, then its bracket between matches
    Tourney,
}

/// Which in-match menu is open.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MatchMenu {
    None,
    Chat,
    Emotes,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum CtlKind {
    Drink(usize),
    Pad(usize, Foot),
    Sneak,
    Qm,
    Emote,
    /// cinematic camera on/off
    Cine,
    /// AR on/off
    Ar,
    /// AR: move the match by hand (and, while moving it, put it down)
    ArMove,
    /// AR, moving it: back to life-size round you
    ArStand,
    /// AR: the camera's picture or the arena round you
    ArView,
}
#[derive(Clone, Copy)]
pub(crate) struct Ctl {
    pub kind: CtlKind,
    pub rect: Rect,
    pub round: bool,
}

pub(crate) struct Flick {
    pub pts: Vec<(f64, Pos2)>,
    pub cur: Pos2,
    pub s: Pos2,
    pub prev_ang: Option<f32>,
    /// how far the finger has turned, all told (radians): the ball turns with it as you circle
    pub acc: f32,
    /// the ball's spin, about −1…1 (the way the finger circles): circling spins it up, a little more each
    /// turn and more the quicker you go; the other way slows it down; left alone it runs down (`SPIN_FADE`)
    pub spin: f32,
    pub spin_vis: f32,
}
/// How long each arena stays behind the main menu, and the sweep to the next one takes (seconds).
pub(crate) const MENU_HOLD: f32 = 5.0;
pub(crate) const MENU_STING: f32 = 1.1;
/// TV graphics: a sweep between the cinematic camera's shots, and the match-up card at kick-off (seconds).
pub(crate) const CUT_SWEEP: f32 = 0.6;
/// The kick-off: the match-up card and the camera's tour (`game::KICKOFF`, while play holds), then the HUD
/// slides in (`hud_in`) until `INTRO_DUR`.
pub(crate) const INTRO_DUR: f32 = 4.6;
/// How long (seconds) the camera stays your own after your throw, before cinematic mode cuts away.
const OWN_FOLLOW: f32 = 1.3;
/// How long (seconds) the camera stays where you aimed from after your throw, so you see the ball go,
/// before it pulls back to follow it.
const OWN_HOLD: f32 = 1.1;
/// Spin a full turn of circling adds (two quick turns: about full spin).
pub(crate) const SPIN_PER_TURN: f32 = 0.42;
/// How long spin takes to run down to a third, left alone (seconds).
pub(crate) const SPIN_FADE: f32 = 1.4;
/// From this much spin on, a throw is a curveball (its bend is noticeable, and a hit with it counts extra).
pub(crate) const SPIN_CURVE: f32 = game::CURVE_MIN;

pub(crate) enum PressUse {
    Flick,
    Drink(usize),
    /// AR: a tap that puts the match down, unless it moves (then it's a drag, from where it was last)
    ArTap(Pos2),
    ArDrag(Pos2),
    Other,
}

pub(crate) struct Bubble {
    pub t: usize,
    pub i: usize,
    pub msg: usize,
    /// a typed message instead of quick message `msg`
    pub text: Option<String>,
    pub life: f32,
}
impl Bubble {
    pub fn say(&self) -> &str {
        self.text.as_deref().unwrap_or(voice::QM[self.msg % voice::QM.len()])
    }
    /// how long it's up: long enough to read
    pub fn dur(&self) -> f32 {
        self.text.as_ref().map_or(2.6, |t| (2.4 + t.chars().count() as f32 * 0.06).min(7.0))
    }
}

/// Something earned (or lost), shown one after another with an animation of its own (`ui::rewards`).
#[derive(Clone, Debug)]
pub(crate) enum Reward {
    /// coins: how many (negative: lost), and how many you have now
    Coins { n: i64, total: u32 },
    Xp { n: u32 },
    Mmr { mmr: i32, delta: i32 },
}
/// How long each reward shows.
pub(crate) const REWARD_DUR: f32 = 2.6;

/// Running tallies for the stats page while a match is on.
#[derive(Default)]
pub(crate) struct StatsCur {
    pub rec: MatchRec,
    pub team: Option<usize>,
    pub t0: f64,
    pub last_mine: bool,
    pub run_start: f64,
    pub prev: [f32; 3],
}

/// The 3D render scales dynamic resolution goes between.
const SCALE_STEPS: [f32; 6] = [0.45, 0.55, 0.65, 0.75, 0.875, 1.0];

pub struct FlunkiApp {
    pub(crate) game: Game,
    pub(crate) model: Arc<Model>,
    pub(crate) audio: Audio,
    /// the sheet open last frame (a new one slides up with a swish)
    last_sheet: Sheet,
    pub(crate) envs: HashMap<&'static str, Env>,
    pub(crate) save: Save,
    pub(crate) view: View,
    pub(crate) screen: Screen,
    pub(crate) sheet: Sheet,
    pub(crate) step: PlayStep,
    pub(crate) arena: ArenaKey,
    /// a different arena every match (`save.arena` "random"): picked as each one starts
    pub(crate) arena_random: bool,
    pub(crate) match_arena: ArenaKey,
    pub(crate) last_shown: ArenaKey,
    pub(crate) cam_pos: Vec3,
    pub(crate) cam_look: Vec3,
    pub(crate) cam_snap: bool,
    pub(crate) cam: Cam,
    pub(crate) flick: Option<Flick>,
    /// when you last threw (the camera stays yours a moment after: `OWN_FOLLOW`)
    thrown_at: f64,
    /// online: when and where you last told the room your aim (`ToServer::Aim`)
    aim_sent: (f64, Vec3),
    /// online: someone else's aim (who, where, when), and where their hand is shown, eased after it
    remote_aim: Option<(u32, Vec3, f64)>,
    remote_hand: Vec3,
    pub(crate) presses: Vec<(u64, PressUse)>,
    pub(crate) touch_seen: bool,
    pub(crate) aim_ball: Vec3,
    /// how long you've been aiming (-1: not): the ball glides from the hand to where it's aimed from
    aim_t: f32,
    pub(crate) ring_r: f32,
    pub(crate) banner: Option<(game::Banner, f32)>,
    pub(crate) ref_mouth: Vec3,
    pub(crate) ref_tip: Vec3,
    pub(crate) heads: [[Vec3; 3]; 2],
    pub(crate) space_down: bool,
    pub(crate) hint: Option<(String, f32)>,
    pub(crate) time: f64,
    /// the last frame's draw list, handed to the renderer; taken back (once the renderer let go of it)
    /// so its vectors are reused instead of growing new ones every frame
    frame_data: Option<Arc<FrameData>>,
    pub(crate) cam_override: Option<(Vec3, Vec3)>,
    /// who the game's own players are this match (`scene::random_look`)
    pub(crate) look_seed: u64,
    /// something from the shop on your player, to see how it looks before buying it
    pub(crate) try_on: Option<u8>,
    /// the shop: which tab, whose clothes, the card that's open, trying it on, the pictures
    pub(crate) shop_tab: usize,
    pub(crate) shop_body: u8,
    pub(crate) shop_pick: Option<u8>,
    pub(crate) shop_trying: bool,
    pub(crate) shop_tex: Vec<egui::TextureHandle>,
    pub(crate) hub_person: Person,
    pub(crate) hub_cheer: f32,
    pub(crate) last_xp: Option<XpResult>,
    pub(crate) stats_cur: Option<StatsCur>,
    pub(crate) train_res: Option<(Drill, f32, String, bool, Option<f32>)>,
    pub(crate) train_over_t: f32,
    pub(crate) over_t: f32,
    /// the match is over and its results are coming: how long since (the coins, XP and rating play
    /// first, over the winners celebrating, then the results panel)
    over_wait: Option<f32>,
    pub(crate) lock_note: Option<(String, f32)>,
    /// news from the FlunkCie that came while the game is on screen: title, text, seconds left
    pub(crate) news: Option<(String, String, f32)>,
    pub(crate) menu: MatchMenu,
    frames: u32,
    t0: f64,
    pub(crate) qm_sent: f64,
    pub(crate) emote_sent: f64,
    pub(crate) bubbles: Vec<Bubble>,
    /// rewards waiting to be shown, the first one showing (with what for, and how long it has been up)
    pub(crate) rewards: std::collections::VecDeque<(Reward, String, f32)>,
    /// cinematic mode: the camera films the match behind the menu, no buttons (`cine`)
    pub(crate) cine: Option<crate::cine::Cine>,
    /// AR: you on your player's spot, life-size, through the phone's camera (`ar`)
    pub(crate) ar: Option<crate::ar::Ar>,
    /// AR: the whole screen, which the camera's picture fills (where touches land in it)
    ar_screen: Rect,
    /// a spectator's camera (`cine::Spect`)
    pub(crate) spect: crate::cine::Spect,
    /// dust from running feet (`dust`)
    dust: crate::dust::Dust,
    pub(crate) qm_muted: bool,
    /// the room chat's text field
    pub(crate) chat_in: String,
    chat_sent: f64,
    /// put the keyboard in the chat field (enter on a computer opens the chat)
    pub(crate) chat_focus: bool,
    /// the lobby's tab: chat, bets, the match (`ui::LOBBY_TABS`)
    pub(crate) lobby_tab: u8,
    /// the profile sheet's tab (`ui::PROFILE_TABS`)
    pub(crate) profile_tab: u8,
    /// the host's tournament pick in the lobby (0: an ordinary match), and offline the size picked
    pub(crate) tourney_pick: u8,
    /// the size picked for a tournament on your own
    pub(crate) otourney_size: u8,
    /// the flash-deal window whose ad on the main menu was closed
    pub(crate) ad_closed: u64,
    /// the main menu's arena behind it, a new one every few seconds (`menu_turn`), and where in that it is
    pub(crate) menu_arena: ArenaKey,
    menu_t: f32,
    /// keep this frame's picture (the arena changes the next), and change it the next frame
    menu_capture: bool,
    /// TV graphics: a sweep from the kept picture to the new one going on (seconds into it), and keeping
    /// this frame for one (the cinematic camera cuts next frame)
    sweep: Option<f32>,
    sweep_capture: bool,
    /// TV graphics: the match-up card at kick-off, seconds since (negative: none)
    pub(crate) intro_t: f32,
    menu_swap: bool,
    /// a new arena has come up since the main menu showed (its name slides in)
    menu_seen: bool,
    /// a tournament on your own: the bracket, and the difficulty it started at
    pub(crate) otourney: Option<(net::Tourney, usize)>,
    /// when the open matches were last asked for (the online screen keeps the list fresh)
    pub(crate) list_t: f64,
    /// where the open in-match menu (chat, emotes) is: a tap anywhere else closes it
    pub(crate) menu_rect: Rect,
    /// patch notes to show: everything newer than this build (the one played here last)
    pub(crate) patch_from: Option<u32>,
    pub(crate) cpu_qm: Option<(usize, f32)>,
    pub(crate) reset_armed: f32,
    pub(crate) net: Option<Net>,
    pub(crate) social: crate::social::Social,
    pub(crate) net_err: String,
    /// the connection is kept open all the time: when to try again after it went, and how often it has
    net_retry: (f64, u32),
    pub(crate) code_in: String,
    /// the bet the host picks for an online match (coins each), and the leaderboard on show
    pub(crate) stake: u32,
    /// the kind of bet the host puts on the table (`net::BET_*`), and the side bet amount picked
    pub(crate) bet_kind: u8,
    pub(crate) side_amt: u32,
    pub(crate) board: u8,
    /// someone tapped on the leaderboard: their numbers, and a friend request from there
    pub(crate) board_pick: Option<net::BoardRow>,
    pub(crate) name_edit: String,
    pub(crate) screen_rect: Rect,
    /// safe area (top, right, bottom, left) kept clear of the notch and the home bar
    pub(crate) safe: [f32; 4],
    pub(crate) safe_t: f64,
    /// test hook: walk the clubhouse player round in a circle at this speed
    pub(crate) lab_speed: f32,
    pub(crate) lab_ang: f32,
    pub(crate) lab_mode: String,
    /// Test hook: mesh kinds left out of the picture (performance checks).
    pub(crate) hide_meshes: Vec<u8>,
    pub(crate) fps_dt: f32,
    pub(crate) render_scale: f32,
    /// the refresh rate asked of the screen (Android), so it's asked again only when the setting changes
    #[cfg(target_os = "android")]
    fps_asked: Option<bool>,
    pub(crate) scale_lock: bool,
    /// dynamic resolution: how long it's been too slow and fast enough, and no step up before this
    scale_wait: (f32, f32),
    scale_up_after: f64,
    /// how long it's been too slow at the lowest render scale: the graphics level the game picked
    /// itself (`Settings.quality_picked` false) then goes down one
    quality_slow: f32,
    /// test hook: no egui animations
    no_anim: bool,
    /// the pixel density and banner size the fonts were laid out for up front (`ui::warm_fonts`)
    warmed: (f32, f32),
    /// a camera flight through the clubhouse door: (elapsed, from position, from look, into the hall?)
    pub(crate) fly: Option<(f32, Vec3, Vec3, bool)>,
    /// where we were last frame, to close menus when you move on
    pub(crate) last_nav: (Screen, View, PlayStep, Sheet),
    /// the login form
    pub(crate) login_user: String,
    pub(crate) login_pass: String,
    /// progression: last sent to the server, when, and whether the server's copy has been seen yet
    prog_sent: String,
    prog_t: f64,
    prog_synced: bool,
    /// what the phone's background check was last told (server, code, secret, on), and when we last
    /// looked for a tapped notification
    notes_told: (String, String, String, bool),
    open_t: f64,
    /// the game asked for notifications by itself this time (once, a little after startup)
    notify_asked: bool,
    /// a newer build: how getting it goes (Android, `android::update_state`), when it was last read,
    /// and which newest build the server named was last looked into, when
    update_state: String,
    update_t: f64,
    update_check: (u32, f64),
    /// the web: the build of the page that's served now, once asked (`version.json`)
    served: Option<u32>,
    /// the bug report being written
    pub(crate) bug_text: String,
    /// a room from an invite link, joined once we may play online
    pending_join: Option<String>,
}

impl FlunkiApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let t0 = now_ms();
        // the moon's ground, on a thread of its own while the models load
        crate::moon::prepare();
        let adapter = cc.wgpu_render_state.as_ref().map(|rs| rs.adapter.get_info());
        let model = Arc::new(Model::load(&[include_bytes!("../assets/people_m.glb"), include_bytes!("../assets/people_f.glb")], include_bytes!("../assets/people.png")).expect("person model"));
        if let Some(rs) = cc.wgpu_render_state.as_ref() {
            // a GPU validation error (browsers differ in what they accept) costs a frame, not the game
            rs.device.on_uncaptured_error(std::sync::Arc::new(|e: egui_wgpu::wgpu::Error| {
                log_str(&format!("gpu error: {e}"));
            }));
            let nature = crate::nature::Nature::load(include_bytes!("../assets/nature.glb"), include_bytes!("../assets/nature.png")).expect("nature models");
            let gfx = Gfx::new(rs, &model, &nature);
            rs.renderer.write().callback_resources.insert(gfx);
        }
        log_str(&format!("startup: model and renderer {:.0} ms", now_ms() - t0));
        crate::ui::setup_style(&cc.egui_ctx);
        let seed = (now_ms() * 1000.0) as u64 ^ 0x9e37_79b9;
        let mut game = Game::new(seed);
        game.to_menu();
        // every place is built up front so switching never stalls
        let mut envs = HashMap::new();
        for k in [ArenaKey::Vondel, ArenaKey::Roof, ArenaKey::Cafe, ArenaKey::Club, ArenaKey::Krakau, ArenaKey::Moon, ArenaKey::Hub] {
            envs.insert(k.env_id(), arenas::build(k));
        }
        log_str(&format!("startup: places built at {:.0} ms", now_ms() - t0));
        let mut save = Save::load();
        if !save.settings.quality_picked {
            if let Some(info) = &adapter {
                save.settings.quality = auto_quality(info);
                log_str(&format!("graphics: {} for {:?} {} ({:?})", save.settings.quality().name, info.backend, info.name, info.device_type));
            }
        }
        // a new build on a device that played an older one: say what's new, once
        let mut patch_from = None;
        if save.seen_build < flunkiebal_core::proto::APP_BUILD {
            let played = save.seen_build > 0 || save.logged_in() || save.xp > 0 || !save.matches.is_empty() || save.tut_done;
            if played {
                patch_from = Some(save.seen_build);
            }
            save.seen_build = flunkiebal_core::proto::APP_BUILD;
            save.store();
        }
        let arena = ArenaKey::from_id(&save.arena);
        let mut app = FlunkiApp {
            game,
            model,
            audio: Audio::new(),
            envs,
            name_edit: save.profile.name.clone(),
            arena: if save.unlocked(save::Unlock::Arena(arena.id())) { arena } else { ArenaKey::Vondel },
            arena_random: save.arena == "random",
            save,
            view: View::Menu,
            screen: Screen::Home,
            sheet: Sheet::None,
            step: PlayStep::Choose,
            match_arena: ArenaKey::Vondel,
            last_shown: ArenaKey::Vondel,
            cam_pos: vec3(0.0, 6.0, 14.0),
            cam_look: Vec3::ZERO,
            cam_snap: true,
            cam: Cam { pos: vec3(0.0, 6.0, 14.0), look: Vec3::ZERO, fov: 0.9, aspect: 1.0, vp: None },
            flick: None,
            presses: Vec::new(),
            touch_seen: false,
            thrown_at: -100.0,
            aim_sent: (-100.0, Vec3::ZERO),
            remote_aim: None,
            remote_hand: Vec3::ZERO,
            aim_ball: Vec3::ZERO,
            aim_t: -1.0,
            ring_r: 1.0,
            banner: None,
            ref_mouth: game::REF_POS,
            ref_tip: game::REF_POS,
            heads: [[Vec3::ZERO; 3]; 2],
            space_down: false,
            hint: None,
            time: 0.0,
            frame_data: None,
            cam_override: None,
            look_seed: 1,
            try_on: None,
            shop_tab: 0,
            shop_body: 0,
            shop_pick: None,
            shop_trying: false,
            shop_tex: Vec::new(),
            hub_person: Person::new(arenas::HUB_O, 0.25),
            hub_cheer: 0.0,
            last_xp: None,
            stats_cur: None,
            train_res: None,
            train_over_t: 0.0,
            over_t: -1.0,
            over_wait: None,
            lock_note: None,
            news: None,
            menu: MatchMenu::None,
            frames: 0,
            t0,
            qm_sent: -10.0,
            emote_sent: -10.0,
            bubbles: Vec::new(),
            rewards: Default::default(),
            dust: Default::default(),
            cine: None,
            ar: None,
            ar_screen: Rect::from_min_size(Pos2::ZERO, vec2(1.0, 1.0)),
            spect: Default::default(),
            qm_muted: false,
            chat_in: String::new(),
            chat_sent: -10.0,
            chat_focus: false,
            lobby_tab: 0,
            profile_tab: 0,
            tourney_pick: 0,
            otourney_size: 8,
            ad_closed: 0,
            menu_arena: ArenaKey::Vondel,
            menu_t: 0.0,
            menu_seen: false,
            menu_capture: false,
            sweep: None,
            sweep_capture: false,
            intro_t: -1.0,
            menu_swap: false,
            otourney: None,
            list_t: -100.0,
            menu_rect: Rect::NOTHING,
            patch_from,
            cpu_qm: None,
            reset_armed: 0.0,
            net: None,
            social: Default::default(),
            net_err: String::new(),
            net_retry: (0.0, 0),
            code_in: String::new(),
            stake: 0,
            bet_kind: 0,
            side_amt: 25,
            board: net::BOARD_RATING,
            board_pick: None,
            screen_rect: Rect::from_min_size(Pos2::ZERO, vec2(400.0, 800.0)),
            safe: [0.0; 4],
            safe_t: -1.0,
            lab_speed: 0.0,
            lab_ang: 0.0,
            lab_mode: String::new(),
            hide_meshes: Vec::new(),
            fps_dt: 0.016,
            render_scale: 1.0,
            #[cfg(target_os = "android")]
            fps_asked: None,
            scale_lock: false,
            scale_wait: (0.0, 0.0),
            scale_up_after: 0.0,
            quality_slow: 0.0,
            no_anim: false,
            warmed: (0.0, 0.0),
            fly: None,
            last_nav: (Screen::Home, View::Menu, PlayStep::Choose, Sheet::None),
            login_user: String::new(),
            login_pass: String::new(),
            prog_sent: String::new(),
            prog_t: 0.0,
            prog_synced: false,
            notes_told: Default::default(),
            open_t: 0.0,
            notify_asked: false,
            update_state: String::new(),
            update_t: 0.0,
            update_check: (0, 0.0),
            served: None,
            bug_text: String::new(),
            last_sheet: Sheet::None,
            pending_join: None,
        };
        #[cfg(target_arch = "wasm32")]
        if let Some(code) = web_join_link() {
            log_str(&format!("opened from an invite link: {code}"));
            app.join_invited(&code);
        }
        app.apply_volume();
        app
    }

    pub(crate) fn apply_volume(&mut self) {
        self.audio.volume = self.save.settings.volume as f32 / 100.0;
    }
    pub(crate) fn play(&mut self, s: Sfx) {
        self.audio.game(s, &self.game);
        if self.save.settings.vibrate {
            match s {
                Sfx::Hit => voice::vibrate(40),
                Sfx::Straf => voice::vibrate(120),
                Sfx::Cough => voice::vibrate(200),
                _ => {}
            }
        }
    }

    // ---------- starting and leaving ----------
    pub(crate) fn start(&mut self, mode: Mode) {
        // a match of its own: no tournament on any more
        if self.otourney.take().is_some() {
            self.arena = ArenaKey::from_id(&self.save.arena);
        }
        if self.arena_random {
            self.arena = self.random_arena();
        }
        self.start_with(mode, self.save.diff);
    }
    /// One of the arenas you've unlocked, at random.
    pub(crate) fn random_arena(&self) -> ArenaKey {
        let level = self.save.level();
        let open: Vec<ArenaKey> = crate::arenas::PITCHES.iter().copied().filter(|k| level >= save::unlock_lv(save::Unlock::Arena(k.id()))).collect();
        let k = (now_ms().to_bits() as u64).wrapping_mul(0x9e3779b97f4a7c15) >> 40;
        open.get(k as usize % open.len().max(1)).copied().unwrap_or(ArenaKey::Vondel)
    }
    fn start_with(&mut self, mode: Mode, diff: usize) {
        self.audio.unlock();
        self.leave_online();
        self.match_arena = self.arena;
        self.game.bounds = self.match_arena.bounds();
        self.game.grav = self.match_arena.gravity();
        self.game.start_match(mode, diff);
        self.look_seed = now_ms().to_bits();
        self.after_start();
        self.stats_begin();
    }
    fn after_start(&mut self) {
        // the kick-off: the camera tours the pitch (with TV graphics, the match-up), play holds, then the HUD
        // comes in (not for drills, the tutorial or the match behind the menus)
        let intro = self.game.mode != Mode::Demo && self.game.train.is_none() && self.game.tut.is_none();
        self.intro_t = if intro { 0.0 } else { -1.0 };
        // offline the kick-off holds play here; online the server holds it (its snapshots say how long)
        if !self.game.mirror {
            self.game.kickoff = if intro { game::KICKOFF } else { 0.0 };
        }
        self.cine = None;
        self.screen = Screen::Playing;
        self.sheet = Sheet::None;
        self.banner = None;
        self.flick = None;
        self.menu = MatchMenu::None;
        self.bubbles.clear();
        self.last_xp = None;
        self.over_t = -1.0;
        self.over_wait = None;
        self.cam_snap = true;
        // cracking one open
        self.audio.play(Cue::CanOpen, crate::audio::Play { gain: 0.45, ..Default::default() });
    }
    /// The main menu's arena: `MENU_HOLD` s each, then the next one. The frame before it changes is kept
    /// (`menu_capture`), and the new one sweeps in over it across a slanted seam (`menu_wipe`, drawn in
    /// `gfx`'s final pass, the broadcast bar on the seam by `ui::menu_whip`). The camera just goes on round.
    fn menu_turn(&mut self, dt: f32) {
        self.menu_capture = false;
        self.sweep_capture = false;
        if let Some(t) = self.sweep.as_mut() {
            *t += dt;
            if *t >= CUT_SWEEP {
                self.sweep = None;
            }
        }
        if self.intro_t >= 0.0 {
            self.intro_t += dt;
            if self.intro_t > INTRO_DUR {
                self.intro_t = -1.0;
            }
        }
        if !(self.screen == Screen::Home && self.view == View::Menu) {
            self.menu_t = 0.0;
            self.menu_seen = false;
            self.menu_swap = false;
            return;
        }
        if self.menu_swap {
            // the old picture was kept last frame: now the next place
            self.menu_swap = false;
            let list: Vec<ArenaKey> = crate::arenas::PITCHES.iter().copied().filter(|k| !(cfg!(target_arch = "wasm32") && *k == ArenaKey::Moon)).collect();
            let at = list.iter().position(|k| *k == self.menu_arena).map_or(0, |i| i + 1);
            self.menu_arena = list[at % list.len()];
            self.menu_seen = true;
            self.menu_t = MENU_HOLD;
            return;
        }
        let was = self.menu_t;
        self.menu_t += dt;
        if was < MENU_HOLD && self.menu_t >= MENU_HOLD {
            // keep this frame (the old place), change it the next
            self.menu_t = MENU_HOLD;
            self.menu_capture = true;
            self.menu_swap = true;
        }
        if self.menu_t >= MENU_HOLD + MENU_STING {
            self.menu_t = 0.0;
        }
    }
    /// The sweep to the main menu's next arena: 0…1 while it goes, -1 outside it.
    pub(crate) fn menu_wipe(&self) -> f32 {
        let s = self.menu_t - MENU_HOLD;
        if s <= 0.0 || self.menu_swap || self.menu_capture {
            return -1.0;
        }
        (s / MENU_STING).min(1.0)
    }
    /// The seam of a sweep on now (the main menu's to its next arena, or TV graphics' between the cinematic
    /// camera's shots), for the final pass and the bar on it: where it is at mid-height (0…1 across) and
    /// how far it leans over the height (left of it the new picture). Smooth from a standstill to one.
    pub(crate) fn seam(&self, w: f32, h: f32) -> Option<(f32, f32)> {
        let u = if let Some(t) = self.sweep { t / CUT_SWEEP } else { self.menu_wipe() };
        if !(0.0..1.0).contains(&u) {
            return None;
        }
        let lean = 0.25 * h / w.max(1.0);
        let margin = 60.0 / w.max(1.0);
        let e = u * u * u * (u * (u * 6.0 - 15.0) + 10.0);
        Some((-lean * 0.5 - margin + (1.0 + lean + 2.0 * margin) * e, lean))
    }
    /// How long since a new arena came up behind the main menu (its name shows a moment), if one did.
    pub(crate) fn menu_place_age(&self) -> Option<f32> {
        let s = self.menu_t - MENU_HOLD;
        if s > 0.0 && self.menu_seen {
            return Some(s);
        }
        (self.menu_seen && s < 0.0).then_some(self.menu_t + MENU_STING)
    }
    // ---------- a tournament on your own ----------
    /// A new tournament of `size` teams: you and the computer's, at the difficulty picked; its bracket next.
    pub(crate) fn tourney_new(&mut self, size: u8) {
        let me = format!("{}'s team", self.save.profile.name);
        let t = net::Tourney::new(size, &[me], now_ms().to_bits() as u64 ^ self.look_seed);
        self.otourney = Some((t, self.save.diff));
        self.screen = Screen::Play;
        self.step = PlayStep::Tourney;
    }
    /// Your next match: the computer's matches before it are decided by the dice; a random arena you've
    /// unlocked; the final a notch harder.
    pub(crate) fn tourney_play(&mut self) {
        let mut rng = game::Rng::new(now_ms().to_bits() as u64);
        let level = self.save.level();
        let Some((t, diff)) = self.otourney.as_mut() else { return };
        let diff = *diff;
        while t.champion.is_none() && t.playing.is_none() {
            let pending = t.pending();
            if let Some(&m) = pending.iter().find(|(a, b)| *a == 0 || *b == 0) {
                for &(x, y) in pending.iter().filter(|(a, b)| *a != 0 && *b != 0) {
                    t.record(x, y, if rng.f() < 0.5 { x } else { y });
                }
                t.playing = Some(m);
            } else if let Some(&(x, y)) = pending.first() {
                t.record(x, y, if rng.f() < 0.5 { x } else { y });
            } else {
                break;
            }
        }
        let Some((a, b)) = t.playing else { return };
        let opp = if a == 0 { b } else { a };
        let name = net::TOURNEY_NAMES.iter().find(|n| **n == t.names[opp as usize]).copied();
        let final_ = t.round + 1 == t.rounds();
        let (title, sub) = (t.round_name().to_string(), format!("vs {}", t.names[opp as usize]));
        let open: Vec<ArenaKey> = crate::arenas::PITCHES.iter().copied().filter(|k| level >= save::unlock_lv(save::Unlock::Arena(k.id()))).collect();
        self.arena = open[(rng.f() * open.len() as f32) as usize % open.len().max(1)];
        self.start_with(Mode::Cpu, (diff + final_ as usize).min(2));
        if let Some(n) = name {
            self.game.teams[1].name = n;
        }
        self.banner = Some((game::Banner { title, sub, dur: 2.4, straf: false }, 0.0));
    }
    /// A tournament match is over: the bracket moves on. Out of it, or champions: the rest is decided and
    /// the tournament pays (XP here, coins from the server).
    fn tourney_result(&mut self, winner: usize) {
        let Some((t, _)) = self.otourney.as_mut() else { return };
        let Some((a, b)) = t.playing else { return };
        let opp = if a == 0 { b } else { a };
        t.record(a, b, if winner == 0 { 0 } else { opp });
        if t.alive(0) && t.champion.is_none() {
            return;
        }
        let mut rng = game::Rng::new(now_ms().to_bits() as u64);
        while t.champion.is_none() {
            let Some((x, y)) = t.pending().first().copied() else { break };
            t.record(x, y, if rng.f() < 0.5 { x } else { y });
        }
        let (wins, champ, size) = (t.wins(0), t.champion == Some(0), t.size);
        if self.save.locked() {
            return;
        }
        let xp = wins * 40 + if champ { size as u32 * 25 } else { 0 };
        if xp > 0 {
            let r = self.save.add_xp(xp, vec![format!("Tournament {xp}")]);
            self.reward(Reward::Xp { n: r.gain }, String::new());
        }
        let diff = self.otourney.as_ref().map_or(1, |o| o.1) as u32;
        self.earn(net::EARN_TOURNEY, wins | (size as u32) << 8 | if champ { 0x10000 } else { 0 } | diff.min(2) << 17);
    }
    /// Done with the tournament: the arena you'd picked back.
    pub(crate) fn tourney_done(&mut self) {
        self.otourney = None;
        self.arena = ArenaKey::from_id(&self.save.arena);
    }
    /// Coins for playing on your own: the server decides (`ToServer::Earn`).
    fn earn(&mut self, kind: u8, a: u32) {
        if self.save.online() && self.social.ready {
            self.social.send(ToServer::Earn { kind, a });
        }
    }
    pub(crate) fn start_tutorial(&mut self) {
        self.audio.unlock();
        self.leave_online();
        self.match_arena = ArenaKey::Vondel;
        self.game.bounds = None;
        self.game.grav = game::G;
        self.game.start_tutorial();
        self.after_start();
        self.stats_cur = None;
    }
    pub(crate) fn start_drill(&mut self, k: Drill) {
        self.audio.unlock();
        // from the clubhouse only: in the hall already (RESTART, or again from the results) there's no door to go through
        if self.shown_arena() == ArenaKey::Hub {
            // walk through the door into the training hall
            self.fly = Some((0.0, self.cam_pos, self.cam_look, true));
        }
        self.leave_online();
        self.match_arena = ArenaKey::Gym;
        self.game.bounds = ArenaKey::Gym.bounds();
        self.game.grav = game::G;
        self.game.begin_train(k);
        self.after_start();
        self.stats_cur = None;
        self.train_res = None;
    }
    pub(crate) fn go_home(&mut self, v: View) {
        self.cine = None;
        if v == View::Club && self.shown_arena() == ArenaKey::Gym {
            self.fly = Some((0.0, self.cam_pos, self.cam_look, false));
        }
        self.leave_online();
        self.game.to_menu();
        self.game.bounds = None;
        self.game.grav = game::G;
        self.view = v;
        self.screen = Screen::Home;
        self.sheet = Sheet::None;
        self.step = PlayStep::Choose;
        self.banner = None;
        self.flick = None;
        self.menu = MatchMenu::None;
        self.stats_cur = None;
        self.cam_snap = true;
    }

    /// Which place is on screen right now.
    pub(crate) fn shown_arena(&self) -> ArenaKey {
        let home = if self.view == View::Club { ArenaKey::Hub } else { ArenaKey::Vondel };
        match self.screen {
            Screen::Home if self.view == View::Menu => self.menu_arena,
            Screen::Home => home,
            Screen::Play => match self.step {
                PlayStep::Choose | PlayStep::Tourney => home,
                PlayStep::Online => match self.net.as_ref() {
                    Some(n) if n.in_room && !n.host() => ArenaKey::from_id(&n.arena),
                    Some(n) if n.in_room => self.arena,
                    _ => home,
                },
                _ => self.arena,
            },
            _ => self.match_arena,
        }
    }

    // ---------- looks ----------
    pub(crate) fn my_look(&self) -> [u8; 7] {
        let p = &self.save.profile;
        // a bought hat only while it's yours (logged out, it isn't)
        let hat = if self.save.unlocked(save::Unlock::Hat(p.hat)) { p.hat } else { 0 };
        [p.color as u8, p.skin as u8, p.hair as u8, p.shorts as u8, p.voice as u8, hat, self.save.level().min(255) as u8]
    }
    /// The shop, at your own body's clothes.
    pub(crate) fn open_shop(&mut self) {
        self.sheet = Sheet::Shop;
        self.shop_body = crate::body::Wear::from_bytes(self.save.profile.wear).body;
        self.shop_pick = None;
        self.shop_trying = false;
    }
    /// What you have on: only what's yours (a piece you no longer have is swapped for an everyday one).
    pub(crate) fn my_wear(&self) -> [u8; 8] {
        let mut w = crate::body::Wear::from_bytes(self.save.profile.wear);
        for s in w.slots.iter_mut() {
            if !self.save.has_item(*s) {
                *s = 0;
            }
        }
        w.to_bytes()
    }
    pub(crate) fn look_of(l: &[u8; 7], wear: &[u8; 8], i: usize) -> Look {
        let shirt = hex(save::SWATCHES[l[0] as usize % 8]);
        let mut lk = scene::player_look(shirt, i, i);
        lk.skin = hex(save::SKIN_OPTS[l[1] as usize % 6]);
        lk.hair = hex(save::HAIR_OPTS[l[2] as usize % 6]);
        lk.shorts = hex(save::SHORTS_OPTS[l[3] as usize % 6]);
        lk.hat = l[5].min(scene::HAT_NAMES.len() as u8 - 1);
        lk.wear = crate::body::Wear::from_bytes(*wear);
        lk
    }
    fn looks(&self) -> [[Look; 3]; 2] {
        let g = &self.game;
        let blue = hex(0x2f86b8);
        let gold = hex(0xe8b02a);
        // everyone the game puts on the pitch is someone new each match (online: the same on every screen in
        // the room); only real players look like themselves
        let seed = match (g.mode, self.net.as_ref()) {
            (Mode::Online, Some(n)) => n.code.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3)),
            _ => self.look_seed,
        };
        let anyone = |col: [f32; 3], k: usize| scene::random_look(col, seed.wrapping_add(k as u64 * 0x9e3779b97f4a7c15));
        let mut out = [[scene::player_look(gold, 0, 0); 3]; 2];
        for t in 0..2 {
            for i in 0..3 {
                out[t][i] = anyone(if t == 0 { gold } else { blue }, t * 3 + i);
            }
        }
        match g.mode {
            Mode::Cpu => {
                let me = self.my_look();
                let col = self.save.profile.color;
                for i in 0..3 {
                    out[0][i] = anyone(hex(save::SWATCHES[col]), i);
                }
                if col == 5 {
                    for i in 0..3 {
                        out[1][i] = anyone(gold, 3 + i); // the computer switches to gold if you wear blue
                    }
                }
                out[0][0] = Self::look_of(&me, &self.my_wear(), 0);
                // offline your team is all yours: your beer, your ball
                for i in 0..3 {
                    out[0][i].beer = self.save.my_beer();
                    out[0][i].ball = self.save.my_ball();
                }
            }
            Mode::Online => {
                if let Some(n) = self.net.as_ref() {
                    // a team wears its first player's colour; if both teams picked the same, the second one changes
                    let first = |t: u8| n.humans(t).first().map(|m| m.look[0] as usize);
                    let c0 = first(0).unwrap_or(0);
                    let mut c1 = first(1).unwrap_or(5);
                    if c1 == c0 {
                        c1 = if c0 == 5 { 0 } else { 5 };
                    }
                    for t in 0..2 {
                        let hs = n.humans(t as u8);
                        let col = hex(save::SWATCHES[if t == 0 { c0 } else { c1 }]);
                        for i in 0..3 {
                            let mut lk = anyone(col, t * 3 + i);
                            if let Some(o) = n.owner(t, i) {
                                if i < hs.len() {
                                    lk = Self::look_of(&o.look, &o.wear, i);
                                    lk.shirt = scene::player_look(col, i, 0).shirt;
                                }
                                // whoever works a player, theirs is the beer and the ball
                                lk.beer = o.beer;
                                lk.ball = o.ball;
                            }
                            out[t][i] = lk;
                        }
                    }
                }
            }
            _ => {}
        }
        out
    }

    // ---------- camera ----------
    fn cam_targets(&self, w: f32, h: f32) -> (Vec3, Vec3) {
        let g = &self.game;
        let t = g.clock;
        let portrait = h > w;
        if self.shown_arena() == ArenaKey::Hub {
            // the same framing as the JavaScript version: you in the middle of the mess
            let peek = self.sheet == Sheet::Profile || self.screen == Screen::Play;
            if peek {
                let o = arenas::HUB_O;
                return if portrait { (o + vec3(0.25, 1.25, 3.9), o + vec3(0.05, 0.3, 0.0)) } else { (o + vec3(0.75, 1.3, 3.5), o + vec3(0.75, 0.95, 0.0)) };
            }
            let o = arenas::HUB_O;
            return if portrait { (o + vec3(0.7 + (t * 0.21).sin() * 0.1, 1.6, 3.55), o + vec3(0.12, 0.62, 0.0)) } else { (o + vec3(0.4 + (t * 0.21).sin() * 0.12, 1.55, 3.15), o + vec3(0.95, 1.0, 0.0)) };
        }
        if matches!(self.screen, Screen::Home | Screen::Play) || g.mode == Mode::Demo {
            let a = t * 0.08;
            let r = if portrait { 15.0 } else { 13.5 };
            return (vec3(a.sin() * r, if portrait { 9.0 } else { 6.5 }, a.cos() * r), vec3(0.0, if portrait { -2.6 } else { -0.6 }, 0.0));
        }
        if g.train.as_ref().map_or(false, |tr| tr.kind == Drill::Drink) {
            let p = g.teams[0].homes[0];
            let s = g.teams[0].side;
            return (vec3(p.x + 0.55, 1.35, p.z - s * 2.7), vec3(p.x, 0.72, p.z));
        }
        if g.tut.map_or(false, |k| k.hold()) {
            let s = g.teams[0].side;
            return (vec3(0.0, if portrait { 11.0 } else { 8.0 }, s * if portrait { 11.5 } else { 11.0 }), vec3(0.0, 0.0, -s * 0.6));
        }
        let me = self.persp();
        let s = g.teams[me].side;
        let thrower_mine = g.my_players[g.turn][g.teams[g.turn].idx];
        if g.state == State::Aim && thrower_mine {
            let p = g.teams[g.turn].players[g.teams[g.turn].idx].pos;
            return (vec3(p.x, 1.66 + (t * 1.5).sin() * 0.006, p.z + g.teams[g.turn].side * 0.05), vec3(0.0, 0.2, 0.0));
        }
        // once thrown, `idx` is the next thrower already: a teammate's, when people share a team
        let threw_mine = g.thrown_by.map_or(false, |(t, i)| g.my_players[t][i]);
        if g.state == State::Flight && threw_mine {
            // a moment from where you threw: how it went, then back to follow it
            if let Some((t0, i0)) = g.thrown_by.filter(|_| self.time - self.thrown_at < OWN_HOLD as f64) {
                let p = g.teams[t0].players[i0].pos;
                return (vec3(p.x, 1.66, p.z + g.teams[t0].side * 0.05), vec3(0.0, 0.2, 0.0));
            }
            let bx = g.ball.x;
            return (vec3(bx * 0.4, 2.3, g.teams[g.turn].side * (game::LINE + 1.6)), vec3(bx * 0.5, 0.3, 0.0));
        }
        if matches!(g.state, State::Aim | State::CpuAim | State::Flight) {
            return (vec3(2.4 * s, 4.6, s * 11.8), vec3(0.0, 0.2, -s * 1.4));
        }
        // the whistle: up close to the winners celebrating, slowly going round them; with the results up
        // (at the bottom of the screen) they're kept in the top half
        if let (State::Over, Some(wn)) = (g.state, g.win) {
            let ps: Vec<Vec3> = g.teams[wn].players.iter().map(|p| p.pos).collect();
            let c = ps.iter().copied().sum::<Vec3>() / ps.len().max(1) as f32;
            let spread = ps.iter().map(|p| p.distance(c)).fold(0.0, f32::max);
            let toward = vec3(-c.x, 0.0, -c.z).normalize_or(vec3(0.0, 0.0, -g.teams[wn].side));
            let a = (t * 0.22).sin() * 0.45;
            let dir = vec3(toward.x * a.cos() - toward.z * a.sin(), 0.0, toward.x * a.sin() + toward.z * a.cos());
            let d = (3.6 + spread * 1.1) * if portrait { 1.25 } else { 1.0 };
            let low = if self.screen == Screen::Over { if portrait { -0.9 } else { -0.2 } } else { 0.95 };
            return (c + dir * d + vec3(0.0, 1.75, 0.0), c + vec3(0.0, low, 0.0));
        }
        (vec3(0.0, if portrait { 11.0 } else { 8.0 }, s * if portrait { 11.5 } else { 11.0 }), vec3(0.0, 0.0, -s * 0.6))
    }
    pub(crate) fn persp(&self) -> usize {
        let g = &self.game;
        match g.mode {
            Mode::Hot => g.turn,
            _ => g.my_team.unwrap_or(0),
        }
    }

    // ---------- controls ----------
    pub(crate) fn mine_team(&self, t: usize) -> bool {
        let g = &self.game;
        match g.mode {
            Mode::Hot => true,
            Mode::Demo => false,
            _ => g.my_team == Some(t),
        }
    }
    /// The players on team `t` this screen works (all of them offline, your own online).
    pub(crate) fn who(&self, t: usize) -> game::Who {
        self.game.my_players[t]
    }
    /// The one of yours whose DRINK button and pads are shown.
    pub(crate) fn lead(&self, t: usize) -> Option<usize> {
        self.game.teams[t].lead(self.who(t))
    }
    pub(crate) fn show_drink(&self, t: usize) -> bool {
        let g = &self.game;
        let who = self.who(t);
        // your own beer: once it's empty, your teammates drink on without you
        let beer = (0..3).any(|i| who[i] && g.teams[t].beers[i] > 0.0);
        let stop = (0..3).any(|i| who[i] && g.teams[t].dc[i].stop_show > 0.0);
        self.mine_team(t) && ((g.can_drink(t) && beer) || stop)
    }
    pub(crate) fn show_pads(&self, t: usize) -> bool {
        let g = &self.game;
        let who = self.who(t);
        // only the people whose players run get pads: before the hit the next two to throw, then the runners
        let runs = if g.state == State::Run { g.running_of(t, who) != (false, false) } else { g.will_run(t, who) };
        self.mine_team(t) && runs && !self.show_drink(t) && g.train.as_ref().map_or(true, |tr| tr.kind != Drill::Drink) && (g.can_run(t) || g.false_start_window(t) || (g.state == State::Run && g.hitter == Some(1 - t)))
    }
    pub(crate) fn qm_available(&self) -> bool {
        let g = &self.game;
        self.screen == Screen::Playing && matches!(g.mode, Mode::Cpu | Mode::Online) && g.train.is_none() && g.tut.is_none()
    }
    pub(crate) fn controls(&self, sr: Rect) -> Vec<Ctl> {
        let mut v = self.all_controls(sr);
        if self.cine_clean() {
            v.retain(|c| matches!(c.kind, CtlKind::Drink(_) | CtlKind::Pad(..) | CtlKind::Cine | CtlKind::Ar | CtlKind::ArMove | CtlKind::ArStand | CtlKind::ArView));
        }
        v
    }
    fn all_controls(&self, sr: Rect) -> Vec<Ctl> {
        let mut v = Vec::new();
        if self.screen != Screen::Playing {
            return v;
        }
        let g = &self.game;
        let w = sr.width();
        let hot = g.mode == Mode::Hot;
        for t in 0..2 {
            let cx = sr.left() + if hot { if t == 0 { w * 0.25 } else { w * 0.75 } } else { w * 0.5 };
            if self.show_drink(t) {
                let r = if hot { 56.0f32.min(w * 0.16) } else { 66.0 };
                v.push(Ctl { kind: CtlKind::Drink(t), rect: Rect::from_center_size(pos2(cx, sr.bottom() - 40.0 - r), vec2(r * 2.0, r * 2.0)), round: true });
            } else if self.show_pads(t) {
                // room for the round buttons on either side
                let pw = if hot { (w * 0.2).min(100.0) } else { (w / 2.0 - 83.0).clamp(70.0, 108.0) };
                for (f, sx) in [(Foot::L, -1.0f32), (Foot::R, 1.0)] {
                    let c = pos2(cx + sx * (pw * 0.5 + 5.0), sr.bottom() - 98.0);
                    v.push(Ctl { kind: CtlKind::Pad(t, f), rect: Rect::from_center_size(c, vec2(pw, 124.0)), round: false });
                }
            }
        }
        // the round buttons have their own corners, and stay there whatever else comes and goes
        let y = sr.bottom() - 98.0;
        if g.sneak_allowed() || g.sneak_progress().is_some() {
            v.push(Ctl { kind: CtlKind::Sneak, rect: Rect::from_center_size(pos2(sr.right() - 44.0, y), vec2(68.0, 68.0)), round: true });
        }
        if self.qm_available() {
            v.push(Ctl { kind: CtlKind::Qm, rect: Rect::from_center_size(pos2(sr.left() + 40.0, y), vec2(52.0, 52.0)), round: true });
            // emotes need a player of your own to do them; a spectator has cameras of their own
            if !self.spectating() && self.ar.is_none() {
                v.push(Ctl { kind: CtlKind::Cine, rect: crate::ui::cine_btn(sr), round: true });
                v.push(Ctl { kind: CtlKind::Emote, rect: Rect::from_center_size(pos2(sr.left() + 40.0, y - 62.0), vec2(52.0, 52.0)), round: true });
            }
        }
        if self.ar_available() {
            let r = crate::ui::ar_btn(sr);
            v.push(Ctl { kind: CtlKind::Ar, rect: r, round: true });
            if let Some(a) = self.ar.as_ref().filter(|a| a.field.is_some() && a.status == crate::ar::Status::Tracking) {
                let below = |k: f32| r.translate(vec2(0.0, (r.height() + 8.0) * k));
                v.push(Ctl { kind: CtlKind::ArMove, rect: below(1.0), round: true });
                v.push(Ctl { kind: CtlKind::ArView, rect: below(2.0), round: true });
                if a.mode == crate::ar::Mode::Edit {
                    v.push(Ctl { kind: CtlKind::ArStand, rect: below(3.0), round: true });
                }
            }
        }
        v
    }
    fn hit(&self, sr: Rect, p: Pos2) -> Option<CtlKind> {
        self.controls(sr).into_iter().find(|c| if c.round { c.rect.center().distance(p) <= c.rect.width() * 0.5 + 6.0 } else { c.rect.expand(6.0).contains(p) }).map(|c| c.kind)
    }

    // the same actions, whether this screen runs the match or mirrors the server's
    /// Online: send what the player did. Returns its number, which the snapshots acknowledge.
    fn send_input(&mut self, i: Input) -> u32 {
        self.game.pred.sent_n += 1;
        let n = self.game.pred.sent_n;
        if let Some(net) = self.net.as_mut() {
            net.send(ToServer::Input { n, i });
        }
        n
    }
    pub(crate) fn act_drink(&mut self, t: usize, hold: bool) {
        if self.game.mirror {
            let n = self.send_input(Input::Drink { hold, at: now_ms() });
            let g = &mut self.game;
            g.pred.hold_n = n;
            let can = g.state == State::Run && g.hitter == Some(t) && g.net_pause.is_none();
            for i in 0..3 {
                let beer = g.teams[t].beers[i] > 0.0;
                let d = &mut g.teams[t].dc[i];
                if !g.my_players[t][i] {
                    continue;
                }
                if !hold {
                    d.hold = false;
                } else if can && beer && d.cough <= 0.0 {
                    d.hold = true;
                    d.ht = 0.0;
                }
            }
            return;
        }
        let who = self.who(t);
        if hold {
            self.game.drink_press(t, who);
        } else {
            self.game.drink_release(t, who);
        }
    }
    pub(crate) fn act_pad(&mut self, t: usize, f: Foot) {
        if self.game.mirror {
            let n = self.send_input(Input::Pad { foot: f as u8, at: now_ms() });
            let who = self.who(t);
            let Some(k) = self.lead(t) else { return };
            let g = &mut self.game;
            g.pred.pad_n = n;
            let run = g.state == State::Run && g.hitter == Some(1 - t) && g.net_run && g.net_pause.is_none() && g.running_of(t, who) != (false, false);
            let (lock, last) = (g.teams[t].rc[k].lock, g.teams[t].rc[k].last);
            let stumble = last == Some(f);
            for i in (0..3).filter(|&i| who[i]) {
                let rc = &mut g.teams[t].rc[i];
                rc.down[f as usize] = 0.08;
                if run && lock <= 0.0 {
                    if stumble {
                        rc.msg = "Stumble! Alternate L and R".into();
                        rc.msg_t = 0.9;
                    }
                    rc.last = Some(f);
                }
            }
            if run && lock <= 0.0 && !stumble {
                self.game.pred.skip_step += 1;
                self.play(Sfx::Step);
            }
            return;
        }
        let who = self.who(t);
        self.game.pad_press(t, who, f);
    }
    pub(crate) fn act_sneak(&mut self) {
        if self.game.mirror {
            self.send_input(Input::Sneak);
            return;
        }
        self.game.start_sneak();
    }
    fn act_throw(&mut self, spec: ThrowSpec) {
        self.thrown_at = self.time;
        if self.game.mirror {
            if self.game.net_pause.is_some() {
                self.hint = Some(("The match is paused".into(), 1.4));
                return;
            }
            let n = self.send_input(Input::Throw { o: spec.origin.to_array(), yaw: spec.yaw, dist: spec.dist, curve: spec.curve, ring: spec.ring });
            self.game.predict_throw(spec, n);
            self.play(Sfx::Throw);
            return;
        }
        let t = self.game.turn;
        self.game.launch(t, spec);
    }

    fn press(&mut self, id: u64, p: Pos2, sr: Rect) {
        self.audio.unlock();
        if self.screen != Screen::Playing || self.sheet != Sheet::None {
            return;
        }
        // an open chat or emote menu: a tap anywhere else closes it
        if self.menu != MatchMenu::None {
            if !self.menu_rect.contains(p) {
                self.menu = MatchMenu::None;
            }
            return;
        }
        if let Some(k) = self.hit(sr, p) {
            match k {
                CtlKind::Drink(t) => {
                    self.act_drink(t, true);
                    self.presses.push((id, PressUse::Drink(t)));
                }
                CtlKind::Pad(t, f) => {
                    self.act_pad(t, f);
                    self.presses.push((id, PressUse::Other));
                }
                CtlKind::Sneak => {
                    self.act_sneak();
                    self.presses.push((id, PressUse::Other));
                }
                CtlKind::Qm => {
                    self.menu = MatchMenu::Chat;
                    self.presses.push((id, PressUse::Other));
                }
                CtlKind::Emote => {
                    self.menu = MatchMenu::Emotes;
                    self.presses.push((id, PressUse::Other));
                }
                CtlKind::Cine => {
                    self.cine_toggle();
                    self.presses.push((id, PressUse::Other));
                }
                CtlKind::Ar => {
                    self.ar_toggle(false);
                    self.presses.push((id, PressUse::Other));
                }
                CtlKind::ArMove => {
                    if let Some(a) = self.ar.as_mut() {
                        if a.mode == crate::ar::Mode::Edit {
                            a.tap();
                        } else {
                            a.edit();
                        }
                    }
                    self.presses.push((id, PressUse::Other));
                }
                CtlKind::ArStand => {
                    if let Some(a) = self.ar.as_mut() {
                        a.stand();
                    }
                    self.presses.push((id, PressUse::Other));
                }
                CtlKind::ArView => {
                    if let Some(a) = self.ar.as_mut() {
                        a.arena = !a.arena;
                    }
                    self.presses.push((id, PressUse::Other));
                }
            }
            return;
        }
        // AR, placing the match: a tap puts it down, a drag moves it; nothing gets thrown meanwhile
        if self.ar.as_ref().map_or(false, |a| a.mode != crate::ar::Mode::Placed) {
            self.presses.push((id, PressUse::ArTap(p)));
            return;
        }
        if self.game.local_aiming() && p.y > sr.top() + sr.height() * 0.35 && self.flick.is_none() {
            self.flick = Some(Flick { pts: vec![(self.time * 1000.0, p)], cur: p, s: p, prev_ang: None, acc: 0.0, spin: 0.0, spin_vis: 0.0 });
            self.presses.push((id, PressUse::Flick));
        }
    }
    fn moved(&mut self, id: u64, p: Pos2) {
        // AR, moving the match: one finger drags it (two pinch and twist, in `ui`)
        let fingers = self.presses.len();
        if let Some((_, u)) = self.presses.iter_mut().find(|(i, _)| *i == id) {
            let from = match *u {
                PressUse::ArTap(at) if at.distance(p) > 12.0 => Some(at),
                PressUse::ArDrag(at) => Some(at),
                _ => None,
            };
            if let Some(from) = from {
                *u = PressUse::ArDrag(p);
                if let (Some(a), 1) = (self.ar.as_mut(), fingers) {
                    let r = self.ar_screen;
                    a.drag(r.width(), r.height(), glam::vec2(from.x - r.left(), from.y - r.top()), glam::vec2(p.x - r.left(), p.y - r.top()));
                }
            }
        }
        let Some((_, u)) = self.presses.iter().find(|(i, _)| *i == id) else { return };
        if !matches!(u, PressUse::Flick) {
            return;
        }
        let now = self.time * 1000.0;
        let mut spin = false;
        if let Some(f) = self.flick.as_mut() {
            // points come a frame at a time: several moves in one frame are one point, where the finger got to
            let tt = f.pts.last().map_or(now, |l| l.0.max(now));
            let n = f.pts.len();
            match f.pts.last_mut() {
                Some(l) if n > 1 && l.0 >= tt => l.1 = p,
                _ => f.pts.push((tt, p)),
            }
            while f.pts.len() > 2 && tt - f.pts[0].0 > 400.0 {
                f.pts.remove(0);
            }
            let d = p - f.s;
            if d.length_sq() >= 16.0 {
                let ang = d.y.atan2(d.x);
                if let Some(pa) = f.prev_ang {
                    let da = game::wrap_a(ang - pa);
                    if da.abs() < 1.1 {
                        f.acc += da;
                        // the finger going round puts spin on the ball (the other way takes it off)
                        let before = f.spin.abs();
                        f.spin = (f.spin + da / std::f32::consts::TAU * SPIN_PER_TURN).clamp(-1.0, 1.0);
                        if before < SPIN_CURVE && f.spin.abs() >= SPIN_CURVE {
                            spin = true;
                        }
                    }
                }
                f.prev_ang = Some(ang);
                f.s = p;
            }
            f.cur = p;
        }
        if spin {
            self.play(Sfx::Spin);
        }
    }
    fn release(&mut self, id: u64, sr: Rect) {
        let Some(ix) = self.presses.iter().position(|(i, _)| *i == id) else { return };
        let (_, u) = self.presses.remove(ix);
        match u {
            PressUse::Drink(t) => self.act_drink(t, false),
            PressUse::Flick => self.release_flick(sr),
            PressUse::ArDrag(_) => {}
            PressUse::ArTap(_) => {
                if self.presses.is_empty() && self.ar.as_mut().map_or(false, |a| a.tap()) {
                    crate::audio::ui(Cue::Chime);
                    #[cfg(target_os = "android")]
                    crate::android::vibrate(20);
                }
            }
            PressUse::Other => {}
        }
    }
    pub(crate) fn release_flick(&mut self, sr: Rect) {
        let Some(f) = self.flick.take() else { return };
        if !self.game.local_aiming() {
            return;
        }
        let now = self.time * 1000.0;
        let last = *f.pts.last().unwrap();
        // the flick's speed over its last WIN ms, whatever the frame rate: where the finger was then, along
        // its path between the frames either side (or where it went down, for a quicker flick), and never
        // quicker than a frame (a whole flick inside one frame took that frame, not no time)
        const WIN: f64 = 80.0;
        let t0 = last.0 - WIN;
        let (ft, fp) = match f.pts.iter().rposition(|p| p.0 <= t0) {
            Some(k) if k + 1 < f.pts.len() => {
                let (a, b) = (f.pts[k], f.pts[k + 1]);
                let u = ((t0 - a.0) / (b.0 - a.0).max(1e-6)).clamp(0.0, 1.0) as f32;
                (t0, a.1 + (b.1 - a.1) * u)
            }
            _ => f.pts[0],
        };
        let frame = (self.fps_dt as f64 * 1000.0).clamp(8.0, 100.0);
        let dt = ((last.0 - ft).max(frame) / 1000.0) as f32;
        let vx = (last.1.x - fp.x) / dt;
        let vy = (last.1.y - fp.y) / dt;
        let h = sr.height();
        if -vy < h * 0.9 || now - last.0 > 220.0 {
            self.hint = Some(("Flick it: swipe the ball up fast to throw".into(), 1.4));
            return;
        }
        let sp = -vy / h;
        let mut dist = (sp * 2.0 * self.save.settings.sens).clamp(1.2, 13.0);
        let b = self.aim_ball;
        // AR: the way the phone faces (you aim by turning to the bottle); otherwise towards the bottle
        let face = self.cam.look - self.cam.pos;
        let d = if self.ar_pov() && vec3(face.x, 0.0, face.z).length() > 0.2 {
            vec3(face.x, 0.0, face.z).normalize()
        } else {
            vec3(-b.x, 0.0, -b.z).normalize_or(Vec3::NEG_Z)
        };
        let a = vx.atan2(-vy) * 0.5;
        let (rx, rz) = (-d.z, d.x);
        let dirx = d.x * a.cos() + rx * a.sin();
        let dirz = d.z * a.cos() + rz * a.sin();
        let mut yaw = dirx.atan2(dirz) + self.game.rng.gauss() * 0.02;
        dist *= 1.0 + self.game.rng.gauss() * 0.05;
        if self.game.tut.is_some() {
            // a gentle aim assist while learning
            yaw += game::wrap_a((-b.x).atan2(-b.z) - yaw) * 0.6;
            dist += ((b.x * b.x + b.z * b.z).sqrt() - 0.25 - dist) * 0.5;
        }
        self.act_throw(ThrowSpec { origin: b, yaw, dist, curve: -f.spin, ring: game::ring_idx(self.ring_r) });
        self.hint = None;
    }

    fn handle_input(&mut self, ctx: &egui::Context, sr: Rect) {
        let evs = ctx.input(|i| i.events.clone());
        let typing = ctx.egui_wants_keyboard_input();
        for ev in evs {
            match ev {
                egui::Event::Touch { id, phase, pos, .. } => {
                    self.touch_seen = true;
                    match phase {
                        egui::TouchPhase::Start => self.press(id.0, pos, sr),
                        egui::TouchPhase::Move => self.moved(id.0, pos),
                        egui::TouchPhase::End | egui::TouchPhase::Cancel => self.release(id.0, sr),
                    }
                }
                egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, .. } if !self.touch_seen => {
                    if pressed {
                        self.press(MOUSE, pos, sr)
                    } else {
                        self.release(MOUSE, sr)
                    }
                }
                egui::Event::PointerMoved(pos) if !self.touch_seen => self.moved(MOUSE, pos),
                egui::Event::PointerGone if !self.touch_seen => self.release(MOUSE, sr),
                egui::Event::Key { key, pressed, repeat, .. } if !typing => self.key(key, pressed, repeat),
                _ => {}
            }
        }
    }
    fn key(&mut self, key: egui::Key, pressed: bool, repeat: bool) {
        if matches!(key, egui::Key::Escape | egui::Key::BrowserBack) && pressed {
            let handled = self.back();
            #[cfg(target_os = "android")]
            if !handled {
                crate::android::leave();
            }
            let _ = handled;
            return;
        }
        if self.screen != Screen::Playing {
            return;
        }
        let Some(t) = self.game.my_team.filter(|_| self.game.mode != Mode::Hot) else { return };
        match key {
            egui::Key::Space => {
                if pressed && !repeat && !self.space_down {
                    self.space_down = true;
                    self.act_drink(t, true);
                } else if !pressed && self.space_down {
                    self.space_down = false;
                    self.act_drink(t, false);
                }
            }
            egui::Key::ArrowLeft if pressed && !repeat => self.act_pad(t, Foot::L),
            egui::Key::ArrowRight if pressed && !repeat => self.act_pad(t, Foot::R),
            egui::Key::S if pressed && !repeat => self.act_sneak(),
            egui::Key::Enter if pressed && !repeat && self.game.mode == Mode::Online => {
                self.menu = MatchMenu::Chat;
                self.chat_focus = true;
            }
            _ => {}
        }
    }
    /// Escape or the phone's back button: close what's open, step back one screen.
    pub(crate) fn back(&mut self) -> bool {
        if self.cine.is_some() && !self.spectating() {
            self.cine = None;
            self.cam_snap = true;
            return true;
        }
        if self.menu != MatchMenu::None {
            self.menu = MatchMenu::None;
            return true;
        }
        if self.sheet != Sheet::None {
            self.sheet = Sheet::None;
            return true;
        }
        match self.screen {
            Screen::Playing => self.screen = Screen::Paused,
            Screen::Paused => self.screen = Screen::Playing,
            Screen::Over | Screen::TrainOver => {
                let v = if self.game.train.is_some() { View::Club } else { self.view };
                self.go_home(v);
            }
            Screen::Play => {
                if self.step == PlayStep::Online && self.net.as_ref().map_or(false, |n| n.in_room) {
                    self.leave_online();
                } else if self.step != PlayStep::Choose {
                    self.step = PlayStep::Choose;
                } else {
                    self.screen = Screen::Home;
                }
            }
            Screen::Home => {
                if self.view == View::Club {
                    self.view = View::Menu;
                    self.cam_snap = true;
                } else {
                    return false;
                }
            }
        }
        true
    }

    /// From a finished online match back to the room's lobby.
    pub(crate) fn to_lobby(&mut self) {
        self.cine = None;
        self.game.to_menu();
        self.game.bounds = None;
        self.game.grav = game::G;
        self.screen = Screen::Play;
        self.step = PlayStep::Online;
        self.view = View::Menu;
        self.menu = MatchMenu::None;
        self.banner = None;
        self.stats_cur = None;
        self.cam_snap = true;
    }

    /// Show a reward when it's its turn.
    pub(crate) fn reward(&mut self, r: Reward, why: String) {
        if self.rewards.len() < 6 {
            self.rewards.push_back((r, why, 0.0));
        }
    }

    // ---------- cinematic mode ----------
    /// Cinematic mode on or off, in a match.
    pub(crate) fn cine_toggle(&mut self) {
        // one camera at a time: the cinematic one or the phone's
        if self.cine.is_none() && self.ar.is_some() {
            self.ar_toggle(false);
        }
        if self.cine.take().is_none() {
            self.cine = Some(crate::cine::Cine::new(now_ms() as u32));
        } else {
            self.cam_snap = true;
        }
    }
    // ---------- AR ----------
    /// AR can be turned on: the phone's camera on Android; the made-up one (debug `ar:sim`) anywhere.
    pub(crate) fn ar_available(&self) -> bool {
        (cfg!(target_os = "android") || self.ar.is_some()) && !self.spectating()
    }
    /// Where you stand in AR, life-size: the spot of your player whose throw it is, or your first.
    fn ar_home(&self) -> Vec3 {
        let g = &self.game;
        let t = self.persp();
        let tm = &g.teams[t];
        if g.turn == t && g.my_players[t][tm.idx] {
            return tm.homes[tm.idx];
        }
        tm.homes[(0..3).find(|&i| g.my_players[t][i]).unwrap_or(tm.idx)]
    }
    /// AR: you're standing where the thrower would, life-size: you aim from your own eyes, and throw
    /// where you face.
    pub(crate) fn ar_pov(&self) -> bool {
        let Some(a) = self.ar.as_ref().filter(|_| self.cam.vp.is_some()) else { return false };
        let g = &self.game;
        let hm = g.teams[g.turn].homes[g.teams[g.turn].idx];
        a.scale() > 0.6 && vec3(self.cam.pos.x - hm.x, 0.0, self.cam.pos.z - hm.z).length() < 1.2
    }
    pub(crate) fn ar_toggle(&mut self, sim: bool) {
        if let Some(mut a) = self.ar.take() {
            a.stop();
            self.cam_snap = true;
        } else {
            self.cine = None;
            self.ar = Some(crate::ar::Ar::start(sim));
        }
    }
    /// AR is showing the match on the floor (placed or being placed), not the game's own camera.
    pub(crate) fn ar_shown(&self) -> bool {
        self.ar.as_ref().map_or(false, |a| a.img.is_some())
    }
    /// AR: the match is being put down or moved: taps are for that, not throws.
    pub(crate) fn ar_placing(&self) -> bool {
        self.ar.as_ref().map_or(false, |a| a.mode != crate::ar::Mode::Placed)
    }
    /// AR over the camera's picture (not the arena round you: `Ar::arena`).
    fn ar_bg(&self) -> bool {
        self.ar.as_ref().map_or(false, |a| a.img.is_some() && !a.arena)
    }
    /// Cinematic mode is on: only DRINK and the run pads stay on screen, nothing marks up the world. Your own
    /// throw too (the camera is yours then, to aim by, but the screen stays clean: the ball and a flick).
    pub(crate) fn cine_clean(&self) -> bool {
        self.cine.is_some() && !self.spectating()
    }
    /// A spectator's camera.
    pub(crate) fn spect_mode(&mut self, m: SpecMode) {
        if m == SpecMode::Free && self.spect.mode != SpecMode::Free {
            self.spect.take_over(self.cam_pos, self.cam_look);
        }
        if m != SpecMode::Director {
            self.cine = None;
        }
        self.spect.mode = m;
    }

    // ---------- quick messages ----------
    pub(crate) fn send_qm(&mut self, i: usize) {
        if !self.save.unlocked(save::Unlock::Quick(i)) {
            return;
        }
        if self.time - self.qm_sent < 1.2 {
            return;
        }
        self.qm_sent = self.time;
        self.menu = MatchMenu::None;
        let me = self.net.as_ref().map(|n| n.id);
        self.show_qm(me, i);
        match self.game.mode {
            Mode::Online => {
                if let (Some(n), Some(id)) = (self.net.as_mut(), me) {
                    let _ = id;
                    n.send(ToServer::Qm { i: i as u8 });
                }
            }
            Mode::Cpu => {
                if self.game.rng.f() < 0.45 {
                    let reply = [0usize, 1, 6, 7, 8, 4][(self.game.rng.f() * 6.0) as usize % 6];
                    self.cpu_qm = Some((reply, 0.9 + self.game.rng.f() * 0.9));
                }
            }
            _ => {}
        }
    }
    /// Do an emote: right here, and on everyone else's screen.
    pub(crate) fn send_emote(&mut self, i: usize) {
        if !self.save.unlocked(save::Unlock::Emote(i)) {
            return;
        }
        if self.time - self.emote_sent < 1.0 {
            return;
        }
        self.emote_sent = self.time;
        self.menu = MatchMenu::None;
        let me = self.net.as_ref().map(|n| n.id);
        if !self.show_emote(me, i) {
            self.hint = Some(("Your players are busy right now".into(), 1.4));
            return;
        }
        if self.game.mode == Mode::Online {
            if let Some(n) = self.net.as_mut() {
                n.send(ToServer::Emote { i: i as u8 });
            }
        }
        // aiming, your own player is behind the camera
        if self.game.local_aiming() {
            self.hint = Some((format!("A teammate does: {}", crate::anim::EMOTES[i].0), 1.4));
        }
    }
    /// A member's team and the players with their name over them (all three offline).
    fn players_of(&self, id: u32) -> Option<(usize, game::Who)> {
        let n = self.net.as_ref()?;
        let m = n.members.iter().find(|m| m.id == id && m.team < net::SPECTATOR)?;
        let t = m.team as usize;
        Some((t, net::owned(&n.members, t, id)))
    }
    /// All of their own players do it (all three offline), each a beat after the last; busy ones sit it out.
    pub(crate) fn show_emote(&mut self, from: Option<u32>, i: usize) -> bool {
        let (t, who) = match (self.game.mode, from, self.net.as_ref()) {
            (Mode::Online, Some(id), Some(n)) => {
                if self.qm_muted && id != n.id {
                    return false;
                }
                let Some(tw) = self.players_of(id) else { return false };
                tw
            }
            _ => (self.game.my_team.unwrap_or(0), game::ALL),
        };
        let g = &mut self.game;
        let aiming = matches!(g.state, State::Aim | State::CpuAim) && g.turn == t;
        let idx = g.teams[t].idx;
        let free: Vec<usize> = (0..3).filter(|p| who[*p] && !g.teams[t].out[*p] && !(aiming && idx == *p) && g.teams[t].players[*p].anim.mode == crate::game::AMode::Idle).collect();
        for (n, &p) in free.iter().enumerate() {
            let a = &mut g.teams[t].players[p].anim;
            a.emote = i as u8 + 1;
            // a negative time is a wait: the pose only starts at 0
            a.emote_t = -0.25 * n as f32;
            self.audio.emote(i, g.teams[t].players[p].pos, 0.25 * n as f32);
        }
        !free.is_empty()
    }
    /// Say something typed to everyone in the room (lobby or match): in the chat, and over your player.
    pub(crate) fn send_chat(&mut self) {
        let text = flunkiebal_core::proto::clean_chat(&self.chat_in);
        if text.is_empty() || self.time - self.chat_sent < 0.45 {
            return;
        }
        let now = self.time;
        let Some(n) = self.net.as_mut().filter(|n| n.in_room) else { return };
        self.chat_sent = now;
        self.chat_in.clear();
        n.send(ToServer::Chat { text: text.clone() });
        let me = n.id;
        n.said(me, text.clone(), now);
        crate::audio::ui(Cue::Pop);
        self.show_chat(me, text);
    }
    /// A typed message over the player of whoever said it, in a match.
    pub(crate) fn show_chat(&mut self, from: u32, text: String) {
        if !matches!(self.screen, Screen::Playing | Screen::Paused | Screen::Over) || self.game.mode != Mode::Online {
            return;
        }
        let Some((t, p, _)) = self.bubble_spot(Some(from)) else { return };
        self.bubbles.retain(|b| !(b.t == t && b.i == p));
        let b = Bubble { t, i: p, msg: 0, text: Some(text), life: 0.0 };
        self.bubbles.push(Bubble { life: b.dur(), ..b });
    }
    /// Which player a member's bubble goes over (and their voice): their own player, the one still on the
    /// pitch if they can. Offline, this player's.
    fn bubble_spot(&self, from: Option<u32>) -> Option<(usize, usize, usize)> {
        match (self.game.mode, from, self.net.as_ref()) {
            (Mode::Online, Some(id), Some(n)) => {
                let m = n.members.iter().find(|m| m.id == id)?;
                if self.qm_muted && id != n.id {
                    return None;
                }
                let voice = m.look[4] as usize;
                let (t, who) = self.players_of(id)?;
                let k = (0..3).find(|&i| who[i] && !self.game.teams[t].out[i]).or_else(|| (0..3).find(|&i| who[i])).unwrap_or(0);
                Some((t, k, voice))
            }
            _ => Some((0, 0, self.save.profile.voice)),
        }
    }
    /// Show (and say) a quick message. `from` is a member id online; None means this player offline.
    pub(crate) fn show_qm(&mut self, from: Option<u32>, i: usize) {
        let Some((t, p, voice_ix)) = self.bubble_spot(from) else { return };
        self.add_bubble(t, p, i, voice_ix);
    }
    pub(crate) fn add_bubble(&mut self, t: usize, p: usize, i: usize, voice_ix: usize) {
        self.bubbles.retain(|b| !(b.t == t && b.i == p));
        self.bubbles.push(Bubble { t, i: p, msg: i, text: None, life: 2.6 });
        if self.save.settings.voices && (cfg!(target_arch = "wasm32") || cfg!(target_os = "android")) {
            let (txt, lang) = voice::QM_SAY[i % 9];
            let (_, pitch, rate) = save::VOICES[voice_ix % 4];
            voice::speak(txt, lang, pitch, rate, self.audio.volume.max(0.05));
        } else {
            crate::audio::ui(Cue::Pop);
        }
    }

    // ---------- stats ----------
    fn stats_begin(&mut self) {
        let g = &self.game;
        if g.train.is_some() || g.tut.is_some() {
            self.stats_cur = None;
            return;
        }
        let team = if g.mode == Mode::Hot { None } else { g.my_team };
        let mode = match g.mode {
            Mode::Hot => "hot",
            Mode::Online => "online",
            _ => "cpu",
        };
        let mut rec = MatchRec { t: now_ms(), mode: mode.into(), diff: g.diff, arena: self.match_arena.id().into(), ..Default::default() };
        if let (Some(n), Some(t)) = (self.net.as_ref(), team) {
            rec.opp = n.humans(1 - t as u8).iter().map(|m| m.name.clone()).take(3).collect();
        }
        self.stats_cur = Some(StatsCur { rec, team, t0: self.time, prev: team.map_or([0.0; 3], |t| g.teams[t].beers), ..Default::default() });
    }
    fn stats_tick(&mut self) {
        let evs = std::mem::take(&mut self.game.stat_ev);
        let Some(c) = self.stats_cur.as_mut() else { return };
        let g = &self.game;
        for e in evs {
            match e {
                StatEv::Throw { team, idx } => {
                    c.last_mine = Some(team) == c.team && g.my_players[team][idx];
                    if c.last_mine {
                        c.rec.throws += 1;
                    }
                }
                StatEv::Hit { team, ring, curve } => {
                    if Some(team) == c.team && c.last_mine {
                        c.rec.hits += 1;
                        match ring {
                            3 => c.rec.exc += 1,
                            2 => c.rec.great += 1,
                            1 => c.rec.nice += 1,
                            _ => {}
                        }
                        if curve {
                            c.rec.curve += 1;
                        }
                    }
                    if c.team.is_some() && Some(team) != c.team {
                        c.run_start = self.time;
                    }
                }
                StatEv::Stop => {
                    if c.run_start > 0.0 {
                        let d = (self.time - c.run_start) as f32;
                        if d > 1.0 && d < 120.0 && (c.rec.fast_run == 0.0 || d < c.rec.fast_run) {
                            c.rec.fast_run = (d * 10.0).round() / 10.0;
                        }
                        c.run_start = 0.0;
                    }
                }
                StatEv::Straf { team } => {
                    if Some(team) == c.team {
                        c.rec.straf += 1
                    }
                }
                StatEv::Unseen { team } => {
                    if Some(team) == c.team {
                        c.rec.dodged += 1
                    }
                }
                StatEv::Sneak { team } => {
                    if Some(team) == c.team {
                        c.rec.sneaks += 1
                    }
                }
                StatEv::Over { .. } => {}
            }
        }
        if let Some(t) = c.team {
            let b = g.teams[t].beers;
            for i in 0..3 {
                if g.my_players[t][i] {
                    let d = c.prev[i] - b[i];
                    if d > 0.0 && d < 0.5 {
                        c.rec.litres += d * 0.5; // a bottle is half a litre
                    }
                }
            }
            c.prev = b;
        }
    }
    /// The match is over: file it and hand out XP.
    fn stats_end(&mut self, winner: usize) {
        let Some(mut c) = self.stats_cur.take() else { return };
        let g = &self.game;
        if g.mirror {
            // a guest only sees the scoreboard: count the team's throws and hits
            if let Some(t) = c.team {
                c.rec.throws = g.teams[t].throws;
                c.rec.hits = g.teams[t].hits;
            }
        }
        let mut parts = Vec::new();
        let n = match c.team {
            None => {
                parts.push("Pass-and-play match 25".into());
                25
            }
            Some(t) => {
                let mut n = 40;
                parts.push("Match 40".to_string());
                if winner == t {
                    n += 60;
                    parts.push("Win 60".into());
                }
                if c.rec.hits > 0 {
                    n += 10 * c.rec.hits;
                    parts.push(format!("{} {} {}", c.rec.hits, if c.rec.hits > 1 { "hits" } else { "hit" }, 10 * c.rec.hits));
                }
                if c.rec.sneaks > 0 {
                    n += 15 * c.rec.sneaks;
                    parts.push(format!("{} sneaky sip{} {}", c.rec.sneaks, if c.rec.sneaks > 1 { "s" } else { "" }, 15 * c.rec.sneaks));
                }
                n
            }
        };
        c.rec.win = c.team.map(|t| t == winner);
        c.rec.winner = g.teams[winner].name.into();
        c.rec.dur = (self.time - c.t0) as u32;
        c.rec.litres = (c.rec.litres * 100.0).round() / 100.0;
        if self.save.locked() {
            // logged out: played, not kept
            self.last_xp = None;
            return;
        }
        self.save.matches.push(c.rec);
        let extra = self.save.matches.len().saturating_sub(save::STATS_MAX);
        if extra > 0 {
            self.save.matches.drain(..extra);
        }
        self.last_xp = Some(self.save.add_xp(n, parts));
        self.reward(Reward::Xp { n }, String::new());
        self.level_sound(2.6);
    }
    /// Up a level: bells, once the results are on screen.
    fn level_sound(&mut self, delay: f32) {
        if self.last_xp.as_ref().map_or(false, |x| x.after.lv > x.before.lv) {
            self.audio.play(Cue::LevelUp, crate::audio::Play { gain: 0.5, delay, ..Default::default() });
        }
    }
    fn train_end(&mut self, k: Drill, v: f32, note: String) {
        let prev = self.save.train_pb[k.idx()];
        let rec = match prev {
            None => true,
            Some(p) => {
                if k == Drill::Throw {
                    v > p
                } else {
                    v < p
                }
            }
        };
        if self.save.locked() {
            self.last_xp = None;
            self.train_res = Some((k, v, note, false, prev));
            return;
        }
        if rec {
            self.save.train_pb[k.idx()] = Some(v);
        }
        let parts = if rec { vec!["Drill 25".to_string(), "Record 25".to_string()] } else { vec!["Drill 25".to_string()] };
        self.last_xp = Some(self.save.add_xp(if rec { 50 } else { 25 }, parts));
        self.earn(net::EARN_DRILL, rec as u32);
        // the drill's leaderboard: our best (also one set before we were online)
        if let Some(best) = self.save.train_pb[k.idx()].filter(|_| self.save.online() && self.social.ready) {
            self.social.send(ToServer::Drill { kind: k.idx() as u8, v: best });
        }
        self.level_sound(1.2);
        self.train_res = Some((k, v, note, rec, prev));
        self.save.store();
    }
    pub(crate) fn finish_tutorial(&mut self) {
        if !self.save.tut_done {
            self.save.tut_done = true;
            let r = self.save.add_xp(50, vec!["Tutorial 50".into()]);
            let (title, sub) = if self.save.locked() { ("Tutorial complete".into(), "Log in to earn XP".into()) } else { (format!("+{} XP", r.gain), "Tutorial complete".into()) };
            self.banner = Some((game::Banner { title, sub, dur: 1.8, straf: false }, 0.0));
        }
        self.save.store();
    }

    // ---------- online ----------
    pub(crate) fn net_connect(&mut self) -> bool {
        if !self.save.online() {
            self.net_err = "Log in to play online".into();
            return false;
        }
        if self.net.as_ref().map_or(false, |n| n.sock.state() < 2) {
            return true;
        }
        match Net::connect(&save::server(), self.time) {
            Ok(n) => {
                self.net = Some(n);
                self.net_err.clear();
                true
            }
            Err(e) => {
                self.net_err = e;
                false
            }
        }
    }
    /// The connection to the server is always there (once you may play online), so hosting, joining and
    /// finding a match don't wait for one. When it goes it comes back by itself, sooner at first.
    fn net_keep(&mut self) {
        if !self.save.online() {
            if let Some(n) = self.net.take() {
                n.sock.close();
            }
            return;
        }
        if self.net.is_none() && self.time >= self.net_retry.0 {
            let tries = self.net_retry.1;
            self.net_retry = (self.time + (1.0 + tries as f64 * 2.0).min(15.0), tries + 1);
            if let Ok(n) = Net::connect(&save::server(), self.time) {
                self.net = Some(n);
            }
        }
        if self.net.as_ref().map_or(false, |n| n.sock.state() == 1 && n.last_rx > n.opened) {
            self.net_retry.1 = 0;
        }
    }
    /// Our friend code and secret, if we have them for this server.
    fn account_here(&self) -> (String, String) {
        let a = &self.save.account;
        if a.0 == save::server() {
            (a.1.clone(), a.2.clone())
        } else {
            Default::default()
        }
    }
    pub(crate) fn net_host(&mut self) {
        if !self.net_connect() {
            return;
        }
        let (name, look, me) = (self.save.profile.name.clone(), self.my_look(), self.account_here());
        let wear = self.my_wear();
        self.net.as_mut().unwrap().send(ToServer::Host { v: net::PROTOCOL, name, look, me, wear, beer: self.save.my_beer(), ball: self.save.my_ball() });
    }
    /// Join a room; one whose match is already on (or full) seats you as a spectator.
    pub(crate) fn net_join(&mut self, code: &str) {
        self.net_enter(code, false);
    }
    /// Come in to watch.
    pub(crate) fn net_watch(&mut self, code: &str) {
        self.net_enter(code, true);
    }
    fn net_enter(&mut self, code: &str, watch: bool) {
        if !self.net_connect() {
            return;
        }
        let (name, look, me) = (self.save.profile.name.clone(), self.my_look(), self.account_here());
        let wear = self.my_wear();
        self.net.as_mut().unwrap().send(ToServer::Join { v: net::PROTOCOL, code: code.to_string(), name, look, me, wear, beer: self.save.my_beer(), ball: self.save.my_ball(), watch });
    }
    /// Watching this room's match (not playing in it).
    pub(crate) fn spectating(&self) -> bool {
        self.game.mode == Mode::Online && self.net.as_ref().is_some_and(|n| n.in_room && n.members.iter().any(|m| m.id == n.id && m.team >= net::SPECTATOR))
    }
    /// Look for a match with whoever else is (matchmaking).
    pub(crate) fn net_queue(&mut self) {
        if !self.net_connect() {
            return;
        }
        let (name, look, me) = (self.save.profile.name.clone(), self.my_look(), self.account_here());
        let (wear, beer, ball) = (self.my_wear(), self.save.my_beer(), self.save.my_ball());
        let now = self.time;
        let n = self.net.as_mut().unwrap();
        n.queued = Some((1, now));
        n.send(ToServer::Queue { v: net::PROTOCOL, name, look, me, wear, beer, ball });
    }
    pub(crate) fn net_unqueue(&mut self) {
        if let Some(n) = self.net.as_mut() {
            n.queued = None;
            n.send(ToServer::Unqueue);
        }
    }
    pub(crate) fn net_list(&mut self) {
        if !self.net_connect() {
            return;
        }
        self.net.as_mut().unwrap().send(ToServer::List);
    }
    pub(crate) fn net_open(&mut self, open: bool) {
        if let Some(n) = self.net.as_mut() {
            n.open = open;
            n.send(ToServer::Open { open });
        }
    }
    pub(crate) fn leave_online(&mut self) {
        // a new room starts as an ordinary match
        self.tourney_pick = 0;
        if let Some(n) = self.net.as_mut() {
            if n.in_room {
                n.send(ToServer::Leave);
            }
            // the connection stays, for the next match
            n.leave_room();
            if n.reconnect.is_some() {
                // it was down while in the room: start afresh rather than resume a seat we just gave up
                n.sock.close();
                self.net = None;
                self.net_retry.0 = 0.0;
            }
        }
        self.game.mirror = false;
        self.game.net_pause = None;
        self.game.pred = Default::default();
    }
    /// Join a tournament team in the lobby.
    pub(crate) fn net_squad(&mut self, sq: u8) {
        if let Some(n) = self.net.as_mut() {
            n.send(ToServer::Squad { squad: sq });
        }
    }
    pub(crate) fn net_set_team(&mut self, t: u8) {
        if let Some(n) = self.net.as_mut() {
            n.send(ToServer::Team { team: t });
        }
    }
    /// Say yes (or no) to the bet on the table.
    pub(crate) fn bet_agree(&mut self, yes: bool) {
        if let Some(n) = self.net.as_mut() {
            n.send(ToServer::BetAgree { yes });
        }
    }
    /// Back a team (0 coins: take it back).
    pub(crate) fn side_bet(&mut self, team: u8, coins: u32) {
        if let Some(n) = self.net.as_mut() {
            n.send(ToServer::SideBet { team, coins });
        }
    }
    /// Host: ask the server to start (or restart) the match.
    pub(crate) fn net_start(&mut self) {
        if let Some(n) = self.net.as_mut() {
            n.send(ToServer::Start);
        }
    }
    /// The online match can't go on for us: back to the online screen, and say why.
    fn net_out(&mut self, msg: String) {
        let was_playing = matches!(self.screen, Screen::Playing | Screen::Paused | Screen::Over) && self.game.mode == Mode::Online;
        if let Some(n) = self.net.as_mut() {
            if n.reconnect.is_some() || n.sock.state() == 2 {
                // a connection that's down starts afresh in the background
                n.sock.close();
                self.net = None;
                self.net_retry.0 = 0.0;
            } else {
                n.leave_room();
            }
        }
        self.game.mirror = false;
        self.game.net_pause = None;
        self.game.pred = Default::default();
        if was_playing {
            self.go_home(View::Menu);
            self.screen = Screen::Play;
            self.step = PlayStep::Online;
        }
        self.net_err = msg;
    }
    fn social_poll(&mut self) {
        let (status, room) = match self.net.as_ref() {
            Some(n) if n.in_room && n.phase == net::PHASE_PLAYING => (net::STATUS_MATCH, n.code.clone()),
            Some(n) if n.in_room => (net::STATUS_LOBBY, n.code.clone()),
            _ => (net::STATUS_FREE, String::new()),
        };
        let url = save::server();
        // never a new account by just connecting: logged out, the connection waits for a login; a
        // session that's gone is logged out
        let only = true;
        if !self.save.logged_in() && !self.save.account.1.is_empty() {
            // a phone's own account from before logging in was needed: gone from the server
            self.save.account = Default::default();
            self.save.store();
        }
        if only && !self.save.user.is_empty() && self.save.account.0 != url {
            // logged in on another server: not here
            self.save.log_out();
        }
        let (code, secret) = if self.save.account.0 == url { (self.save.account.1.clone(), self.save.account.2.clone()) } else { (String::new(), String::new()) };
        let name = self.save.profile.name.clone();
        for got in self.social.poll(self.time, &url, (&code, &secret), &name, (status, &room), only) {
            match got {
                Got::Me { code: c, secret: s, user, name } => {
                    // with a password, the save keeps the username as typed: it's the player's name
                    let user = if user.is_empty() { user } else { name };
                    if !user.is_empty() && !self.save.logged_in() && c != code && !save::needs_login() {
                        // a phone logs in to an account of its own: keep its own player for when it logs out
                        self.save.device = Some((self.save.account.clone(), self.save.progress(), self.save.rev));
                    }
                    if !user.is_empty() && c != code {
                        // another account than the one this progression belongs to
                        self.save.rev = 0;
                    }
                    if (c.as_str(), s.as_str(), user.as_str()) != (code.as_str(), secret.as_str(), self.save.user.as_str()) {
                        self.save.account = (url.clone(), c, s);
                        self.save.user = user;
                        self.save.store();
                    }
                    self.prog_synced = false;
                    self.login_pass.clear();
                }
                Got::Progress { rev, data } => self.take_progress(rev, data),
                Got::Wallet { coins, owned, gain, why } => {
                    if (coins, &owned) != (self.save.coins, &self.save.owned) {
                        self.save.coins = coins;
                        self.save.owned = owned;
                        self.save.store();
                    }
                    if gain != 0 {
                        self.reward(Reward::Coins { n: gain, total: coins }, why);
                    }
                }
                Got::Rating { mmr, delta } => self.reward(Reward::Mmr { mmr, delta }, String::new()),
                Got::LoggedOut => {
                    self.save.log_out();
                    self.name_edit = self.save.profile.name.clone();
                }
            }
        }
        if self.save.logged_in() && !self.save.locked() && self.save.profile.name != self.save.user {
            // logged in, the username is the name, whatever the progression said
            self.save.profile.name = self.save.user.clone();
            self.name_edit = self.save.user.clone();
            self.save.store();
        }
        self.push_progress();
        // a message from someone: a word on screen, unless you're in the chat
        if let Some((who, text)) = self.social.toast.take() {
            let short: String = text.chars().take(40).collect();
            self.banner = Some((game::Banner { title: who, sub: short, dur: 2.4, straf: false }, 0.0));
            crate::audio::ui(Cue::Pop);
        }
    }
    /// The server's copy of our progression, just after logging in: take it, or keep ours if it's newer.
    fn take_progress(&mut self, rev: u64, data: String) {
        self.prog_synced = true;
        if data.is_empty() {
            // a new account: what was earned before logging in was needed is its start
            if let Some(old) = self.save.legacy.take() {
                self.save.set_progress(&old);
                self.name_edit = self.save.profile.name.clone();
            }
        } else if self.save.rev <= rev && self.save.set_progress(&data) {
            self.save.rev = rev;
            self.prog_sent = data;
            self.name_edit = self.save.profile.name.clone();
            self.save.store();
            return;
        }
        // ours is newer, or the server has none yet: it gets ours
        self.save.rev = self.save.rev.max(rev);
        self.prog_sent.clear();
        self.save.store();
    }
    /// Logged in with a password: keep the server's copy of the progression up to date.
    fn push_progress(&mut self) {
        if !self.save.logged_in() || self.save.locked() || !self.social.ready || !self.prog_synced || self.time - self.prog_t < 2.0 {
            return;
        }
        self.prog_t = self.time;
        let data = self.save.progress();
        if data != self.prog_sent {
            self.save.rev += 1;
            self.save.store();
            self.social.send(ToServer::SProgress { rev: self.save.rev, data: data.clone() });
            self.prog_sent = data;
        }
    }
    pub(crate) fn log_out(&mut self) {
        self.leave_online();
        self.social.log_out();
        self.save.log_out();
        self.name_edit = self.save.profile.name.clone();
        self.prog_sent.clear();
        self.prog_synced = false;
    }
    /// Say yes to an invite: off to that room's lobby.
    pub(crate) fn accept_invite(&mut self) {
        let Some(i) = self.social.invite.take() else { return };
        self.join_invited(&i.room);
    }
    /// Off to a friend's room from the friends list: watch their match, or join their lobby.
    pub(crate) fn go_to_room(&mut self, room: &str, watch: bool) {
        self.join_invited(room);
        if watch && self.pending_join.is_none() {
            // `join_invited` asked to join (a running match seats you as a spectator anyway): say so outright
            self.net_watch(room);
        }
    }
    /// Off to an invite's room, from wherever we are (a match too: a tapped notification).
    fn join_invited(&mut self, room: &str) {
        if !self.save.online() {
            // log in first (the online screen asks), then it's joined
            self.pending_join = Some(room.to_string());
            self.sheet = Sheet::None;
            self.screen = Screen::Play;
            self.step = PlayStep::Online;
            return;
        }
        self.pending_join = None;
        self.leave_online();
        self.game.to_menu();
        self.game.bounds = None;
        self.game.grav = game::G;
        self.view = View::Menu;
        self.sheet = Sheet::None;
        self.screen = Screen::Play;
        self.step = PlayStep::Online;
        self.net_join(room);
    }

    // ---------- notifications, updates, bug reports ----------
    /// A newer build is out, where this one gets it from: the server names the newest, but on a phone
    /// only an APK on the website that may be newer counts (`android::update_check`), and in a browser
    /// only a page that's really served (reloading gives no other).
    pub(crate) fn outdated(&self) -> bool {
        if self.social.latest <= net::APP_BUILD {
            return false;
        }
        #[cfg(target_os = "android")]
        return !matches!(self.update_state.as_str(), "check" | "stale");
        #[cfg(target_arch = "wasm32")]
        return self.served.map_or(false, |b| b > net::APP_BUILD);
        #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
        true
    }
    /// How getting the newest build goes, on a phone (see `android::update_state`).
    pub(crate) fn update_state(&self) -> &str {
        &self.update_state
    }
    /// Get the newest version: on a phone the APK is downloaded and installed, in a browser the page is
    /// loaded again, fresh.
    pub(crate) fn update_app(&mut self) {
        #[cfg(target_os = "android")]
        {
            crate::android::update(net::APK_URL, self.social.latest);
            self.update_state = crate::android::update_state();
        }
        #[cfg(target_arch = "wasm32")]
        if !web_reload(self.served.unwrap_or(self.social.latest), false) {
            if let Some(w) = web_sys::window() {
                let _ = w.location().reload();
            }
        }
    }
    /// When the server names a newer build: is it there to be had yet? Asked again now and then, since
    /// the website or the page may catch up. In a browser the game reloads by itself for a newer page
    /// when nobody's playing: in a tab in the background, or on the main menu.
    fn update_poll(&mut self) {
        let latest = self.social.latest;
        if latest <= net::APP_BUILD {
            return;
        }
        #[cfg(target_os = "android")]
        {
            if self.update_check.0 != latest || self.time - self.update_check.1 > 600.0 {
                self.update_check = (latest, self.time);
                crate::android::update_check(net::APK_URL, latest);
            }
            if self.time - self.update_t > 0.25 {
                self.update_t = self.time;
                self.update_state = crate::android::update_state();
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            if self.served.map_or(true, |b| b <= net::APP_BUILD) && (self.update_check.0 != latest || self.time - self.update_check.1 > 60.0) {
                self.update_check = (latest, self.time);
                if !web_call("flunkiCheckBuild") {
                    // a page without the check (the single-file one): the server's word it is
                    self.served = Some(latest);
                }
            }
            if self.time - self.update_t > 0.5 {
                self.update_t = self.time;
                if let Some(b) = web_served_build() {
                    if self.served != Some(b) {
                        log_str(&format!("update: the server has build {latest}, the page served is build {b}"));
                    }
                    self.served = Some(b);
                }
                let in_room = self.net.as_ref().map_or(false, |n| n.in_room);
                let hidden = web_sys::window().and_then(|w| w.document()).map_or(false, |d| d.hidden());
                let idle = SCREEN.with(|c| c.get()) == 0;
                if self.outdated() && !in_room && (hidden || idle) {
                    self.save.store();
                    web_reload(self.served.unwrap_or(latest), true);
                }
            }
        }
    }
    /// An invite link for the room we're in: the share sheet on a phone, the browser's own where it has
    /// one, otherwise on the clipboard.
    pub(crate) fn share_room(&mut self, ctx: &egui::Context) {
        let Some(code) = self.net.as_ref().filter(|n| n.in_room).map(|n| n.code.clone()) else { return };
        let link = format!("{}{code}", net::JOIN_URL);
        let text = format!("Play FlunkieBal with me! Room {code}: {link}");
        #[cfg(target_os = "android")]
        {
            let _ = ctx;
            crate::android::share(&text);
        }
        #[cfg(target_arch = "wasm32")]
        if !web_share(&text, &link) {
            crate::ui::copy_text(ctx, &link);
            self.lock_note = Some((format!("{} Link copied", crate::icons::CHECK), 1.6));
        }
        #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
        {
            let _ = text;
            crate::ui::copy_text(ctx, &link);
            self.lock_note = Some((format!("{} Link copied", crate::icons::CHECK), 1.6));
        }
    }
    /// Notifications: who the phone checks for in the background, what came in, and what was tapped.
    /// Pick a new profile picture: the phone's picker; in a browser the page already opened its own during
    /// the tap (`ui::PIC_RECTS`); on the desktop, debug `pic:/path.png`.
    pub(crate) fn pick_pic(&mut self) {
        #[cfg(target_os = "android")]
        crate::android::pick_pic();
        #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
        {
            self.hint = Some(("On the desktop: debug pic:/path/to.png".into(), 2.5));
        }
    }
    /// A picked profile picture, from the phone or the page: up to the server with it.
    fn pic_poll(&mut self) {
        #[cfg(target_os = "android")]
        let got = crate::android::take_pic();
        #[cfg(target_arch = "wasm32")]
        let got = web_take_pic();
        #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
        let got: Option<String> = None;
        if let Some(png) = got {
            self.set_pic(png);
        }
    }
    pub(crate) fn set_pic(&mut self, png: String) {
        if !png.is_empty() && !net::pic_ok(&png) {
            self.hint = Some(("That picture didn't work, try another".into(), 2.5));
            return;
        }
        if !(self.save.online() && self.social.ready) {
            self.hint = Some(("Log in to set a picture".into(), 2.5));
            return;
        }
        self.social.send(ToServer::Pic { png: png.clone() });
        // ours at once; the server's answer brings its revision
        let code = self.social.code.clone();
        match net::b64_decode(&png).filter(|b| !b.is_empty()) {
            Some(b) => {
                let rev = self.social.pics.get(&code).map_or(0, |p| p.rev);
                self.social.pics.insert(code, crate::social::Pic { rev, png: b, tex: None });
            }
            None => {
                self.social.pics.remove(&code);
            }
        }
    }
    fn notes_poll(&mut self) {
        self.pic_poll();
        // an invite link that came while logged out: now that we may, off to that room
        if self.save.online() && self.social.ready {
            if let Some(code) = self.pending_join.take() {
                self.join_invited(&code);
            }
        }
        let notes = std::mem::take(&mut self.social.notes);
        let on = self.save.settings.notify && self.save.online();
        // once a little after startup, on the main menu (not over the splash or a match): may we?
        if on && !self.notify_asked && self.time > 4.0 && SCREEN.with(|c| c.get()) == 0 {
            self.notify_asked = true;
            #[cfg(target_os = "android")]
            crate::android::ask_notify(false);
        }
        #[cfg(target_os = "android")]
        {
            let url = save::server();
            let a = &self.save.account;
            let told = if on && a.0 == url && !a.1.is_empty() { (net::http_url(&url), a.1.clone(), a.2.clone(), true) } else { Default::default() };
            if told != self.notes_told {
                crate::android::notes_account(&told.0, &told.1, &told.2, told.3);
                self.notes_told = told;
            }
            for n in &notes {
                crate::android::notify(n);
            }
        }
        // the web: the socket shows them (`web_note_json`), even in a tab in the background
        #[cfg(target_arch = "wasm32")]
        WEB_NOTIFY.with(|w| w.set(on));
        // news while the game is on screen: shown in the game (the phone's or browser's waits for when it isn't)
        if let Some(n) = notes.iter().rev().find(|n| n.kind == net::NOTE_NEWS) {
            self.news = Some((n.name.clone(), n.text.clone(), 8.0));
        }
        if let Some(o) = self.take_open() {
            log_str(&format!("opened from a notification or link: {o}"));
            match o.as_str() {
                _ if o.starts_with("room:") => {
                    self.social.invite = None;
                    self.join_invited(&o[5..]);
                }
                "update" => self.sheet = Sheet::Settings,
                _ if o.starts_with("chat:") => {
                    self.sheet = Sheet::Friends;
                    if self.social.ready {
                        self.social.open(&o[5..]);
                    }
                }
                _ => {}
            }
        }
    }
    /// What a tapped notification asks for, once: "room:CODE", "chat:CODE" or "update". Looked at
    /// twice a second.
    fn take_open(&mut self) -> Option<String> {
        if self.time - self.open_t <= 0.5 {
            return None;
        }
        self.open_t = self.time;
        #[cfg(target_os = "android")]
        return crate::android::take_open();
        #[cfg(target_arch = "wasm32")]
        return web_take_open();
        #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
        None
    }
    /// Whether notifications can be shown: "granted", "ask" (the player can still be asked: on the web
    /// a tap on a switch in `ui::NOTIFY_RECTS` does), "blocked" or "unsupported".
    pub(crate) fn notify_state(&self) -> String {
        #[cfg(target_os = "android")]
        return crate::android::notify_state();
        #[cfg(target_arch = "wasm32")]
        return match web_notify_permission().as_str() {
            "granted" => "granted",
            "default" => "ask",
            "denied" => "blocked",
            _ => "unsupported",
        }
        .into();
        #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
        "unsupported".into()
    }
    /// The player turned notifications on: ask for them if they may not be shown yet. In a browser the
    /// page already asked, during the tap.
    pub(crate) fn ask_notify(&mut self) {
        #[cfg(target_os = "android")]
        crate::android::ask_notify(true);
    }
    /// What goes with a bug report besides what the player wrote.
    pub(crate) fn bug_info(&self) -> String {
        let g = &self.game;
        let platform = if cfg!(target_os = "android") {
            "android"
        } else if cfg!(target_arch = "wasm32") {
            "web"
        } else {
            "desktop"
        };
        #[cfg(target_arch = "wasm32")]
        let agent = web_sys::window().and_then(|w| w.navigator().user_agent().ok()).unwrap_or_default();
        #[cfg(not(target_arch = "wasm32"))]
        let agent = String::new();
        let online = self.net.as_ref().map_or("no connection".to_string(), |n| format!("socket={} room={} phase={} rtt={:.0}ms reconnecting={}", n.sock.state(), if n.in_room { n.code.as_str() } else { "-" }, n.phase, n.rtt * 1000.0, n.reconnect.is_some()));
        let mut s = format!(
            "build {} ({}), protocol {}, newest {}\n{agent}\nscreen={:?} sheet={:?} mode={:?} state={:?} turn={} mirror={} arena={:?}\n{online}\nfps={:.0} scale={:.2} logged_in={} friends_ready={}\n--- log ---\n",
            net::APP_BUILD,
            platform,
            net::PROTOCOL,
            self.social.latest,
            self.screen,
            self.sheet,
            g.mode,
            g.state,
            g.turn,
            g.mirror,
            self.match_arena,
            1.0 / self.fps_dt.max(1e-3),
            self.render_scale,
            self.save.logged_in(),
            self.social.ready
        );
        for l in recent_log() {
            s.push_str(&l);
            s.push('\n');
        }
        let max = net::BUG_INFO;
        if s.chars().count() > max {
            // the newest lines matter most
            s = s.chars().rev().take(max).collect::<Vec<_>>().into_iter().rev().collect();
        }
        s
    }
    pub(crate) fn send_bug(&mut self) {
        let text: String = self.bug_text.trim().chars().take(net::BUG_TEXT).collect();
        let info = self.bug_info();
        if !self.social.send_bug(self.time, text, info) {
            self.social.bug_res = Some((false, "Can't reach the server right now, try again in a moment".into()));
        }
    }
    fn net_poll(&mut self) {
        // offline nobody reads these
        self.game.net_ev.clear();
        self.net_keep();
        let now = self.time;
        let Some(n) = self.net.as_mut() else { return };
        if !n.try_reconnect(now) {
            self.net_out("Couldn't get back into the match: the connection stayed down".into());
            return;
        }
        n.flush();
        let mut inbox = Vec::new();
        while let Some(s) = n.sock.recv() {
            inbox.push(s);
        }
        if !inbox.is_empty() {
            n.last_rx = now;
        }
        // back from a sleep there's a pile of snapshots; only the last is worth hearing
        let snaps = inbox.iter().filter(|s| s.0.starts_with("{\"t\":\"snap\"")).count();
        let mut seen = 0;
        for (s, at) in inbox {
            let Ok(m) = serde_json::from_str::<FromServer>(&s) else {
                log_str(&format!("unreadable message from the server: {}", s.chars().take(80).collect::<String>()));
                continue;
            };
            if let FromServer::Pong { c } = m {
                let Some(n) = self.net.as_mut() else { return };
                if c == 0.0 {
                    continue; // the socket's own keepalive
                }
                let r = ((at - c) / 1000.0).max(0.0) as f32;
                n.rtt = if n.rtt == 0.0 { r } else { n.rtt * 0.7 + r * 0.3 };
                self.game.pred.rtt = n.rtt.min(0.5);
            } else if matches!(m, FromServer::Snap { .. }) {
                seen += 1;
                self.net_snap(m, seen == snaps || snaps < 4);
            } else {
                self.net_msg(m);
            }
        }
        let Some(n) = self.net.as_mut() else { return };
        // a dead connection doesn't always say so
        let st = n.sock.state();
        let stale = st == 1 && now - n.last_rx > net::DEAD_AFTER;
        let lost = st == 2 || stale || (st == 0 && now - n.opened > 8.0 && n.reconnect.is_none());
        if lost && n.reconnect.is_none() {
            if n.in_room && !n.token.is_empty() {
                log_str(&format!("connection lost (stale={stale}); reconnecting"));
                n.sock.close();
                n.reconnect = Some(net::Reconnect { since: now, next: now, tries: 0, started: now });
            } else {
                // not in a match: nothing to tell, it just comes back in the background
                n.sock.close();
                self.net = None;
                return;
            }
        }
        if n.sock.state() == 1 && now - n.ping_t > 1.0 {
            n.ping_t = now;
            let (s, d) = (self.game.pred.last_q, self.game.pred.digest);
            n.send(ToServer::Hb { c: now_ms(), r: n.rtt, s, d });
        }
        // the host's choices in the lobby
        if n.host() && n.phase != net::PHASE_PLAYING {
            let (arena, diff, stake, bet, tourney) = (if self.arena_random { "random" } else { self.arena.id() }, self.save.diff as u8, self.stake, self.bet_kind, self.tourney_pick);
            if n.arena_asked != arena || n.diff != diff || n.stake != stake || n.bet_kind != bet || n.tourney_asked != tourney {
                n.arena_asked = arena.into();
                n.diff = diff;
                n.stake = stake;
                n.bet_kind = bet;
                n.tourney_asked = tourney;
                n.send(ToServer::Config { arena: arena.into(), diff, stake, bet, tourney });
            }
        }
    }
    /// Take a snapshot. A new match number means the server has started a new match.
    fn net_snap(&mut self, m: FromServer, sound: bool) {
        let FromServer::Snap { a, s } = m else { return };
        // one still on its way when we left: we're not in that match any more (taking it as a new match
        // would put us back in, with no more snapshots coming)
        let Some(n) = self.net.as_ref().filter(|n| n.in_room) else { return };
        let new_match = s.m != self.game.pred.match_id;
        if new_match {
            self.match_arena = ArenaKey::from_id(&n.arena);
            self.game.bounds = self.match_arena.bounds();
            self.game.grav = self.match_arena.gravity();
            self.game.mirror_begin(s.m);
            self.game.banners.clear();
            net::set_sides(&mut self.game, &n.members, Some(n.id));
            self.after_start();
            self.stats_begin();
        }
        let was = self.game.state;
        let sxs = self.game.apply_snapshot(&s, a);
        if new_match {
            // the server's kick-off: in step with it, or none when we come in on a match already going
            self.intro_t = if s.ko > 0.0 && self.intro_t >= 0.0 { (game::KICKOFF - s.ko).max(0.0) } else { -1.0 };
        }
        if sound {
            for x in sxs {
                self.play(x);
            }
        }
        if self.game.state == State::Over && was != State::Over && self.screen == Screen::Playing {
            self.over_t = 1.5;
        }
    }
    fn net_msg(&mut self, m: FromServer) {
        let Some(n) = self.net.as_mut() else { return };
        match m {
            FromServer::Welcome { code, id, token, resumed } => {
                n.code = code;
                n.id = id;
                n.token = token;
                n.in_room = true;
                n.reconnect = None;
                // found one: no longer looking
                n.queued = None;
                self.net_err.clear();
                if resumed {
                    // nothing we pressed before the break counts any more
                    self.game.pred.sent_n = 0;
                    self.game.pred.hold_n = 0;
                    self.game.pred.pad_n = 0;
                    self.game.pred.throw_n = 0;
                    self.game.pred.last_q = 0;
                    self.banner = Some((game::Banner { title: "Back in".into(), sub: "Connection restored".into(), dur: 1.4, straf: false }, 0.0));
                }
            }
            // left already: what was still on its way about that room isn't ours any more
            FromServer::Roster { .. } | FromServer::Bets { .. } | FromServer::Tourney { .. } if !n.in_room => {}
            FromServer::Roster { members, host, arena, diff, phase, open, stake, tourney, mm } => {
                n.tourney_size = tourney;
                n.mm = mm;
                n.members = members;
                n.stake = stake;
                n.host_id = host;
                n.arena = arena;
                n.diff = diff;
                n.phase = phase;
                n.open = open;
                if !n.host() {
                    self.arena = ArenaKey::from_id(&n.arena);
                }
                if phase != net::PHASE_LOBBY && self.game.mirror {
                    net::set_sides(&mut self.game, &n.members, Some(n.id));
                }
                // the match is over and the room a lobby again: everyone goes back to it
                if phase == net::PHASE_LOBBY && matches!(self.screen, Screen::Over | Screen::Playing | Screen::Paused) && self.game.mode == Mode::Online {
                    self.to_lobby();
                }
            }
            FromServer::Status { l } => n.status = l,
            FromServer::Bets { kind, stake, agreed, sides } => {
                // a new bet on the table, or someone said yes: a little sound for it
                let more = agreed.len() > n.bet.agreed.len() || sides.len() > n.bet.sides.len();
                n.bet = net::BetState { kind, stake, agreed, sides };
                if more {
                    crate::audio::ui(Cue::Chime);
                }
            }
            FromServer::Notice { title, sub } => {
                self.banner = Some((game::Banner { title, sub, dur: 2.2, straf: false }, 0.0));
            }
            FromServer::Reject { n: which, why } => {
                let p = &mut self.game.pred;
                if p.throw_n == which {
                    p.throw_n = 0;
                }
                self.hint = Some((why, 1.6));
            }
            FromServer::Rooms { rooms } => n.rooms = rooms,
            FromServer::Err { msg, fatal } => {
                if fatal {
                    self.net_out(msg);
                } else if self.screen == Screen::Playing {
                    self.hint = Some((msg, 1.8));
                } else {
                    self.net_err = msg;
                }
            }
            FromServer::Closed { why } => self.net_out(why),
            FromServer::Pong { .. } => {}
            FromServer::Latest { build } => self.social.latest = build,
            FromServer::Aim { p, from } => {
                let now = self.time;
                self.remote_aim = Some((from, Vec3::from_array(p), now));
            }
            FromServer::Queued { n: count, wait } => {
                let now = self.time;
                n.queued = (count > 0).then(|| (count, now - wait as f64));
            }
            FromServer::Tourney { tourney } => {
                // a match won (or the whole thing): cheers
                let before = n.tourney.as_ref().map_or(0, |t| t.results.len());
                if tourney.results.len() > before || tourney.champion.is_some() {
                    crate::audio::ui(Cue::Chime);
                }
                n.tourney = Some(tourney);
            }
            FromServer::Emote { i, from } => {
                if (i as usize) < crate::anim::EMOTES.len() {
                    self.show_emote(Some(from), i as usize);
                }
            }
            FromServer::Chat { text, from } => {
                let text = flunkiebal_core::proto::clean_chat(&text);
                let muted = self.qm_muted;
                let now = self.time;
                if let Some(n) = self.net.as_mut().filter(|n| !text.is_empty() && !(muted && from != n.id)) {
                    n.said(from, text.clone(), now);
                    crate::audio::ui(Cue::Pop);
                    self.show_chat(from, text);
                }
            }
            FromServer::Qm { i, from } => {
                if (i as usize) < voice::QM.len() {
                    self.show_qm(Some(from), i as usize);
                }
            }
            _ => {}
        }
    }

    /// Animate everyone: players follow the ball with their eyes while it is in play.
    fn animate_all(&mut self, dt: f32) {
            let g = &mut self.game;
            let live = matches!(g.state, State::Aim | State::CpuAim | State::Flight | State::Run | State::Stopped);
            let ball = if g.local_aiming() { self.aim_ball } else { g.ball };
            let (turn, idx) = (g.turn, g.teams[g.turn].idx);
            for ti in 0..2 {
                for i in 0..3 {
                    let aiming = matches!(g.state, State::Aim | State::CpuAim) && ti == turn && i == idx;
                    let look = if !live || g.teams[ti].out[i] {
                        None
                    } else if aiming {
                        Some(Vec3::new(0.0, 0.2, 0.0))
                    } else {
                        Some(ball)
                    };
                    crate::anim::animate(&mut g.teams[ti].players[i], dt, look, (ti * 3 + i) as f32 * 0.37);
                }
            }
            crate::anim::animate(&mut g.referee, dt, None, 2.9);
        }

    // ---------- drawing ----------
    /// The light for what's on screen; in the clubhouse building it changes as you walk into the hall.
    fn scene_look(&self, k: ArenaKey) -> arenas::Look {
        if matches!(k, ArenaKey::Hub | ArenaKey::Gym) {
            let z = self.cam.pos.z;
            let g = ((14.4 - z) / 2.0).clamp(0.0, 1.0);
            return arenas::blend(arenas::look(ArenaKey::Hub), arenas::look(ArenaKey::Gym), g * g * (3.0 - 2.0 * g));
        }
        arenas::look(k)
    }
    fn globals(&self, lk: arenas::Look) -> Globals {
        let sun = lk.sun_dir.normalize();
        let e = |c: [f32; 3]| [c[0], c[1], c[2], 0.0];
        let (light_vp, near) = if lk.spot {
            // a bare bulb: shadows spread out from it, straight down over the whole room
            let p = lk.lamps[0].0;
            let view = Mat4::look_at_rh(p, p - Vec3::Y, Vec3::Z);
            (Mat4::perspective_rh(2.7, 1.0, 0.05, 14.0) * view, 0.05)
        } else {
            // the sun (or a ceiling full of lamps): the shadow map follows what the camera looks at (AR: the
            // whole match, wherever the phone is)
            let c = if self.ar_shown() { Vec3::ZERO } else { vec3(self.cam_look.x, 0.0, self.cam_look.z) };
            let view = Mat4::look_at_rh(c + sun * 40.0, c, if sun.y > 0.95 { Vec3::Z } else { Vec3::Y });
            (Mat4::orthographic_rh(-16.0, 16.0, -16.0, 16.0, 1.0, 90.0) * view, 0.0)
        };
        let mut lp = [[0.0; 4]; crate::gfx::NLIGHTS];
        let mut lc = [[0.0; 4]; crate::gfx::NLIGHTS];
        for (i, l) in lk.lamps.iter().enumerate() {
            lp[i] = l.0.extend(l.1).to_array();
            lc[i] = e(l.2);
        }
        let mut rooms = [[0.0; 4]; 4];
        for (i, r) in lk.rooms.iter().enumerate() {
            if let Some((mn, mx)) = r {
                rooms[i * 2] = mn.extend(0.0).to_array();
                rooms[i * 2 + 1] = mx.extend(1.0).to_array();
            }
        }
        Globals {
            view_proj: self.cam.view_proj().to_cols_array_2d(),
            light_vp: light_vp.to_cols_array_2d(),
            cam_pos: self.cam.pos.extend(1.0).to_array(),
            sun_dir: sun.extend(near).to_array(),
            sun_col: e(lk.sun_col),
            sky_top: e(lk.sky_top),
            sky_hor: e(lk.sky_hor),
            ground_col: e(lk.ground),
            fog: lk.fog,
            misc: [(self.time % 3600.0) as f32, 1.0 / 2048.0, lk.exposure, lk.ambient],
            grade: lk.grade,
            lp,
            lc,
            rooms,
        }
    }
}

impl eframe::App for FlunkiApp {
    /// Typing on a phone, keys the keyboard sends as key presses (backspace, enter on some keyboards) come
    /// through the game's input queue rather than to the field they're for: hand them over.
    #[cfg(target_os = "android")]
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if !crate::ui::typing() {
            return;
        }
        raw.events.retain(|e| match e {
            egui::Event::Text(t) | egui::Event::Paste(t) => {
                crate::android::text_insert(t);
                false
            }
            egui::Event::Key { key, pressed, .. } => {
                // Android's key codes
                let code = match key {
                    egui::Key::Backspace => 67,
                    egui::Key::Enter => 66,
                    egui::Key::Delete => 112,
                    egui::Key::ArrowLeft => 21,
                    egui::Key::ArrowRight => 22,
                    _ => return true,
                };
                if *pressed {
                    crate::android::text_key(code);
                }
                false
            }
            _ => true,
        });
    }
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let t_start = now_ms();
        // how long the first frames take: nothing reads the phone's input queue meanwhile
        if self.frames < 4 {
            self.frames += 1;
            log_str(&format!("startup: frame {} begins at {:.0} ms", self.frames, now_ms() - self.t0));
            // the first three are on screen, fonts and all
            #[cfg(target_os = "android")]
            if self.frames == 4 {
                crate::android::splash_done();
            }
        }
        let ctx = ui.ctx().clone();
        if self.no_anim {
            ctx.all_styles_mut(|s| s.animation_time = 0.0);
        }
        let full = ctx.content_rect();
        self.time = ctx.input(|i| i.time);
        if self.time - self.safe_t > 0.5 {
            self.safe_t = self.time;
            self.safe = safe_insets();
        }
        let t_insets = now_ms();
        // everything you read or tap stays inside the safe area; the 3D picture fills the screen
        let sr = Rect::from_min_max(full.min + vec2(self.safe[3], self.safe[0]), full.max - vec2(self.safe[1], self.safe[2]));
        self.screen_rect = sr;
        let (w, h) = (full.width().max(1.0), full.height().max(1.0));
        let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.05);
        self.fps_dt = self.fps_dt * 0.9 + ctx.input(|i| i.unstable_dt) * 0.1;
        self.time = ctx.input(|i| i.time);
        // every font size once, before anyone opens a page (and again after turning the phone)
        let warm = (ctx.pixels_per_point(), crate::ui::banner_size(sr.width()));
        if self.frames >= 2 && warm != self.warmed {
            // one bitmap per glyph instead of four (sub-pixel positions), and no hinting on a sharp
            // screen: a quarter of the work, and what's laid out here is then all there is to draw.
            // A change only counts from the next frame (it clears the atlas), so lay out after that
            let hint = ctx.pixels_per_point() < 1.75;
            let to = ctx.global_style().visuals.text_options;
            if to.font_hinting != hint || to.subpixel_binning {
                ctx.all_styles_mut(|s| {
                    s.visuals.text_options.font_hinting = hint;
                    s.visuals.text_options.subpixel_binning = false;
                });
            } else {
                let t = now_ms();
                crate::ui::warm_fonts(&ctx, sr.width());
                self.warmed = warm;
                log_str(&format!("fonts laid out in {:.0} ms", now_ms() - t));
            }
        }
        let t_warm = now_ms();
        self.handle_input(&ctx, sr);
        let t_input = now_ms();
        self.net_poll();
        let t_net = now_ms();
        self.social_poll();
        self.notes_poll();
        self.update_poll();
        let t_in = now_ms();

        // simulate (an online match keeps going while you look at the pause menu)
        // a drill waits until you have walked through the door
        let walking_in = matches!(self.fly, Some((t, _, _, true)) if t < 1.7);
        self.menu_turn(dt);
        if self.game.mode == Mode::Demo {
            // the match behind the menus floats too when the moon is behind them, and keeps to its walls
            self.game.grav = self.shown_arena().gravity();
            self.game.bounds = self.shown_arena().bounds();
        }
        if (self.screen != Screen::Paused || self.game.mode == Mode::Online) && !walking_in {
            self.game.tick(dt, self.ref_mouth, self.ref_tip);
        }
        let sfx = std::mem::take(&mut self.game.sfx);
        for s in sfx {
            self.play(s);
        }
        if let Some(b) = self.game.banners.drain(..).last() {
            self.banner = Some((b, 0.0));
        }
        if let Some((b, age)) = self.banner.as_mut() {
            *age += dt;
            if *age > b.dur + 0.35 {
                self.banner = None;
            }
        }
        for o in [&mut self.hint, &mut self.lock_note] {
            if let Some((_, t)) = o.as_mut() {
                *t -= dt;
                if *t <= 0.0 {
                    *o = None;
                }
            }
        }
        if let Some((_, _, t)) = self.news.as_mut() {
            *t -= dt;
            if *t <= 0.0 {
                self.news = None;
            }
        }
        self.reset_armed = (self.reset_armed - dt).max(0.0);
        self.stats_tick();
        // the match ended
        let mut over_now = self.game.show_over;
        if self.over_t >= 0.0 {
            self.over_t -= dt;
            if self.over_t < 0.0 {
                over_now = true;
            }
        }
        if over_now {
            self.game.show_over = false;
            self.over_t = -1.0;
            if matches!(self.screen, Screen::Playing | Screen::Paused) {
                if let Some(w) = self.game.win {
                    self.stats_end(w);
                    if self.game.mode == Mode::Cpu && self.game.train.is_none() && self.game.tut.is_none() {
                        if self.otourney.is_some() {
                            self.tourney_result(w);
                        } else if w == 0 {
                            self.earn(net::EARN_CPU_WIN, self.save.diff as u32);
                        } else {
                            self.earn(net::EARN_CPU_LOSS, self.save.diff as u32);
                        }
                    }
                }
                self.over_wait = Some(0.0);
            }
        }
        if let Some(w) = self.over_wait.as_mut() {
            *w += dt;
            // what was earned plays first (a beat, at least, of the winners celebrating), then the results
            // (not too long: online the room goes back to the lobby after `room::OVER_HOLD`; the rest plays above the panel)
            if (self.rewards.is_empty() && *w > 1.2) || *w > 4.0 || !matches!(self.screen, Screen::Playing | Screen::Paused) {
                self.over_wait = None;
                if matches!(self.screen, Screen::Playing | Screen::Paused) {
                    self.screen = Screen::Over;
                }
            }
        }
        if let Some((k, v, note)) = self.game.train_result.take() {
            self.train_end(k, v, note);
            self.train_over_t = 0.9;
        }
        if self.train_over_t > 0.0 {
            self.train_over_t -= dt;
            if self.train_over_t <= 0.0 && self.screen == Screen::Playing {
                self.screen = Screen::TrainOver;
            }
        }
        if let Some((m, t)) = self.cpu_qm.as_mut() {
            *t -= dt;
            if *t <= 0.0 {
                let m = *m;
                self.cpu_qm = None;
                let i = self.game.teams[1].active_idx(self.game.teams[1].idx);
                let v = (self.game.rng.f() * 4.0) as usize;
                self.add_bubble(1, i, m, v);
            }
        }
        for b in self.bubbles.iter_mut() {
            b.life -= dt;
        }
        self.bubbles.retain(|b| b.life > 0.0);
        // the rewards, one after another
        if let Some(f) = self.rewards.front_mut() {
            if f.2 == 0.0 {
                crate::audio::ui(match f.0 {
                    Reward::Coins { n, .. } if n < 0 => Cue::Pop,
                    Reward::Mmr { delta, .. } if delta < 0 => Cue::Pop,
                    Reward::Mmr { .. } => Cue::LevelUp,
                    _ => Cue::Chime,
                });
            }
            f.2 += dt;
            if f.2 > REWARD_DUR {
                self.rewards.pop_front();
            }
        }
        if !self.game.local_aiming() && self.flick.is_some() {
            self.flick = None;
        }
        self.animate_all(dt);
        // the clubhouse player
        let shown = self.shown_arena();
        if shown == ArenaKey::Hub {
            self.hub_person.vis.treadmill = self.lab_speed;
            if self.lab_speed > 0.0 {
                self.hub_person.yaw = 1.57;
            }
            let lab = self.lab_mode.clone();
            let a = &mut self.hub_person.anim;
            a.sip = lab == "sip";
            a.point = lab == "point";
            a.smoking = lab == "smoke" || lab == "drag";
            if lab == "drag" {
                a.smoke_t = 0.5;
            } else if a.smoking {
                a.smoke_t += dt;
            }
            if lab == "throw" && (a.throw_t < 0.0) {
                a.throw_t = 0.0;
            }
            if self.hub_cheer <= 0.0 && matches!(lab.as_str(), "bend" | "sit" | "cheer") {
                a.mode = match lab.as_str() {
                    "bend" => AMode::Bend,
                    "sit" => AMode::Sit,
                    _ => AMode::Cheer,
                };
            } else if self.hub_cheer > 0.0 {
                self.hub_cheer -= dt;
                a.mode = AMode::Cheer;
            } else {
                a.mode = AMode::Idle;
            }
            a.cheer_t += dt;
            a.phase += dt;
            crate::anim::animate(&mut self.hub_person, dt, None, 0.5);
        }
        if shown != self.last_shown {
            let same_building = matches!(shown, ArenaKey::Hub | ArenaKey::Gym) && matches!(self.last_shown, ArenaKey::Hub | ArenaKey::Gym);
            self.last_shown = shown;
            if !same_building {
                self.cam_snap = true;
                self.fly = None;
            }
        }

        // camera
        let (mut tp, mut tl) = self.cam_override.unwrap_or_else(|| self.cam_targets(w, h));
        let k = 1.0 - (-3.0 * dt).exp();
        let mut fov = None;
        // a match: a spectator's camera, or cinematic mode (except while lining up your own throw)
        let in_match = matches!(self.screen, Screen::Playing | Screen::Paused | Screen::Over) && self.game.mode != Mode::Demo;
        if !in_match && self.cine.is_some() {
            self.cine = None;
        }
        if !in_match && self.ar.is_some() {
            self.ar_toggle(false);
        }
        let spect = in_match && self.spectating();
        let mut direct = None;
        if spect {
            match self.spect.mode {
                SpecMode::Director => {
                    if self.cine.is_none() {
                        self.cine = Some(crate::cine::Cine::new(now_ms() as u32));
                    }
                }
                SpecMode::Free => {
                    let keys = ctx.input(|i| {
                        let k = |a: egui::Key, b: egui::Key| if i.key_down(a) || i.key_down(b) { 1.0 } else { 0.0 };
                        vec3(k(egui::Key::W, egui::Key::ArrowUp) - k(egui::Key::S, egui::Key::ArrowDown), k(egui::Key::D, egui::Key::ArrowRight) - k(egui::Key::A, egui::Key::ArrowLeft), k(egui::Key::E, egui::Key::E) - k(egui::Key::Q, egui::Key::Q))
                    });
                    self.spect.fly(dt, keys);
                    direct = Some(self.spect.free_cam());
                }
                SpecMode::Follow => (tp, tl) = self.spect.follow_cam(&self.game),
                SpecMode::Wide => {
                    let (p, l, _) = crate::cine::Spect::wide(&self.game, 1.0);
                    (tp, tl) = (p, l);
                }
            }
        }
        // your own throw: your camera while you aim, and a moment after, following the ball off your hand
        let threw = self.game.state == State::Flight && self.time - self.thrown_at < OWN_FOLLOW as f64;
        let own_throw = self.game.local_aiming() || self.flick.is_some() || threw;
        if own_throw && !spect {
            if let Some(c) = self.cine.as_mut() {
                c.away();
            }
        }
        if direct.is_none() && in_match && (!spect || self.spect.mode == SpecMode::Director) && !(own_throw && !spect) {
            if let Some(c) = self.cine.as_mut() {
                c.tick(&self.game, dt);
                direct = Some(c.cam(&self.game, w / h.max(1.0)));
                // TV graphics: the last frame of a shot is kept, and the next sweeps in over it
                if self.save.settings.broadcast {
                    if c.cutting() {
                        self.sweep_capture = true;
                    }
                    if c.cut_now {
                        self.sweep = Some(0.0);
                    }
                }
            }
        }
        // the kick-off: a crane shot from low by the bottle, up and round to your end, then into the
        // match's own camera as play starts
        if in_match && self.intro_t >= 0.0 && self.intro_t < game::KICKOFF && !(spect && self.spect.mode == SpecMode::Free) {
            let u = (self.intro_t / game::KICKOFF).clamp(0.0, 1.0);
            let e = u * u * (3.0 - 2.0 * u);
            let side = self.game.teams[self.persp()].side;
            let (r, y, a) = (4.0 + (12.0 - 4.0) * e, 0.95 + (5.0 - 0.95) * e.powf(1.4), 2.5 - 2.3 * e);
            let mut pos = vec3(a.sin() * r, y, side * a.cos() * r);
            if let Some((bx, bz)) = self.game.bounds {
                // a room: inside its walls, under its ceiling
                pos = vec3(pos.x.clamp(-bx + 0.6, bx - 0.6), pos.y.min(2.4), pos.z.clamp(-bz + 0.6, bz - 0.6));
            }
            if self.match_arena == ArenaKey::Moon {
                pos.y += crate::moon::height(glam::vec2(pos.x, pos.z)).max(0.0);
            }
            let look = vec3(0.0, 0.25 + 0.3 * e, 0.0);
            let bl = ((u - 0.6) / 0.4).clamp(0.0, 1.0);
            let bl = bl * bl * (3.0 - 2.0 * bl);
            let base = if h > w { 66.0f32 } else { 50.0 };
            direct = Some((pos.lerp(tp, bl), look.lerp(tl, bl), base + (1.0 - bl) * 6.0));
        }
        if let Some((p, l, f)) = direct {
            self.cam_pos = p;
            self.cam_look = l;
            fov = Some(f);
            self.fly = None;
            self.cam_snap = false;
        } else if let Some((t0, fp, fl, inward)) = self.fly {
            // through the barn door: a smooth curve from where the camera was to where it is going
            const DUR: f32 = 2.4;
            let t1 = t0 + dt;
            let u = (t1 / DUR).clamp(0.0, 1.0);
            let e = u * u * (3.0 - 2.0 * u);
            let door = arenas::HUB_O + vec3(arenas::DOOR_X, 1.45, -4.6);
            // a spline that goes straight through the doorway: in front of it, then behind it
            let dz = if inward { vec3(0.0, 0.0, 1.3) } else { vec3(0.0, 0.0, -1.3) };
            let pts = [fp, door + dz, door - dz, tp];
            let path = |e: f32| -> Vec3 {
                let f = e.clamp(0.0, 1.0) * 3.0;
                let i = (f.floor() as usize).min(2);
                let s = f - i as f32;
                let p0 = if i == 0 { pts[0] } else { pts[i - 1] };
                let p3 = if i == 2 { pts[3] } else { pts[i + 2] };
                let (p1, p2) = (pts[i], pts[i + 1]);
                let (s2, s3) = (s * s, s * s * s);
                0.5 * (p1 * 2.0 + (p2 - p0) * s + (p0 * 2.0 - p1 * 5.0 + p2 * 4.0 - p3) * s2 + (p1 * 3.0 - p0 - p2 * 3.0 + p3) * s3)
            };
            self.cam_pos = path(e);
            let mut dir = path(e + 0.08) - self.cam_pos;
            dir.y = 0.0;
            let ahead = self.cam_pos + dir.normalize_or_zero() * 3.0 + vec3(0.0, -0.25, 0.0);
            let w0 = (1.0 - e / 0.3).clamp(0.0, 1.0);
            let w1 = ((e - 0.7) / 0.3).clamp(0.0, 1.0);
            let w0 = w0 * w0 * (3.0 - 2.0 * w0);
            let w1 = w1 * w1 * (3.0 - 2.0 * w1);
            self.cam_look = ahead.lerp(fl, w0).lerp(tl, w1);
            self.fly = if u >= 1.0 { None } else { Some((t1, fp, fl, inward)) };
            self.cam_snap = false;
        } else if self.cam_snap {
            self.cam_pos = tp;
            self.cam_look = tl;
            self.cam_snap = false;
        } else {
            self.cam_pos = self.cam_pos.lerp(tp, k);
            self.cam_look = self.cam_look.lerp(tl, k);
        }
        let portrait = h > w;
        self.cam = Cam { pos: self.cam_pos, look: self.cam_look, fov: fov.unwrap_or(if portrait { 66.0f32 } else { 50.0 }).to_radians(), aspect: w / h, vp: None };
        // AR: the phone is the camera, you on your player's spot
        let game_cam = self.cam;
        let home = self.ar_home();
        self.ar_screen = full;
        // whose throw is coming, if it's one of yours: in AR life-size, that's the one you are
        let my_thrower = {
            let (g, t) = (&self.game, self.persp());
            let i = g.teams[t].idx;
            (g.turn == t && g.my_players[t][i] && !matches!(g.state, State::Flight)).then(|| g.teams[t].homes[i])
        };
        if let Some(a) = self.ar.as_mut() {
            a.tick(dt, home);
            a.follow_thrower(my_thrower, dt);
            // moving it: two fingers size and turn it
            if a.mode == crate::ar::Mode::Edit {
                if let Some(m) = ctx.input(|i| i.multi_touch()) {
                    a.pinch(m.zoom_delta, m.rotation_delta);
                }
            }
            if let Some((vp, pos, look)) = a.camera(w, h) {
                self.cam = Cam { pos, look, vp: Some(vp), ..self.cam };
            }
        }
        let ar_on = self.ar_shown();
        // the camera's picture behind only the match; in the arena view everything is drawn as usual
        let ar_bg = self.ar_bg();
        // what you hear is where the camera is, in the place on screen
        let level = match self.screen {
            Screen::Playing => 1.0,
            Screen::Over | Screen::TrainOver => 0.8,
            Screen::Paused => 0.5,
            Screen::Home | Screen::Play => 0.6,
        };
        let shown = self.shown_arena();
        self.audio.tick(dt, (self.cam_pos, self.cam_look), shown, level, &self.game);

        // the ball follows your finger while you aim
        let aiming = self.game.local_aiming() && self.screen == Screen::Playing && !self.ar_placing();
        if !self.game.local_aiming() {
            self.aim_t = -1.0;
        }
        if aiming {
            self.ring_r = 1.0 - ((self.game.clock * 0.7) % 1.0) * 0.75;
            let rest = pos2(sr.center().x, sr.bottom() - (140.0f32).min(h * 0.18));
            let target = self.flick.as_ref().map_or(rest, |f| f.cur);
            // from where the camera is going, not where it is on its way: a quick flick while it
            // still glides over from the last view would throw from the wrong spot (or be turned down)
            // AR: from your own eyes, as far ahead as a hand holds a ball, and only from your own spot
            let pov = self.ar_pov();
            let at = if pov { self.cam } else { Cam { pos: tp, look: tl, ..game_cam } };
            let mut world = at.screen_to_world((target.x - full.left()) / w, (target.y - full.top()) / h, if pov { 0.8 } else { 1.5 });
            if pov {
                let (t, i) = (self.game.turn, self.game.teams[self.game.turn].idx);
                let hm = self.game.teams[t].homes[i];
                let off = vec3(world.x - hm.x, 0.0, world.z - hm.z);
                let off = off.clamp_length_max(0.9);
                world = vec3(hm.x + off.x, world.y.clamp(0.4, 2.2), hm.z + off.z);
            }
            // just taken up (the kick-off over, or a new turn): from the thrower's hand, while the camera comes in
            if self.aim_t < 0.0 {
                let g = &self.game;
                self.aim_ball = g.teams[g.turn].players[g.teams[g.turn].idx].hand();
                self.aim_t = 0.0;
            }
            self.aim_t += dt;
            let rate = if self.aim_t < 0.6 { 6.0 } else { 12.0 };
            if self.flick.is_some() || (self.aim_t >= 0.6 && self.aim_ball.distance(world) > 3.0) {
                self.aim_ball = world;
            } else {
                self.aim_ball = self.aim_ball.lerp(world, 1.0 - (-rate * dt).exp());
            }
            // online, the others see your arm move with the ball: where your hand would be, in your player's
            // own frame, from how far your finger is from rest. Pulled down, it winds back and low; pushed up,
            // up and forward; sideways, the way the throw will go
            let hand = {
                let (t, i) = (self.game.turn, self.game.teams[self.game.turn].idx);
                let at = self.game.teams[t].players[i].pos;
                let fwd = vec3(-at.x, 0.0, -at.z).normalize_or(Vec3::Z);
                let right = fwd.cross(Vec3::Y);
                let shoulder = vec3(at.x, 1.42, at.z) + right * 0.18;
                let pull = ((target.y - rest.y) / h * 4.0).clamp(-1.0, 1.0);
                let side = ((target.x - rest.x) / h * 3.0).clamp(-1.0, 1.0);
                let (back, up) = (pull.max(0.0), (-pull).max(0.0));
                shoulder + fwd * (0.32 - 0.62 * back + 0.22 * up) + Vec3::Y * (-0.12 - 0.35 * back + 0.4 * up) + right * (0.1 + 0.42 * side)
            };
            if self.game.mirror && self.time - self.aim_sent.0 > 1.0 / 15.0 && self.aim_sent.1.distance(hand) > 0.01 {
                self.aim_sent = (self.time, hand);
                let p = hand.to_array();
                if let Some(n) = self.net.as_mut() {
                    n.send(ToServer::Aim { p });
                }
            }
            if let Some(f) = self.flick.as_mut() {
                // spin runs down by itself, as a spinning ball in a hand would
                f.spin *= (-dt / SPIN_FADE).exp();
                f.spin_vis += f.spin * 18.0 * dt;
            }
        }

        // build and paint the 3D scene
        let mut list = self.frame_data.take().and_then(|f| Arc::try_unwrap(f).ok()).map_or_else(DrawList::default, |f| f.list);
        list.clear();
        let building = matches!(shown, ArenaKey::Hub | ArenaKey::Gym);
        // AR: only the match itself, on your floor
        if let (false, Some(env)) = (ar_bg, self.envs.get(shown.env_id())) {
            env.draw(&mut list, self.cam.pos);
        }
        if !ar_bg {
            arenas::dynamic(&mut list, shown, self.game.clock, self.cam.pos);
        }
        if building && !ar_bg {
            arenas::chalk_records(&mut list, &self.save.train_pb);
        }
        if shown == ArenaKey::Hub {
            let mut lk = Self::look_of(&self.my_look(), &self.my_wear(), 0);
            // in the shop: what you're looking at, on you
            if let Some(id) = self.try_on {
                lk.wear = crate::ui::shop::tried_on(lk.wear, &mut lk.hat, id);
            }
            scene::build_hub_player(&mut list, &self.model, &self.hub_person, &lk);
        } else {
            // online, someone else aiming: their arm follows where they have the ball
            for t in 0..2 {
                for i in 0..3 {
                    self.game.teams[t].players[i].vis.hand_to = None;
                }
            }
            if self.game.mirror && self.game.state == State::Aim {
                let (t, i) = (self.game.turn, self.game.teams[self.game.turn].idx);
                let owner = self.net.as_ref().and_then(|n| n.owner(t, i)).map(|m| m.id);
                if let Some((from, p, at)) = self.remote_aim {
                    if Some(from) == owner && self.time - at < 0.6 && !self.game.my_players[t][i] {
                        let k = 1.0 - (-14.0 * dt).exp();
                        self.remote_hand = if self.remote_hand.distance(p) > 1.0 { p } else { self.remote_hand.lerp(p, k) };
                        self.game.teams[t].players[i].vis.hand_to = Some(self.remote_hand);
                    }
                }
            }
            let opts = SceneOpts {
                looks: self.looks(),
                drill: self.game.train.as_ref().map(|t| t.kind),
                aim_ball: aiming.then_some(self.aim_ball),
                aim_spin: self.flick.as_ref().map_or(0.0, |f| f.acc + f.spin_vis),
                curve_spin: self.flick.as_ref().map_or(0.0, |f| f.spin),
                ring_r: aiming.then_some(self.ring_r),
                // only once the camera's at their eyes: on its way in you see them stand there
                hide_thrower: aiming && self.cam_pos.distance(tp) < 0.6 && !ar_on,
                trail: self.save.settings.trail && !self.cine_clean(),
                clean: self.cine_clean(),
            };
            let out = scene::build(&mut list, &self.model, &self.game, &self.cam, &opts);
            if ar_bg {
                scene::ar_ground(&mut list);
            }
            self.dust.frame(&self.game, shown, dt, self.cam.pos, &mut list);
            self.ref_mouth = out.ref_mouth;
            self.ref_tip = out.ref_tip;
            self.heads = out.heads;
        }
        let mut lk = self.scene_look(shown);
        // AR: a day's light with the room's brightness and colour; no haze, nothing behind the match
        if let (true, Some(a)) = (ar_bg, self.ar.as_ref()) {
            lk = arenas::look(ArenaKey::Vondel);
            let k = a.tint * a.light;
            lk.sun_col = (Vec3::from(lk.sun_col) * k).to_array();
            for c in [&mut lk.sky_top, &mut lk.sky_hor, &mut lk.ground] {
                *c = (Vec3::from(*c) * a.tint).to_array();
            }
            lk.ambient *= a.light;
            lk.fog = [0.0; 4];
            lk.grade[3] = 0.0;
            lk.clear = [0.0; 3];
            lk.lens = 0.0;
            // nothing to see yet: only the camera's picture
            if a.camera(w, h).is_none() {
                list.clear();
            }
        }
        if !self.hide_meshes.is_empty() {
            let hide = self.hide_meshes.clone();
            list.opaque.retain(|(m, _)| !hide.contains(&(*m as u8)));
        }
        // dynamic resolution: a phone that can't keep up renders the 3D a little softer. In a few steps,
        // and only once it's been slow (or fast) a while: every new size rebuilds all render targets
        if !self.scale_lock {
            self.render_scale = self.render_scale.min(self.save.settings.quality().max_scale);
        }
        #[cfg(target_os = "android")]
        if self.fps_asked != Some(self.save.settings.max_fps) {
            self.fps_asked = Some(self.save.settings.max_fps);
            crate::android::max_fps(self.save.settings.max_fps);
        }
        if self.time > 4.0 && !self.scale_lock {
            let fps = 1.0 / self.fps_dt.max(1e-4);
            let (slow, fast) = &mut self.scale_wait;
            if fps < 40.0 {
                *slow += dt;
                *fast = 0.0;
            } else if fps > 56.0 {
                *fast += dt;
                *slow = 0.0;
            } else {
                *slow = 0.0;
                *fast = 0.0;
            }
            let at = SCALE_STEPS.iter().rposition(|s| *s <= self.render_scale + 1e-3).unwrap_or(0);
            let top = SCALE_STEPS.iter().rposition(|s| *s <= self.save.settings.quality().max_scale + 1e-3).unwrap_or(0);
            if *slow > 1.0 && at > 0 {
                self.render_scale = SCALE_STEPS[at - 1];
                // having had to go down, going back up waits longer
                self.scale_up_after = self.time + 15.0;
                self.scale_wait = (0.0, 0.0);
            } else if *fast > 4.0 && at < top && self.time > self.scale_up_after {
                self.render_scale = SCALE_STEPS[at + 1];
                self.scale_wait = (0.0, 0.0);
            }
            // still too slow at the softest picture: a level down, if the game chose it
            self.quality_slow = if at == 0 && fps < 40.0 { self.quality_slow + dt } else { 0.0 };
            let st = &mut self.save.settings;
            if self.quality_slow > 6.0 && !st.quality_picked && st.quality > 0 {
                st.quality -= 1;
                log_str(&format!("graphics: down to {}, still slow at the lowest render scale", st.quality().name));
                self.quality_slow = 0.0;
                self.scale_up_after = self.time + 15.0;
                self.save.store();
            }
        }
        // the park's lawn grows blades; a phone that's struggling gets fewer of them first
        let q = self.save.settings.quality();
        let grass = if ar_bg || shown.env_id() != ArenaKey::Vondel.id() || self.hide_meshes.contains(&15) { 0.0 } else { q.grass.min(if self.render_scale < 0.72 { 0.6 } else { 1.0 }) };
        let t_scene = now_ms();
        let fd = Arc::new(FrameData { globals: self.globals(lk), list, clear: lk.clear, scale: self.render_scale, grass, leaves_far: q.leaves_far, shadows: q.shadows, bloom: q.bloom, lens: lk.lens, capture: (self.menu_capture || self.sweep_capture) && !ar_on, wipe: if ar_on { None } else { self.seam(w, h) }, ar: if ar_bg { self.ar.as_ref().and_then(|a| a.background(w, h)) } else { None } });
        self.frame_data = Some(fd.clone());
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(full, SceneCallback(fd)));
        let painter = ui.painter().clone();
        crate::ui::draw(self, &ctx, &painter, sr, full);
        if self.sheet != self.last_sheet {
            crate::audio::ui(if self.sheet == Sheet::None { Cue::SwishDown } else { Cue::SwishUp });
            self.last_sheet = self.sheet;
        }
        let clicked = ctx.interaction_snapshot(|i| i.clicked.is_some());
        self.audio.ui_frame(ctx.input(|i| i.stable_dt).min(0.1), clicked);
        let t_ui = now_ms();
        // a hitch, in words: which part of this frame took the time, or how long since the last one
        // (that gap is the GPU, texture uploads, the browser). Shows in the console and in logcat
        let gap = ctx.input(|i| i.unstable_dt) * 1000.0;
        if (t_ui - t_start > slow_ms() || gap > 80.0) && self.frames >= 4 {
            log_str(&format!(
                "slow frame: {:.0} ms here (input+net {:.0} = insets {:.0} fonts {:.0} input {:.0} net {:.0} friends {:.0}, match+scene {:.0}, ui {:.0}), {:.0} ms since the last; {:?} {:?} {:?}",
                t_ui - t_start,
                t_in - t_start,
                t_insets - t_start,
                t_warm - t_insets,
                t_input - t_warm,
                t_net - t_input,
                t_in - t_net,
                t_scene - t_in,
                t_ui - t_scene,
                gap,
                self.screen,
                self.sheet,
                self.game.state
            ));
        }
        // moving to another screen closes whatever was open on the old one
        let (ls, lv, lp, lsh) = self.last_nav;
        if (self.screen, self.view) != (ls, lv) || (self.screen == Screen::Play && self.step != lp) {
            if self.sheet == lsh {
                self.sheet = Sheet::None;
            }
            self.menu = MatchMenu::None;
            self.lock_note = None;
            self.hint = None;
            if self.screen != Screen::Play {
                self.step = PlayStep::Choose;
            }
            if let Some(n) = self.net.as_mut() {
                n.rooms.clear();
            }
        }
        if self.sheet != Sheet::None {
            self.menu = MatchMenu::None;
        }
        self.last_nav = (self.screen, self.view, self.step, self.sheet);
        self.debug_cmds(sr);
        #[cfg(not(target_arch = "wasm32"))]
        shot(&ctx);
        SCREEN.with(|c| c.set(if self.screen == Screen::Home && self.view == View::Menu && self.sheet == Sheet::None { 0 } else { 1 }));
        ctx.request_repaint();
    }
}

/// The headline sizes there are. Every size is a row of glyphs in egui's atlas, and a full atlas is
/// thrown away and drawn again (a hitch), so the big font comes in these sizes only.
pub(crate) const ANTON_SIZES: [f32; 10] = [12.0, 14.0, 17.0, 20.0, 24.0, 28.0, 34.0, 44.0, 56.0, 64.0];
pub(crate) fn anton_size(size: f32) -> f32 {
    ANTON_SIZES.iter().copied().min_by(|a, b| (a - size).abs().total_cmp(&(b - size).abs())).unwrap_or(size)
}
pub(crate) fn anton(size: f32) -> FontId {
    FontId::new(anton_size(size), FontFamily::Name("anton".into()))
}
pub(crate) fn fade(c: Color32, a: f32) -> Color32 {
    c.gamma_multiply(a.clamp(0.0, 1.0))
}

// ---------- test hook: window.flunki_cmd("…") queues commands for the next frame ----------
thread_local! {
    /// 0 when the main menu is showing (the Android back button then leaves the app).
    pub static SCREEN: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    pub static CMDS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}
#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    /// A screenshot asked for by `shot:path`.
    static SHOT: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}
#[cfg(not(target_arch = "wasm32"))]
fn shot(ctx: &egui::Context) {
    let Some(path) = SHOT.with(|s| s.borrow_mut().take()) else { return };
    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
        let mut out = format!("P6\n{} {}\n255\n", img.size[0], img.size[1]).into_bytes();
        out.extend(img.pixels.iter().flat_map(|c| [c.r(), c.g(), c.b()]));
        let _ = std::fs::write(&path, out);
        log_str(&format!("shot {path}"));
    })));
}
/// Test hook on the desktop: with FLUNKI_STDIN set, each line on stdin is a `flunki_cmd`.
#[cfg(not(target_arch = "wasm32"))]
static STDIN_CMDS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
#[cfg(not(target_arch = "wasm32"))]
pub fn stdin_cmds() {
    if std::env::var_os("FLUNKI_STDIN").is_some() {
        std::thread::spawn(|| {
            for l in std::io::stdin().lines().map_while(Result::ok) {
                if let Ok(mut q) = STDIN_CMDS.lock() {
                    q.push(l);
                }
            }
        });
    }
}
impl FlunkiApp {
    fn debug_cmds(&mut self, sr: Rect) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Ok(mut q) = STDIN_CMDS.lock() {
            CMDS.with(|c| c.borrow_mut().append(&mut q));
        }
        // test hook on a phone: `adb shell run-as <app> sh -c 'echo state > files/cmds'`
        #[cfg(target_os = "android")]
        if let Some(p) = crate::android::data_dir().map(|d| d.join("cmds")) {
            if let Ok(t) = std::fs::read_to_string(&p) {
                let _ = std::fs::remove_file(&p);
                CMDS.with(|c| c.borrow_mut().extend(t.lines().map(str::to_string)));
            }
        }
        let cmds: Vec<String> = CMDS.with(|c| std::mem::take(&mut *c.borrow_mut()));
        for c in cmds {
            let (cmd, arg) = c.split_once(':').unwrap_or((c.as_str(), ""));
            match cmd {
                "cpu" => self.start(Mode::Cpu),
                "hot" => self.start(Mode::Hot),
                "menu" => self.go_home(View::Menu),
                "cine" => self.cine_toggle(),
                // AR: the phone's camera (`ar`), the made-up one (`ar:sim`), off, or put the match down
                "ar" => match arg {
                    "off" => {
                        if self.ar.is_some() {
                            self.ar_toggle(false);
                        }
                    }
                    "place" => {
                        if let Some(a) = self.ar.as_mut() {
                            a.tap();
                        }
                    }
                    "move" => {
                        if let Some(a) = self.ar.as_mut() {
                            a.edit();
                        }
                    }
                    "stand" => {
                        if let Some(a) = self.ar.as_mut() {
                            a.stand();
                        }
                    }
                    "arena" => {
                        if let Some(a) = self.ar.as_mut() {
                            a.arena = !a.arena;
                        }
                    }
                    // pinch it (×size), as two fingers would
                    a if a.starts_with("size") => {
                        if let (Some(ar), Ok(z)) = (self.ar.as_mut(), a[4..].parse::<f32>()) {
                            ar.pinch(z, 0.0);
                        }
                    }
                    _ => {
                        if self.ar.is_none() {
                            self.ar_toggle(arg == "sim");
                        }
                    }
                },
                "reward" => {
                    let r = match arg {
                        "lose" => Reward::Coins { n: -50, total: self.save.coins },
                        "xp" => Reward::Xp { n: 35 },
                        "mmr" => Reward::Mmr { mmr: 1216, delta: 16 },
                        _ => Reward::Coins { n: 120, total: self.save.coins + 120 },
                    };
                    self.reward(r, if arg == "coins" { "You won the bet".into() } else { String::new() });
                }
                "spect" => self.spect_mode(match arg {
                    "free" => SpecMode::Free,
                    "follow" => SpecMode::Follow,
                    "wide" => SpecMode::Wide,
                    _ => SpecMode::Director,
                }),
                "club" => self.go_home(View::Club),
                "back" => {
                    self.back();
                }
                // the shop: a tab, a card opened, something tried on
                "shoptab" => {
                    self.open_shop();
                    self.shop_tab = arg.parse().unwrap_or(0);
                }
                "shoppick" => self.shop_pick = arg.parse().ok(),
                "tryon" => {
                    self.try_on = arg.parse().ok();
                    self.shop_trying = self.try_on.is_some();
                }
                "sheet" => {
                    self.sheet = match arg {
                        "profile" => Sheet::Profile,
                        "stats" => Sheet::Stats,
                        "progress" => Sheet::Progress,
                        "train" => Sheet::Train,
                        "settings" => Sheet::Settings,
                        "friends" => Sheet::Friends,
                        "account" => Sheet::Account,
                        "bug" => Sheet::Bug,
                        "shop" => Sheet::Shop,
                        "board" => Sheet::Board,
                        _ => Sheet::None,
                    }
                }
                "play" => {
                    self.screen = Screen::Play;
                    self.step = match arg {
                        "cpu" => PlayStep::Cpu,
                        "hot" => PlayStep::Hot,
                        "online" => PlayStep::Online,
                        _ => PlayStep::Choose,
                    };
                }
                "arena" => self.arena = ArenaKey::from_id(arg),
                // coins: a leaderboard (`board:0`…), buying a hat (`buy:6`), the host's bet (`stake:50`)
                "board" => {
                    self.board = arg.parse().unwrap_or(net::BOARD_RATING);
                    self.social.ask_board(self.board);
                    self.sheet = Sheet::Board;
                }
                "buy" => {
                    if let Ok(h) = arg.parse() {
                        self.social.buy(h);
                    }
                }
                "stake" => self.stake = arg.parse().unwrap_or(0),
                "hat" => self.save.profile.hat = arg.parse().unwrap_or(0),
                "xp" => {
                    if let Ok(v) = arg.parse() {
                        self.save.xp = v;
                        self.save.store();
                    }
                }
                "name" => {
                    self.save.profile.name = arg.into();
                    self.name_edit = arg.into();
                    self.save.store();
                }
                // test hooks for logging in: `login:user,pass`, `signup:user,pass`, `logout`
                "login" | "signup" => {
                    let (u, p) = arg.split_once(',').unwrap_or((arg, ""));
                    let name = self.save.profile.name.clone();
                    self.social.log_in(u, p, &name, cmd == "signup");
                }
                "logout" => self.log_out(),
                "bug" => {
                    self.bug_text = arg.to_string();
                    self.send_bug();
                }
                // test hook: no fading in, for screenshots from a headless browser (few frames)
                "noanim" => self.no_anim = true,
                "netdrop" => {
                    // test hook: the connection breaks, the way a tunnel breaks it
                    if let Some(n) = self.net.as_ref() {
                        n.sock.close();
                    }
                }
                "host" => self.net_host(),
                "join" => self.net_join(arg),
                "start" => self.net_start(),
                "team" => self.net_set_team(arg.parse().unwrap_or(0)),
                "drill" => self.start_drill(match arg {
                    "drink" => Drill::Drink,
                    "run" => Drill::Run,
                    _ => Drill::Throw,
                }),
                "tut" => self.start_tutorial(),
                "tutnext" => {
                    if self.game.tut == Some(game::Tut::Intro) {
                        self.game.set_tut(game::Tut::Throw)
                    } else if self.game.tut == Some(game::Tut::Ref) {
                        self.game.set_tut(game::Tut::Done)
                    }
                }
                "qm" => self.send_qm(arg.parse().unwrap_or(0)),
                "emote" => self.send_emote(arg.parse().unwrap_or(0)),
                "throw" | "miss" => {
                    if self.game.local_aiming() {
                        let t = self.game.turn;
                        let o = self.game.teams[t].players[self.game.teams[t].idx].hand();
                        let yaw = (-o.x).atan2(-o.z) + if cmd == "miss" { 0.3 } else { 0.0 };
                        let dist = (o.x * o.x + o.z * o.z).sqrt() - 0.3;
                        self.act_throw(ThrowSpec { origin: o, yaw, dist, curve: 0.0, ring: 2 });
                    }
                }
                "flicktest" => {
                    if self.game.local_aiming() {
                        let now = self.time * 1000.0;
                        let x = sr.center().x;
                        let y0 = sr.bottom() - 120.0;
                        let pts = (0..6).map(|i| (now - 80.0 + i as f64 * 16.0, pos2(x + i as f32 * 2.0, y0 - i as f32 * 70.0))).collect::<Vec<_>>();
                        let cur = pts.last().unwrap().1;
                        self.flick = Some(Flick { pts, cur, s: cur, prev_ang: None, acc: 0.0, spin: 0.0, spin_vis: 0.0 });
                        self.release_flick(sr);
                        log_str(&format!("flicktest → state {:?}", self.game.state));
                    }
                }
                "drink" | "nodrink" => {
                    let t = self.game.my_team.unwrap_or(0);
                    self.act_drink(t, cmd == "drink")
                }
                "l" | "r" => {
                    let t = self.game.my_team.unwrap_or(0);
                    self.act_pad(t, if cmd == "l" { Foot::L } else { Foot::R })
                }
                "ff" => {
                    // fast-forward the match (tests run in a very slow browser)
                    let secs: f32 = arg.parse().unwrap_or(1.0);
                    for _ in 0..(secs * 60.0) as usize {
                        self.game.tick(1.0 / 60.0, self.ref_mouth, self.ref_tip);
                        self.animate_all(1.0 / 60.0);
                    }
                    // the kick-off's camera and graphics go on with it
                    if self.intro_t >= 0.0 {
                        self.intro_t += secs;
                        if self.intro_t > INTRO_DUR {
                            self.intro_t = -1.0;
                        }
                    }
                }
                "lab" => {
                    // lab:<pose> or lab:walk:<m/s>
                    let mut it = arg.split(':');
                    self.lab_mode = it.next().unwrap_or("").into();
                    self.lab_speed = if self.lab_mode == "walk" { it.next().and_then(|v| v.parse().ok()).unwrap_or(1.4) } else { 0.0 };
                    if self.lab_speed == 0.0 {
                        self.hub_person.pos = arenas::HUB_O;
                        self.hub_person.yaw = 0.25;
                    }
                }
                "labff" => {
                    let secs: f32 = arg.parse().unwrap_or(0.5);
                    for _ in 0..(secs * 60.0) as usize {
                        let a = &mut self.hub_person.anim;
                        if a.throw_t >= 0.0 {
                            a.throw_t += 1.0 / 60.0;
                            if a.throw_t > crate::anim::THROW_LEN {
                                a.throw_t = -1.0;
                            }
                        }
                        self.hub_person.vis.treadmill = self.lab_speed;
                        crate::anim::animate(&mut self.hub_person, 1.0 / 60.0, None, 0.5);
                    }
                }
                "friendadd" => self.social.send(ToServer::FriendAdd { code: arg.into() }),
                "friendsay" => {
                    self.social.say_in = arg.into();
                    self.social.say_open_chat();
                }
                "friendchat" => self.social.open(arg),
                "friendstats" => self.social.open_stats_for(arg),
                "friendinvite" => {
                    let room = self.net.as_ref().map_or(String::new(), |n| n.code.clone());
                    self.social.send(ToServer::Invite { to: arg.into(), room });
                }
                "inviteyes" => self.accept_invite(),
                "friendstate" => log_str(&format!("social ready={} code={} friends={:?} requests={:?} sent={:?} invite={} err={}", self.social.ready, self.social.code, self.social.friends.iter().map(|f| (f.name.as_str(), f.online, f.status, f.unread)).collect::<Vec<_>>(), self.social.requests.len(), self.social.sent.len(), self.social.invite.as_ref().map_or("", |i| i.room.as_str()), self.social.err)),
                "sneak" => self.act_sneak(),
                "straf" => {
                    let t = self.game.my_team.unwrap_or(0);
                    self.game.judge(t, game::Foul::Can);
                }
                "end" => {
                    if !self.game.mirror {
                        self.game.force_end(arg.parse().unwrap_or(0));
                    }
                }
                "win" => {
                    let t = self.game.my_team.unwrap_or(0);
                    if !self.game.mirror {
                        self.game.teams[t].beers = [0.0, 0.0, 0.004];
                    }
                }
                "cam" => {
                    let v: Vec<f32> = arg.split(',').filter_map(|x| x.parse().ok()).collect();
                    self.cam_override = (v.len() == 6).then(|| (vec3(v[0], v[1], v[2]), vec3(v[3], v[4], v[5])));
                    self.cam_snap = true;
                }
                "scale" => {
                    self.scale_lock = true;
                    self.render_scale = arg.parse().unwrap_or(1.0);
                }
                "quality" => {
                    self.save.settings.quality = arg.parse::<u8>().unwrap_or(2).min(2);
                    self.save.settings.quality_picked = true;
                }
                "hide" => self.hide_meshes = arg.split(',').filter_map(|x| x.parse().ok()).collect(),
                "fps" => log_str(&format!("fps {:.1}", 1.0 / self.fps_dt.max(1e-4))),
                // the desktop: save what's on screen as a PPM picture
                #[cfg(not(target_arch = "wasm32"))]
                "shot" => SHOT.with(|s| *s.borrow_mut() = Some(arg.to_string())),
                "ptab" => self.profile_tab = arg.parse::<u8>().unwrap_or(0).min(4),
                "ball" => {
                    self.save.profile.ball = arg.parse::<u8>().unwrap_or(0) % scene::BALLS.len() as u8;
                    self.save.store();
                }
                "pic" => match arg {
                    "" | "none" => self.set_pic(String::new()),
                    path => match std::fs::read(path).ok().and_then(|b| pic_from_png(&b)) {
                        Some(png) => self.set_pic(png),
                        None => log::warn!("pic: can't make a picture of {path} (a PNG?)"),
                    },
                },
                "state" => {
                    let n = self.net.as_ref().map(|n| format!("net(id={} host={} room={} members={:?} phase={} rtt={:.3} link={:?} pause={:?} skipped={} missed={} err={})", n.id, n.host(), n.code, n.members.iter().map(|m| (m.name.clone(), m.team, m.away)).collect::<Vec<_>>(), n.phase, n.rtt, n.link(self.game.pred.snap_age, self.game.mirror), self.game.net_pause, self.game.pred.skipped_snaps, self.game.pred.missed_ev, self.net_err)).unwrap_or_else(|| format!("nonet err={}", self.net_err));
                    log_str(&format!(
                        "screen={:?} view={:?} sheet={:?} state={:?} mode={:?} mirror={} turn={} beers={:?}/{:?} straf={}/{} xp={} lv={} matches={} pb={:?} tut={:?} my_team={:?} coins={} owned={:?} boards={:?} {}",
                        self.screen, self.view, self.sheet, self.game.state, self.game.mode, self.game.mirror, self.game.turn, self.game.teams[0].beers, self.game.teams[1].beers, self.game.teams[0].straf, self.game.teams[1].straf, self.save.xp, self.save.level(), self.save.matches.len(), self.save.train_pb, self.game.tut, self.game.my_team, self.save.coins, self.save.owned, self.social.boards.iter().map(|(k, v)| (*k, v.0.len(), v.1.as_ref().map(|r| r.rank))).collect::<Vec<_>>(), n
                    ))
                }
                _ => {}
            }
        }
    }
}
/// The last lines logged, for a bug report.
static RECENT: std::sync::Mutex<std::collections::VecDeque<String>> = std::sync::Mutex::new(std::collections::VecDeque::new());
const RECENT_LINES: usize = 40;
fn keep_line(s: &str) {
    if let Ok(mut r) = RECENT.lock() {
        if r.len() >= RECENT_LINES {
            r.pop_front();
        }
        r.push_back(format!("{:.1} {}", now_ms() / 1000.0 % 100000.0, s.chars().take(300).collect::<String>()));
    }
}
pub(crate) fn recent_log() -> Vec<String> {
    RECENT.lock().map(|r| r.iter().cloned().collect()).unwrap_or_default()
}
#[cfg(target_arch = "wasm32")]
pub(crate) fn log_str(s: &str) {
    keep_line(s);
    web_sys::console::log_1(&s.into());
}
#[cfg(target_os = "android")]
pub(crate) fn log_str(s: &str) {
    keep_line(s);
    log::info!("{s}");
}
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub(crate) fn log_str(s: &str) {
    keep_line(s);
    println!("{s}");
}
/// The room in the address the page was opened at (`?join=CODE`, where nginx sends `/join/CODE`), taken
/// out of the address so a reload doesn't join it again. Through `Reflect`, like every browser API here.
#[cfg(target_arch = "wasm32")]
fn web_join_link() -> Option<String> {
    use js_sys::{Function, Reflect};
    use wasm_bindgen::{JsCast, JsValue};
    let w: JsValue = web_sys::window()?.into();
    let get = |o: &JsValue, k: &str| Reflect::get(o, &k.into()).ok().filter(|v| !v.is_undefined() && !v.is_null());
    let search = get(&w, "location").and_then(|l| get(&l, "search")).and_then(|s| s.as_string())?;
    let q = search.trim_start_matches('?').split('&').find_map(|kv| kv.strip_prefix("join="))?;
    let code = net::join_code(q)?;
    if let Some(h) = get(&w, "history") {
        if let Some(f) = get(&h, "replaceState").and_then(|f| f.dyn_into::<Function>().ok()) {
            let _ = f.call3(&h, &JsValue::NULL, &"".into(), &"/".into());
        }
    }
    Some(code)
}
/// `navigator.share` (phones, Safari): false where there's none.
#[cfg(target_arch = "wasm32")]
fn web_share(text: &str, link: &str) -> bool {
    use js_sys::{Function, Reflect};
    use wasm_bindgen::{JsCast, JsValue};
    let Some(w) = web_sys::window() else { return false };
    let w: JsValue = w.into();
    let get = |o: &JsValue, k: &str| Reflect::get(o, &k.into()).ok().filter(|v| !v.is_undefined() && !v.is_null());
    let Some(nav) = get(&w, "navigator") else { return false };
    let Some(f) = get(&nav, "share").and_then(|f| f.dyn_into::<Function>().ok()) else { return false };
    let data = js_sys::Object::new();
    let _ = Reflect::set(&data, &"title".into(), &"FlunkieBal".into());
    let _ = Reflect::set(&data, &"text".into(), &text.into());
    let _ = Reflect::set(&data, &"url".into(), &link.into());
    match f.call1(&nav, &data) {
        Ok(p) => {
            // closing the sheet rejects the promise: nobody needs to hear of it
            if let Ok(p) = p.dyn_into::<js_sys::Promise>() {
                let ignore = wasm_bindgen::closure::Closure::<dyn FnMut(JsValue)>::new(|_: JsValue| {});
                let _ = p.catch(&ignore);
                ignore.forget();
            }
            true
        }
        Err(_) => false,
    }
}
#[cfg(target_arch = "wasm32")]
thread_local! {
    /// notifications are on and the player is logged in: the socket may show them (`web_note_json`)
    static WEB_NOTIFY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
/// A `Note` message as it arrives on the socket: a browser notification, while the tab isn't being
/// looked at (`flunkiNotify` in the page, through the service worker where there is one).
#[cfg(target_arch = "wasm32")]
pub(crate) fn web_note_json(t: &str) {
    use js_sys::Reflect;
    use wasm_bindgen::JsCast;
    if !WEB_NOTIFY.with(|w| w.get()) {
        return;
    }
    let Ok(net::FromServer::Note { note: n }) = serde_json::from_str(t) else { return };
    let Some(w) = web_sys::window() else { return };
    let Some(f) = Reflect::get(&w, &"flunkiNotify".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok()) else { return };
    let (title, body) = note_words(&n);
    let open = match n.kind {
        net::NOTE_INVITE => format!("room:{}", n.room),
        net::NOTE_NEWS => "news".into(),
        _ => format!("chat:{}", n.from),
    };
    let args = js_sys::Array::of4(&title.into(), &body.into(), &format!("flunkiebal-{}", n.id).into(), &open.into());
    let _ = f.apply(&w, &args);
}
/// The browser's notification permission: "granted", "default", "denied", or "unsupported" (no
/// Notification at all, like an iPhone outside a home-screen app: everything goes through `Reflect`).
#[cfg(target_arch = "wasm32")]
fn web_notify_permission() -> String {
    use js_sys::Reflect;
    let Some(w) = web_sys::window() else { return "unsupported".into() };
    let Ok(cls) = Reflect::get(&w, &"Notification".into()) else { return "unsupported".into() };
    if cls.is_undefined() || cls.is_null() {
        return "unsupported".into();
    }
    Reflect::get(&cls, &"permission".into()).ok().and_then(|p| p.as_string()).unwrap_or_else(|| "unsupported".into())
}
/// What a tapped notification asks for, once (see `flunkiOpen` in the page).
#[cfg(target_arch = "wasm32")]
fn web_take_open() -> Option<String> {
    use js_sys::Reflect;
    let w = web_sys::window()?;
    let o = Reflect::get(&w, &"flunkiOpen".into()).ok()?.as_string()?;
    let _ = Reflect::set(&w, &"flunkiOpen".into(), &wasm_bindgen::JsValue::NULL);
    Some(o).filter(|o| !o.is_empty())
}
/// A profile picture from any PNG (debug `pic:`): its middle square, `PIC_PX` a side, as base64 PNG.
fn pic_from_png(png: &[u8]) -> Option<String> {
    let (w, h, px) = crate::model::decode_png(png)?;
    let s = w.min(h);
    let (x0, y0) = ((w - s) / 2, (h - s) / 2);
    let n = net::PIC_PX.min(s);
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            // the average of the source pixels this one covers
            let (sx0, sx1) = (x0 + x * s / n, x0 + ((x + 1) * s / n).max(x * s / n + 1));
            let (sy0, sy1) = (y0 + y * s / n, y0 + ((y + 1) * s / n).max(y * s / n + 1));
            let mut acc = [0u32; 4];
            for yy in sy0..sy1 {
                for xx in sx0..sx1 {
                    let i = ((yy * w + xx) * 4) as usize;
                    for c in 0..4 {
                        acc[c] += px[i + c] as u32;
                    }
                }
            }
            let k = (sx1 - sx0) * (sy1 - sy0);
            out.extend(acc.iter().map(|a| (a / k) as u8));
        }
    }
    let mut buf = Vec::new();
    {
        let mut e = png::Encoder::new(&mut buf, n, n);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().ok()?.write_image_data(&out).ok()?;
    }
    Some(net::b64_encode(&buf))
}
/// A profile picture the page made from a picked image (`flunkiPicked`, base64 PNG), once.
#[cfg(target_arch = "wasm32")]
fn web_take_pic() -> Option<String> {
    use js_sys::Reflect;
    let w = web_sys::window()?;
    let o = Reflect::get(&w, &"flunkiPicked".into()).ok()?.as_string()?;
    let _ = Reflect::set(&w, &"flunkiPicked".into(), &wasm_bindgen::JsValue::NULL);
    Some(o).filter(|o| !o.is_empty())
}
/// Calls a function of the page's with no arguments; false when there's no such function.
#[cfg(target_arch = "wasm32")]
fn web_call(name: &str) -> bool {
    use wasm_bindgen::JsCast;
    let Some(w) = web_sys::window() else { return false };
    let Some(f) = js_sys::Reflect::get(&w, &name.into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok()) else { return false };
    f.call0(&w).is_ok()
}
/// The build of the page that's served now, once `flunkiCheckBuild` has found out.
#[cfg(target_arch = "wasm32")]
fn web_served_build() -> Option<u32> {
    let w = web_sys::window()?;
    js_sys::Reflect::get(&w, &"flunkiServedBuild".into()).ok()?.as_f64().map(|b| b as u32)
}
/// Start over on the page that's served now (`flunkiReload`); by itself (`auto`) only once per build in
/// a tab, so a page that won't update can't reload forever. False when it didn't.
#[cfg(target_arch = "wasm32")]
fn web_reload(build: u32, auto: bool) -> bool {
    use wasm_bindgen::JsCast;
    let Some(w) = web_sys::window() else { return false };
    let Some(f) = js_sys::Reflect::get(&w, &"flunkiReload".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok()) else { return false };
    let ok = f.call2(&w, &build.into(), &auto.into()).ok().and_then(|v| v.as_bool()).unwrap_or(false);
    if ok {
        log_str(&format!("update: reloading for build {build}"));
    }
    ok
}
/// A browser on an Android phone, where the page offers the app instead (`flunkiAndroid`).
#[cfg(target_arch = "wasm32")]
pub(crate) fn web_android() -> bool {
    web_sys::window().and_then(|w| js_sys::Reflect::get(&w, &"flunkiAndroid".into()).ok()).and_then(|v| v.as_bool()).unwrap_or(false)
}
/// The page's offer of the Android app (`flunkiApk`).
#[cfg(target_arch = "wasm32")]
pub(crate) fn web_offer_apk() {
    use wasm_bindgen::JsCast;
    let Some(w) = web_sys::window() else { return };
    if let Some(f) = js_sys::Reflect::get(&w, &"flunkiApk".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok()) {
        let _ = f.call0(&w);
    }
}
/// A notification in words: (title, text).
pub(crate) fn note_words(n: &net::Note) -> (String, String) {
    if n.kind == net::NOTE_INVITE {
        (format!("{} invites you", n.name), format!("Come play FlunkieBal: match {}", n.room))
    } else if n.kind == net::NOTE_NEWS && n.name.is_empty() {
        ("FlunkieBal".into(), n.text.clone())
    } else {
        (n.name.clone(), n.text.clone())
    }
}
/// Safe-area insets from the page (CSS env()) and, in the Android app, from the display cutout.
#[cfg(target_arch = "wasm32")]
fn safe_insets() -> [f32; 4] {
    use wasm_bindgen::JsCast;
    let Some(w) = web_sys::window() else { return [0.0; 4] };
    let f = js_sys::Reflect::get(&w, &"flunkiInsets".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok());
    let s = f.and_then(|f| f.call0(&w).ok()).and_then(|v| v.as_string()).unwrap_or_default();
    let v: Vec<f32> = s.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    if v.len() == 4 {
        [v[0].clamp(0.0, 80.0), v[1].clamp(0.0, 80.0), v[2].clamp(0.0, 60.0), v[3].clamp(0.0, 80.0)]
    } else {
        [0.0; 4]
    }
}
#[cfg(target_os = "android")]
fn safe_insets() -> [f32; 4] {
    crate::android::insets()
}
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn safe_insets() -> [f32; 4] {
    [0.0; 4]
}
#[cfg(target_arch = "wasm32")]
pub(crate) fn now_ms() -> f64 {
    js_sys::Date::now()
}
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0)
}

/// A frame slower than this is logged (`FLUNKI_SLOW_MS` on the desktop, for looking closer).
fn slow_ms() -> f64 {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(v) = std::env::var("FLUNKI_SLOW_MS").ok().and_then(|v| v.parse().ok()) {
        return v;
    }
    40.0
}

/// The graphics level for a device whose player hasn't picked one: Low on phones that are weak
/// (GLES only, little memory, an older GPU) and in any phone's browser (WebGL, a slower page),
/// Medium on other phones, High elsewhere, Low again on a software renderer.
fn auto_quality(info: &egui_wgpu::wgpu::AdapterInfo) -> u8 {
    use egui_wgpu::wgpu::{Backend, DeviceType};
    let name = info.name.to_lowercase();
    if info.device_type == DeviceType::Cpu || ["llvmpipe", "swiftshader", "softpipe", "software"].iter().any(|s| name.contains(s)) {
        return 0;
    }
    if cfg!(target_os = "android") {
        let weak = info.backend == Backend::Gl || mem_gb().map_or(false, |g| g < 5.0) || weak_gpu(&name);
        return if weak { 0 } else { 1 };
    }
    #[cfg(target_arch = "wasm32")]
    {
        let (mobile, mem) = web_device();
        if mobile {
            return 0;
        }
        if mem.map_or(false, |g| g <= 4.0) || info.device_type == DeviceType::IntegratedGpu && weak_gpu(&name) {
            return 1;
        }
    }
    2
}

/// Phone GPUs that can't draw the park's shadows, glow and grass at 60 frames a second: Adreno
/// below the 640 (and the 7x0 budget line's oldest), Mali's Midgard (T) and older Bifrost/Valhall
/// (G31–G72), PowerVR, and the older Intel integrated ones a browser may report.
fn weak_gpu(name: &str) -> bool {
    let num = |after: &str| -> Option<u32> {
        let i = name.find(after)? + after.len();
        let d: String = name[i..].trim_start_matches([' ', '-']).chars().take_while(|c| c.is_ascii_digit()).collect();
        d.parse().ok()
    };
    if let Some(n) = num("adreno") {
        return n < 640 || (700..=710).contains(&n);
    }
    if name.contains("mali-t") || name.contains("mali-4") || name.contains("powervr") || name.contains("intel(r) hd") || name.contains("intel hd") {
        return true;
    }
    if let Some(n) = num("mali-g") {
        return n <= 72;
    }
    false
}

/// The phone's memory, in GB.
#[cfg(target_os = "android")]
fn mem_gb() -> Option<f32> {
    let m = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb: f32 = m.lines().find_map(|l| l.strip_prefix("MemTotal:"))?.trim().trim_end_matches("kB").trim().parse().ok()?;
    Some(kb / 1024.0 / 1024.0)
}
#[cfg(not(target_os = "android"))]
fn mem_gb() -> Option<f32> {
    None
}

/// Whether the page runs on a phone or tablet, and the memory the browser admits to (Chromium only).
#[cfg(target_arch = "wasm32")]
fn web_device() -> (bool, Option<f32>) {
    use js_sys::Reflect;
    use wasm_bindgen::JsValue;
    let Some(w) = web_sys::window() else { return (false, None) };
    let nav: JsValue = w.navigator().into();
    let get = |o: &JsValue, k: &str| Reflect::get(o, &k.into()).ok().filter(|v| !v.is_undefined() && !v.is_null());
    let ua = get(&nav, "userAgent").and_then(|v| v.as_string()).unwrap_or_default();
    let touch = get(&nav, "maxTouchPoints").and_then(|v| v.as_f64()).unwrap_or(0.0) > 0.0;
    let ua_mobile = get(&nav, "userAgentData").and_then(|d| get(&d, "mobile")).and_then(|v| v.as_bool()).unwrap_or(false);
    // iPads say they're a Mac: a Mac with a touch screen is an iPad
    let mobile = ua_mobile || ["Mobi", "Android", "iPhone", "iPad"].iter().any(|s| ua.contains(s)) || (touch && ua.contains("Macintosh"));
    let mem = get(&nav, "deviceMemory").and_then(|v| v.as_f64()).map(|g| g as f32);
    (mobile, mem)
}
