//! Online play. The server runs every match (the same `Game` as offline) and owns its state; each
//! screen is a mirror that draws ~20 full snapshots a second, moves things smoothly in between and
//! predicts its own taps and throws until the server has acknowledged them.

use crate::game::{AMode, Ev, Foot, Game, Mode, Sfx, State, StatEv, ThrowSpec, Who, BR, STEP};
use glam::{vec3, Vec3};
use serde::{Deserialize, Serialize};

/// Bumped whenever the messages change; a mismatch is told to the player instead of misbehaving.
pub const PROTOCOL: u32 = 18;
/// This build of the game. Bumped with every release (the APK's versionCode is read from here, see
/// `android/app/build.gradle`); the server says which is the latest (`Latest`), so an old app can tell.
pub const APP_BUILD: u32 = 42;
/// Where the newest APK is.
pub const APK_URL: &str = "https://flunkcie.nl/downloads/flunkiebal.apk";
/// An invite link is this and the room's code: the web game joins it, and on Android it opens the app
/// (an App Link: `web/assetlinks.json`, the manifest's intent filter).
pub const JOIN_URL: &str = "https://game.flunkcie.nl/join/";
/// The room code in an invite link (`JOIN_URL`, or the page's `?join=`), if it is one.
pub fn join_code(link: &str) -> Option<String> {
    let s = link.trim().trim_end_matches('/');
    let code = s.split_once("/join/").or_else(|| s.split_once("join=")).map_or(s, |x| x.1);
    (!code.is_empty() && code.len() <= 12 && code.chars().all(|c| c.is_ascii_alphanumeric())).then(|| code.to_ascii_uppercase())
}
pub const SNAP_HZ: f32 = 20.0;
pub const MAX_PEOPLE: usize = 6;
pub const ARENAS: [&str; 7] = ["vondel", "evening", "roof", "cafe", "club", "krakau", "moon"];
/// Gravity in an arena: the same everywhere, the moon too (it plays like any other pitch). An arena with
/// gravity of its own gets it here, on the server and every screen alike.
pub fn arena_gravity(_id: &str) -> f32 {
    crate::game::G
}

/// Where the ball bounces back in an arena.
pub fn arena_bounds(id: &str) -> Option<(f32, f32)> {
    match id {
        "roof" => Some((11.6, 14.6)),
        "gym" => Some((9.2, 13.2)),
        // both are tight rooms round the pitch
        "cafe" => Some((6.7, 8.7)),
        "club" => Some((4.55, 7.65)), // the crowd barriers
        // the parked cars on both sides, the hostel and the fence behind the lines
        "krakau" => Some((8.2, 14.4)),
        _ => None,
    }
}

// ---------- messages ----------
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum ToServer {
    /// `me`: friend code and secret, if there is an account, so the match counts for the stats with friends.
    /// `wear`: body, build, hair and clothes (see the game's `body::Wear`); older games send none
    Host {
        v: u32,
        name: String,
        look: [u8; 7],
        me: (String, String),
        #[serde(default)]
        wear: [u8; 8],
        /// the beer they drink (the game's `scene::BEERS`)
        #[serde(default)]
        beer: u8,
        /// their ball (the game's `scene::BALLS`)
        #[serde(default)]
        ball: u8,
    },
    /// `watch`: as a spectator (`SPECTATOR`), also into a match that's on or a room that's full.
    Join {
        v: u32,
        code: String,
        name: String,
        look: [u8; 7],
        me: (String, String),
        #[serde(default)]
        wear: [u8; 8],
        #[serde(default)]
        beer: u8,
        #[serde(default)]
        ball: u8,
        #[serde(default)]
        watch: bool,
    },
    /// Back after a lost connection: take the same seat again.
    Resume { v: u32, code: String, token: String },
    List,
    Open { open: bool },
    /// `stake`: the bet, in coins each (one of `STAKES`; 0 for none).
    /// `bet`: what kind of bet (`BET_*`).
    Config {
        arena: String,
        diff: u8,
        #[serde(default)]
        stake: u32,
        #[serde(default)]
        bet: u8,
        /// a tournament (`TOURNEY_SIZES`: this many teams; 0: an ordinary match)
        #[serde(default)]
        tourney: u8,
    },
    /// Find me a match (`FromServer::Queued` while it looks): with whoever else is looking, a room made for
    /// the lot (2 to `MM_MAX` people, a random arena), the match starting by itself.
    Queue {
        v: u32,
        name: String,
        look: [u8; 7],
        me: (String, String),
        #[serde(default)]
        wear: [u8; 8],
        #[serde(default)]
        beer: u8,
        #[serde(default)]
        ball: u8,
    },
    /// Stop looking.
    Unqueue,
    /// In a tournament's lobby: join this team of people (`TOURNEY_SQUADS`).
    Squad { squad: u8 },
    /// A player says yes (or no) to the bet on the table: a match with a bet only starts once every player has.
    BetAgree { yes: bool },
    /// Back a team with coins (one of `SIDE_STAKES`; 0 takes it back), players and spectators alike, in the
    /// lobby. Taken at kickoff; those who backed the winner share the whole pool by what they put in.
    SideBet { team: u8, coins: u32 },
    Team { team: u8 },
    Start,
    /// Something done in the match; `n` counts up and comes back as the snapshot's `a`.
    Input { n: u32, i: Input },
    Qm { i: u8 },
    /// A typed message to everyone in the room, in the lobby or during the match (`ROOM_CHAT` chars at most).
    Chat { text: String },
    /// An animation for everyone to see. Nothing in the match changes.
    Emote { i: u8 },
    /// Where the thrower has the ball while aiming (world, metres): passed on so the others see their arm
    /// move with it. Nothing in the match changes; the throw itself is an `Input`.
    Aim { p: [f32; 3] },
    Leave,
    /// Once a second: `c` is echoed for the round trip, `r` is the last one measured, `s`/`d` say
    /// which snapshot was last applied and what the state looked like after it.
    Hb { c: f64, r: f32, s: u32, d: u32 },
    // ---------- friends: on a connection of its own, open as long as the game runs ----------
    /// Log in, or with no code yet, get an account. `only`: never a new account; a code and secret the
    /// server doesn't know get `AuthErr` instead (the web version, which logs in with a password).
    SHello {
        v: u32,
        code: String,
        secret: String,
        name: String,
        #[serde(default)]
        only: bool,
    },
    /// A new account with a username and password (the web version).
    Register { v: u32, user: String, pass: String, name: String },
    /// Log in with a username and password: the answer is `Me`, as after `SHello`, or `AuthErr`.
    Login { v: u32, user: String, pass: String, name: String },
    /// Your progression (XP, records, look), kept on the server for an account with a password.
    /// `data` is the game's own; the server only stores it. `rev` counts up with every change.
    SProgress { rev: u64, data: String },
    SName { name: String },
    /// What you're up to, for your friends: see `STATUS_*`; and the room you're in (empty: none), so a
    /// friend can join or watch.
    SStatus {
        status: u8,
        #[serde(default)]
        room: String,
    },
    /// Send a request, or accept one by sending one back.
    FriendAdd { code: String },
    /// Decline a request, take one back, or end a friendship.
    FriendRemove { code: String },
    Say { to: String, text: String },
    /// Open a chat: returns recent messages and marks them read.
    ChatOpen { with: String },
    Invite { to: String, room: String },
    /// What you two have played, the server keeps count.
    FriendStats { with: String },
    /// The leaderboard, sorted by `BOARD_*`: the answer is `Board`.
    Board { by: u8 },
    /// Buy something from the shop (a hat or clothes, by number, see `price_of`): the answer is `Wallet`.
    Buy { item: u8 },
    /// A bug report, from anyone, logged in or not: what they wrote, and what the game adds about itself
    /// (build, platform, screen, its last log lines). The answer is `BugSaved`.
    Bug { v: u32, text: String, info: String },
    /// Coins for playing on your own (`EARN_*`, `a` as each says): the server pays by the kind, at most
    /// `OFFLINE_COINS_DAY` a day and not too often (it can't see these matches; the cap keeps it fair).
    Earn { kind: u8, a: u32 },
    /// A finished drill (`Drill::idx`) and its result (the throwing drill's points, the others' seconds):
    /// the server keeps each account's best for the drill leaderboards (`BOARD_DRILLS`).
    Drill { kind: u8, v: f32 },
    /// Your profile picture: a square PNG of at most `PIC_PX` pixels, base64 (`b64_encode`); empty takes it
    /// down. Logged in only. The answer is `Pic` (yours, its new revision).
    Pic { png: String },
    /// Someone's profile picture (when a `Friend` or `BoardRow` names a revision you haven't got): `Pic`.
    PicGet { code: String },
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "k", rename_all = "lowercase")]
pub enum Input {
    Throw { o: [f32; 3], yaw: f32, dist: f32, curve: f32, ring: u8 },
    /// `at` is the tap's time on the player's device, so network hiccups don't look like an autoclicker.
    Drink { hold: bool, at: f64 },
    Pad { foot: u8, at: f64 },
    Sneak,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum FromServer {
    Welcome { code: String, id: u32, token: String, resumed: bool },
    Roster {
        members: Vec<Member>,
        host: u32,
        arena: String,
        diff: u8,
        phase: u8,
        open: bool,
        /// the bet, in coins each (0: none)
        #[serde(default)]
        stake: u32,
        /// the lobby's tournament setting (`Config.tourney`)
        #[serde(default)]
        tourney: u8,
        /// matchmaking made this room: its matches start by themselves
        #[serde(default)]
        mm: bool,
    },
    /// `a`: the last input of yours this snapshot includes.
    Snap { a: u32, s: Box<Snap> },
    /// Everyone's connection, once a second.
    Status { l: Vec<(u32, u16, u8)> },
    /// Something that went wrong or changed, in words, for right now.
    Notice { title: String, sub: String },
    /// Looking for a match: how many are looking (you too), and how long you have been (seconds).
    Queued { n: u32, wait: u32 },
    /// The room's tournament (`Config.tourney`), whenever it moves on: see `Tourney`.
    Tourney { tourney: Tourney },
    /// An input the server turned down.
    Reject { n: u32, why: String },
    Qm { i: u8, from: u32 },
    /// The bets on the table: the match bet (`kind`, `stake` each, who's agreed) and the side bets
    /// (seat, team, coins). Sent whenever any of it changes.
    Bets { kind: u8, stake: u32, agreed: Vec<u32>, sides: Vec<(u32, u8, u32)> },
    /// Someone in the room said something (`ToServer::Chat`), passed on to everyone else.
    Chat { text: String, from: u32 },
    Emote { i: u8, from: u32 },
    /// The thrower's ball while they aim (`ToServer::Aim`), passed on to everyone else.
    Aim { p: [f32; 3], from: u32 },
    Rooms { rooms: Vec<RoomInfo> },
    Pong { c: f64 },
    Err { msg: String, fatal: bool },
    Closed { why: String },
    /// The first thing on every connection: the newest build of the game (`APP_BUILD`) there is.
    Latest { build: u32 },
    /// A bug report was kept (`ok`), or why not.
    BugSaved { ok: bool, msg: String },
    // ---------- friends ----------
    /// `user`: the username, for an account with a password (filed in lower case; `name` is it as typed,
    /// and that account's name for good).
    Me {
        code: String,
        secret: String,
        name: String,
        #[serde(default)]
        user: String,
    },
    /// After `Me`, for an account with a password: the progression kept for it (`data` empty if none yet).
    Progress { rev: u64, data: String },
    /// Login, sign-up or a kept session that didn't work; the session is over.
    AuthErr { msg: String },
    Friends { friends: Vec<Friend>, requests: Vec<Friend>, sent: Vec<Friend> },
    Said { with: String, m: ChatMsg },
    History { with: String, msgs: Vec<ChatMsg> },
    Invited { code: String, name: String, room: String },
    /// Something to tell you about while you're not looking (an invite, a message), kept for the
    /// phone's background check too (`NotesReq`).
    Note { note: Note },
    FriendStats { with: String, s: PairStats },
    /// Your coins and what you've bought, after logging in and whenever it changes. `gain` is how much
    /// that change was and `why` says what for (nothing to say: 0 and empty).
    Wallet { coins: u32, owned: Vec<u8>, gain: i64, why: String },
    /// Your rating after a rated match, and how much it moved.
    Rating { mmr: i32, delta: i32 },
    /// The top of the leaderboard, and where you are on it (None: not on it yet).
    Board { by: u8, rows: Vec<BoardRow>, me: Option<BoardRow> },
    /// Not fatal, for the friends screen.
    SocialErr { msg: String },
    /// Someone's profile picture (`ToServer::Pic`), base64 PNG; `rev` 0 and empty: none.
    Pic { code: String, rev: u32, png: String },
}

/// A notification for someone. `id` counts up per account, so a phone shows each one once.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Note {
    pub id: u64,
    /// `NOTE_*`
    pub kind: u8,
    /// who it's from: friend code and name
    pub from: String,
    pub name: String,
    /// the message, for `NOTE_MSG`
    pub text: String,
    /// the room, for `NOTE_INVITE`
    pub room: String,
    /// unix seconds
    pub at: u64,
}
pub const NOTE_INVITE: u8 = 0;
pub const NOTE_MSG: u8 = 1;
/// News from the FlunkCie (`NEWS_PATH`): `name` is the title, `text` the message, `from` empty.
pub const NOTE_NEWS: u8 = 2;
/// How long an invite stays good (an invite to someone who's offline is only seen later).
pub const INVITE_KEEP: u64 = 30 * 60;
/// The phone's background check, a plain HTTP POST to `NOTES_PATH` (the game's sockets are closed then):
/// the notes newer than `after`.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct NotesReq {
    pub code: String,
    pub secret: String,
    pub after: u64,
}
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct NotesResp {
    pub notes: Vec<Note>,
    /// the newest build there is, as in `Latest`
    pub build: u32,
}
pub const NOTES_PATH: &str = "/api/notes";
/// News for everyone, or one account: a plain HTTP POST of a `NewsReq` to the server, with the key the
/// server was started with (`FLUNKI_NEWS_KEY`; without one, nobody can). Each account gets it as a
/// `NOTE_NEWS` notification. The answer: `{"sent": <accounts>}`.
pub const NEWS_PATH: &str = "/api/news";
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct NewsReq {
    pub key: String,
    pub title: String,
    pub text: String,
    /// a friend code or username; empty: everyone
    #[serde(default)]
    pub to: String,
}
/// The longest news: title, text.
pub const NEWS_TITLE: usize = 60;
pub const NEWS_TEXT: usize = 400;
/// The longest bug report: what the player wrote, and what the game adds (they share one message).
pub const BUG_TEXT: usize = 1000;
pub const BUG_INFO: usize = 5000;
/// The server's address for plain HTTP: the same place as its websocket.
pub fn http_url(ws: &str) -> String {
    let ws = ws.trim().trim_end_matches('/');
    if let Some(r) = ws.strip_prefix("wss://") {
        format!("https://{r}")
    } else if let Some(r) = ws.strip_prefix("ws://") {
        format!("http://{r}")
    } else {
        ws.to_string()
    }
}

// ---------- tournaments and matchmaking ----------
/// How many teams a tournament can have.
pub const TOURNEY_SIZES: [u8; 3] = [4, 8, 16];
/// A knock-out tournament: `names[i]` is entrant i; `order` the bracket as it started (pairs play);
/// `alive` the ones still in, in bracket order; `round` counts from 0; `results` every match so far (a, b,
/// winner); `playing` the match on now; `humans[k]`: tournament team k's entrant (online the room's
/// squads, offline you are 0). `champion` once it's won.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Tourney {
    pub size: u8,
    pub names: Vec<String>,
    #[serde(default)]
    pub order: Vec<u8>,
    pub alive: Vec<u8>,
    pub round: u8,
    pub results: Vec<(u8, u8, u8)>,
    pub playing: Option<(u8, u8)>,
    pub humans: Vec<Option<u8>>,
    pub champion: Option<u8>,
    /// the arena of each match, picked at random
    pub arena: String,
}
/// The other teams in a tournament.
pub const TOURNEY_NAMES: [&str; 18] = [
    "Kronkorken FC", "De Dorstige Duiven", "Bierbrouwers", "Pils & Passie", "De Schuimkoppen", "Vondelvrienden",
    "Flunk Royale", "De Kratjeskoningen", "Hop Hop Hoera", "Natte Neuzen", "De Doordrinkers", "Statiegeld FC",
    "Gouden Gerstenat", "De Bodemloze Bekers", "Krat & Kater", "Tapkraan United", "De Laatste Slok", "Speciaalbier SV",
];
/// An online tournament's lobby: how many teams of people it can have (`Member.squad`), and how many
/// people in all.
pub const TOURNEY_SQUADS: usize = 8;
pub const TOURNEY_PEOPLE: usize = 24;
impl Tourney {
    /// A new one: `size` entrants, the human ones first (spread out over the bracket, so they meet as late
    /// as can be), the others named from `TOURNEY_NAMES`.
    pub fn new(size: u8, humans: &[String], seed: u64) -> Tourney {
        let size = if TOURNEY_SIZES.contains(&size) { size } else { 4 };
        let nh = humans.len().min(size as usize);
        let mut h = seed | 1;
        let mut rnd = move |n: usize| {
            h ^= h << 13;
            h ^= h >> 7;
            h ^= h << 17;
            (h % n.max(1) as u64) as usize
        };
        let mut pool: Vec<&str> = TOURNEY_NAMES.to_vec();
        let mut names: Vec<String> = humans.iter().take(nh).cloned().collect();
        while names.len() < size as usize {
            let k = rnd(pool.len());
            names.push(pool.remove(k).to_string());
        }
        // where the people go: evenly over the bracket, by the bracket's own spreading order (1 and 2 in
        // different halves, 3 and 4 in the other quarters…)
        let spread = spread_slots(size as usize);
        let mut alive = vec![u8::MAX; size as usize];
        for (k, slot) in spread.iter().take(nh).enumerate() {
            alive[*slot] = k as u8;
        }
        let mut others: Vec<u8> = (nh as u8..size).collect();
        for i in (1..others.len()).rev() {
            others.swap(i, rnd(i + 1));
        }
        let mut it = others.into_iter();
        for a in alive.iter_mut().filter(|a| **a == u8::MAX) {
            *a = it.next().unwrap_or(0);
        }
        let humans = (0..nh as u8).map(Some).collect();
        Tourney { size, names, order: alive.clone(), alive, round: 0, results: Vec::new(), playing: None, humans, champion: None, arena: String::new() }
    }
    /// Every round's matches so far, from the first: (a, b, the winner once it's played).
    pub fn tree(&self) -> Vec<Vec<(u8, u8, Option<u8>)>> {
        let mut out = Vec::new();
        let mut field: Vec<u8> = if self.order.is_empty() { self.alive.clone() } else { self.order.clone() };
        while field.len() >= 2 {
            let round: Vec<(u8, u8, Option<u8>)> = field.chunks(2).filter(|p| p.len() == 2).map(|p| (p[0], p[1], self.results.iter().find(|r| (r.0, r.1) == (p[0], p[1])).map(|r| r.2))).collect();
            let next: Vec<u8> = round.iter().filter_map(|m| m.2).collect();
            let done = next.len() == round.len();
            out.push(round);
            if !done {
                break;
            }
            field = next;
        }
        out
    }
    /// The rounds there are (2 for 4 teams, 4 for 16), and what this one's called.
    pub fn rounds(&self) -> u8 {
        (self.size as f32).log2().round() as u8
    }
    pub fn round_name(&self) -> &'static str {
        match self.rounds().saturating_sub(self.round) {
            1 => "Final",
            2 => "Semi-finals",
            3 => "Quarter-finals",
            _ => "Round of 16",
        }
    }
    /// This round's matches still to be played (pairs of `alive` without a result in this round).
    pub fn pending(&self) -> Vec<(u8, u8)> {
        self.alive.chunks(2).filter(|p| p.len() == 2).map(|p| (p[0], p[1])).filter(|(a, b)| !self.done_this_round(*a, *b)).collect()
    }
    fn done_this_round(&self, a: u8, b: u8) -> bool {
        let skip = self.results.len() - self.played_this_round();
        self.results[skip..].iter().any(|r| (r.0, r.1) == (a, b))
    }
    fn played_this_round(&self) -> usize {
        // results are kept in order: the last ones belong to this round
        let mut n = 0;
        for r in self.results.iter().rev() {
            if self.alive.contains(&r.0) && self.alive.contains(&r.1) {
                n += 1;
            } else {
                break;
            }
        }
        n
    }
    /// Is `e` one of the room's own (people, not the computer)?
    pub fn human(&self, e: u8) -> bool {
        self.humans.contains(&Some(e))
    }
    /// A match is over: `winner` goes on. Once every match of the round is in, the next round.
    pub fn record(&mut self, a: u8, b: u8, winner: u8) {
        self.results.push((a, b, winner));
        if self.playing == Some((a, b)) {
            self.playing = None;
        }
        if self.pending().is_empty() {
            let won: Vec<u8> = self.alive.chunks(2).filter_map(|p| self.results.iter().rev().find(|r| (r.0, r.1) == (p[0], p.get(1).copied().unwrap_or(p[0]))).map(|r| r.2)).collect();
            self.alive = won;
            if self.alive.len() <= 1 {
                self.champion = self.alive.first().copied();
            } else {
                self.round += 1;
            }
        }
    }
    /// How many matches entrant `e` has won.
    pub fn wins(&self, e: u8) -> u32 {
        self.results.iter().filter(|r| r.2 == e).count() as u32
    }
    /// Is `e` still in it?
    pub fn alive(&self, e: u8) -> bool {
        self.champion.map_or(self.alive.contains(&e), |c| c == e)
    }
}
/// The bracket's seeding order for `n` slots (a power of two): slot of the 1st, 2nd, 3rd… so that each
/// next one lands as far from the others as it can (1 and 2 in different halves, and so on).
fn spread_slots(n: usize) -> Vec<usize> {
    let mut seeds = vec![0usize];
    while seeds.len() < n {
        let m = seeds.len() * 2;
        seeds = seeds.iter().flat_map(|&s| [s, m - 1 - s]).collect();
    }
    // seeds[slot] = seed: invert, so the k-th seed's slot comes k-th
    let mut slot = vec![0; n];
    for (i, s) in seeds.iter().enumerate() {
        slot[*s] = i;
    }
    slot
}
/// Matchmaking: the most people in a match it makes, and how long it waits for more once two are looking.
pub const MM_MAX: usize = 6;
pub const MM_WAIT: f32 = 12.0;
/// A matched room's lobby: this long to see who's in, then the match starts by itself.
pub const MM_START: f32 = 6.0;
/// An arena at random (matchmaking, tournaments).
pub fn random_arena(seed: u64) -> &'static str {
    ARENAS[(seed.wrapping_mul(0x9e3779b97f4a7c15) >> 33) as usize % ARENAS.len()]
}

// ---------- coins and the leaderboard ----------
/// Every account starts with this much, and gets the daily bonus the first time it's on each day (UTC).
pub const START_COINS: u32 = 100;
pub const DAILY_COINS: u32 = 25;
/// A finished online match, against people: win or lose. Against only the computer: a win.
pub const WIN_COINS: u32 = 35;
pub const LOSS_COINS: u32 = 12;
pub const CPU_WIN_COINS: u32 = 15;
/// The first match won each day (online or on your own) pays this on top.
pub const FIRST_WIN_COINS: u32 = 50;
/// The most coins online matches earn an account in a day (bets and tournaments aside).
pub const MATCH_COINS_DAY: u32 = 600;
/// Playing on your own (`ToServer::Earn`): what each kind pays, and the most it all pays in a day.
pub const EARN_CPU_WIN: u8 = 0;
pub const EARN_CPU_LOSS: u8 = 1;
pub const EARN_DRILL: u8 = 2;
pub const EARN_TOURNEY: u8 = 3;
pub const OFFLINE_COINS_DAY: u32 = 400;
/// A win against the computer, by its difficulty (`a`); a loss pays a little, more against a harder one.
pub const CPU_WIN_PAY: [u32; 3] = [10, 18, 28];
pub const CPU_LOSS_PAY: [u32; 3] = [2, 4, 7];
/// How much more (or less) beating a stronger (weaker) computer is worth: by its difficulty.
pub const SKILL_MULT: [f32; 3] = [0.6, 1.0, 1.5];
pub fn skill_pay(base: u32, diff: u8) -> u32 {
    (base as f32 * SKILL_MULT[(diff as usize).min(2)]).round() as u32
}
/// Online against people: a win (or a loss) is worth more against a higher rating, less against a lower:
/// `them` and `mine` are the teams' average ratings.
pub fn rating_pay(base: u32, them: f32, mine: f32) -> u32 {
    (base as f32 * (1.0 + (them - mine) / 400.0).clamp(0.5, 2.0)).round() as u32
}
/// A drill: done, or a new record (`a` = 1).
pub const DRILL_PAY: [u32; 2] = [5, 15];
/// A tournament: each match won, and winning it all by its size (4, 8, 16 teams), times `SKILL_MULT` for
/// the computer's difficulty. Online the server pays these (twice over) itself; on your own `a` is matches
/// won (low byte), the size (next byte), +65536 when champion, and the difficulty × 131072.
pub const TOURNEY_WIN_PAY: u32 = 25;
pub fn tourney_champion_pay(size: u8) -> u32 {
    match size {
        16 => 400,
        8 => 200,
        _ => 100,
    }
}
/// What a `ToServer::Earn` is worth (before the day's cap), and why, for the banner.
pub fn earn_pay(kind: u8, a: u32) -> (u32, &'static str) {
    match kind {
        EARN_CPU_WIN => (CPU_WIN_PAY[(a as usize).min(2)], "You beat the computer"),
        EARN_CPU_LOSS => (CPU_LOSS_PAY[(a as usize).min(2)], "For playing"),
        EARN_DRILL => (DRILL_PAY[(a as usize).min(1)], if a > 0 { "New record!" } else { "Training" }),
        EARN_TOURNEY => {
            let wins = (a & 0xff).min(4);
            let champ = a & 0x10000 != 0;
            let size = ((a >> 8) & 0xff) as u8;
            let diff = ((a >> 17) & 3) as u8;
            (skill_pay(wins * TOURNEY_WIN_PAY + if champ { tourney_champion_pay(size) } else { 0 }, diff), if champ { "Tournament champions!" } else { "Tournament" })
        }
        _ => (0, ""),
    }
}
/// What the host of a room can bet: each player puts this many coins in, the winners share the pot.
pub const STAKES: [u32; 6] = [0, 10, 25, 50, 100, 250];
/// The kinds of match bet: the winning team's players share the pot; the one with the most hits takes it
/// all (ties share); the team that hits first takes it.
pub const BET_TEAM: u8 = 0;
pub const BET_TOP: u8 = 1;
pub const BET_FIRST: u8 = 2;
pub const BET_KINDS: [(u8, &str, &str); 3] = [(BET_TEAM, "Winners share", "The winning team splits the pot"), (BET_TOP, "Top hitter", "Most hits takes it all"), (BET_FIRST, "First hit", "The first team to hit takes it")];
/// What a side bet can be.
pub const SIDE_STAKES: [u32; 5] = [0, 10, 25, 50, 100];
/// What a side bet on `team` pays back per coin, as it stands: the whole pool over what backs that team.
pub fn side_odds(sides: &[(u32, u8, u32)], team: u8) -> Option<f32> {
    let total: u32 = sides.iter().map(|s| s.2).sum();
    let on: u32 = sides.iter().filter(|s| s.1 == team).map(|s| s.2).sum();
    (on > 0).then(|| total as f32 / on as f32)
}
/// The shop: (hat, price). Hats in here are bought, never unlocked by level.
pub const SHOP: [(u8, u32); 5] = [(6, 150), (7, 250), (8, 400), (9, 600), (10, 1000)];
/// Balls for sale: item `BALL_ITEM0 + k` is the game's `scene::BALLS[k]`, at this price (0: everyone's).
pub const BALL_ITEM0: u8 = 150;
pub const BALL_PRICES: [u32; 8] = [0, 150, 250, 500, 300, 1200, 200, 800];
/// Beers for sale: item `BEER_ITEM0 + k` is the game's `scene::BEERS[k]`, at this price (0: everyone's).
pub const BEER_ITEM0: u8 = 170;
pub const BEER_PRICES: [u32; 12] = [0, 100, 150, 120, 200, 100, 120, 150, 150, 600, 80, 250];
/// A ball's or a beer's item number, and back: (ball?, which).
pub fn ball_item(k: u8) -> u8 {
    BALL_ITEM0 + k
}
pub fn beer_item(k: u8) -> u8 {
    BEER_ITEM0 + k
}
pub fn ball_or_beer(item: u8) -> Option<(bool, u8)> {
    let k = item.wrapping_sub(BALL_ITEM0);
    let j = item.wrapping_sub(BEER_ITEM0);
    if (k as usize) < BALL_PRICES.len() {
        Some((true, k))
    } else if (j as usize) < BEER_PRICES.len() {
        Some((false, j))
    } else {
        None
    }
}
/// What a ball or a beer costs (0: everyone has it).
pub fn ball_beer_price(item: u8) -> Option<u32> {
    ball_or_beer(item).map(|(ball, k)| if ball { BALL_PRICES[k as usize] } else { BEER_PRICES[k as usize] })
}
/// What something in the shop costs without a discount (`None`: not for sale; clothes, balls and beers that
/// cost nothing everyone has). Costumes (`BUNDLE0` up) depend on what you have: see `bundle_price`.
pub fn price_of(item: u8) -> Option<u32> {
    SHOP.iter()
        .find(|s| s.0 == item)
        .map(|s| s.1)
        .or_else(|| clothes(item).map(|c| c.price).filter(|p| *p > 0))
        .or_else(|| ball_beer_price(item).filter(|p| *p > 0))
}
/// Everything with a price of its own (not costumes): (item, rarity), for the featured items and flash deals.
fn for_sale() -> Vec<(u8, u8)> {
    let bb = (0..BALL_PRICES.len() as u8).map(ball_item).chain((0..BEER_PRICES.len() as u8).map(beer_item));
    CLOTHES
        .iter()
        .filter(|c| c.price > 0)
        .map(|c| (c.id, c.rarity))
        .chain(SHOP.iter().map(|&(h, p)| (h, hat_rarity(p))))
        .chain(bb.filter_map(|i| ball_beer_price(i).filter(|p| *p > 0).map(|p| (i, hat_rarity(p)))))
        .collect()
}
/// What something costs today (`day`: days since 1970, UTC): the day's featured items are `FEATURED_OFF` %
/// cheaper.
pub fn price_on(item: u8, day: u64) -> Option<u32> {
    let p = price_of(item)?;
    let (big, small) = featured(day);
    Some(if big.contains(&item) || small.contains(&item) { p * (100 - FEATURED_OFF) / 100 } else { p })
}
/// Flash deals: every `FLASH_SECS` a new one, `FLASH_OFF` % off, the same for everyone.
pub const FLASH_SECS: u64 = 3 * 3600;
pub const FLASH_OFF: u32 = 40;
/// The flash deal of the window `secs` (seconds since 1970, UTC) is in: never one of the day's featured.
pub fn flash(secs: u64) -> u8 {
    let w = secs / FLASH_SECS;
    let (big, small) = featured(secs / 86400);
    let all: Vec<u8> = for_sale().into_iter().map(|x| x.0).filter(|i| price_of(*i).unwrap_or(0) >= 100 && !big.contains(i) && !small.contains(i)).collect();
    let h = (w.wrapping_mul(0x9e3779b97f4a7c15) ^ 0x5bd1e995) >> 17;
    all.get(h as usize % all.len().max(1)).copied().unwrap_or(SHOP[0].0)
}
/// What something costs right now: the flash deal, the day's featured discount, or its price.
pub fn price_at(item: u8, secs: u64) -> Option<u32> {
    let p = price_of(item)?;
    if flash(secs) == item {
        return Some(p * (100 - FLASH_OFF) / 100);
    }
    price_on(item, secs / 86400)
}
pub const FEATURED_OFF: u32 = 20;
/// A costume costs this much less than its pieces (those you don't have yet).
pub const BUNDLE_OFF: u32 = 25;
/// Costumes are numbered from here, in `bundles()` order.
pub const BUNDLE0: u8 = 200;
/// The shop's rarity of a hat for sale (by its price).
pub fn hat_rarity(price: u32) -> u8 {
    match price {
        0..=200 => 1,
        201..=450 => 2,
        451..=800 => 3,
        _ => 4,
    }
}
/// Today's featured items: two big ones (epic or legendary) and six more, the same for everyone.
pub fn featured(day: u64) -> ([u8; 2], [u8; 6]) {
    let mut h = day.wrapping_mul(0x9e3779b97f4a7c15) | 1;
    let mut next = |n: usize| {
        h ^= h << 13;
        h ^= h >> 7;
        h ^= h << 17;
        (h % n.max(1) as u64) as usize
    };
    let all = for_sale();
    let mut taken: Vec<u8> = Vec::new();
    let mut pick = |good: &dyn Fn(u8) -> bool, out: &mut [u8]| {
        let pool: Vec<u8> = all.iter().filter(|(_, r)| good(*r)).map(|(i, _)| *i).collect();
        for slot in out.iter_mut() {
            for _ in 0..64 {
                let i = pool[next(pool.len())];
                if !taken.contains(&i) {
                    taken.push(i);
                    *slot = i;
                    break;
                }
            }
        }
    };
    let (mut big, mut small) = ([0; 2], [0; 6]);
    pick(&|r| r >= 3, &mut big);
    pick(&|r| r < 4, &mut small);
    (big, small)
}
/// A costume: everything of one outfit (hair, face, top, trousers, shoes) together.
#[derive(Clone, Debug)]
pub struct Bundle {
    pub id: u8,
    pub name: &'static str,
    /// "m/Punk": the men's or the women's, and the outfit's pieces' names start with this
    pub set: &'static str,
    pub items: Vec<u8>,
}
/// Every costume: the outfits with at least three pieces that aren't all free.
pub fn bundles() -> Vec<Bundle> {
    let mut out = Vec::new();
    for (set, name) in COSTUMES {
        let items: Vec<u8> = CLOTHES.iter().filter(|c| c.piece.strip_prefix(set).is_some_and(|r| r.starts_with('_'))).map(|c| c.id).collect();
        if items.len() >= 3 && items.iter().any(|i| price_of(*i).is_some()) {
            out.push(Bundle { id: BUNDLE0 + out.len() as u8, name, set, items });
        }
    }
    out
}
pub fn bundle(id: u8) -> Option<Bundle> {
    bundles().into_iter().find(|b| b.id == id)
}
/// What a costume costs someone who has `owned`: its pieces they don't have, less `BUNDLE_OFF` %; and those pieces.
pub fn bundle_price(b: &Bundle, owned: &[u8]) -> (u32, Vec<u8>) {
    let missing: Vec<u8> = b.items.iter().copied().filter(|i| price_of(*i).is_some() && !owned.contains(i)).collect();
    let sum: u32 = missing.iter().filter_map(|i| price_of(*i)).sum();
    (sum * (100 - BUNDLE_OFF) / 100, missing)
}
/// The outfits, by the start of their pieces' names, and what the shop calls them.
pub const COSTUMES: [(&str, &str); 22] = [
    ("m/Casual", "Casual"),
    ("m/Casual2", "Street"),
    ("m/Beach", "Beach Bum"),
    ("m/Worker", "Site Worker"),
    ("m/Farmer", "Farmer"),
    ("m/Suit", "Business"),
    ("m/Punk", "Punk"),
    ("m/Adventurer", "Explorer"),
    ("m/Swat", "SWAT"),
    ("m/SpaceSuit", "Astronaut"),
    ("m/King", "Royalty"),
    ("m/Horse", "Horse Head"),
    ("f/Casual", "Casual"),
    ("f/Worker", "Site Worker"),
    ("f/Formal", "Gala"),
    ("f/Suit", "Business"),
    ("f/Punk", "Punk"),
    ("f/Adventurer", "Explorer"),
    ("f/Medieval", "Ranger"),
    ("f/Soldier", "Soldier"),
    ("f/SciFi", "Sci-fi"),
    ("f/Witch", "Witch"),
];
/// A piece of clothing (or a hairstyle) from the people's meshes: `piece` is "m/" or "f/" (the men's or
/// the women's) and the mesh's name; `rarity` 0 common … 4 legendary. Numbers from 32 up; hats are 1–31.
#[derive(Clone, Copy, Debug)]
pub struct Item {
    pub id: u8,
    pub piece: &'static str,
    pub name: &'static str,
    pub price: u32,
    pub rarity: u8,
}
pub fn clothes(id: u8) -> Option<&'static Item> {
    CLOTHES.get((id as usize).wrapping_sub(32)).filter(|c| c.id == id)
}
/// Every piece of the Ultimate Modular Men and Women packs (Quaternius), in the order of the game's meshes
/// (`assets/people_m.glb`, then `people_f.glb`): the shop's pictures (`assets/shop.png`) go by that order too.
pub const CLOTHES: [Item; 106] = [
    Item { id: 32, piece: "m/Adventurer_Body", name: "Explorer top", price: 360, rarity: 2 },
    Item { id: 33, piece: "m/Adventurer_Feet", name: "Explorer shoes", price: 180, rarity: 2 },
    Item { id: 34, piece: "m/Adventurer_Hair", name: "Explorer hair", price: 300, rarity: 2 },
    Item { id: 35, piece: "m/Adventurer_Head", name: "Explorer face", price: 240, rarity: 2 },
    Item { id: 36, piece: "m/Adventurer_Legs", name: "Explorer trousers", price: 240, rarity: 2 },
    Item { id: 37, piece: "m/Backpack_Back", name: "Hiking backpack", price: 150, rarity: 1 },
    Item { id: 38, piece: "m/Beach_Body", name: "Beach top", price: 180, rarity: 1 },
    Item { id: 39, piece: "m/Beach_Feet", name: "Flip-flops", price: 90, rarity: 1 },
    Item { id: 40, piece: "m/Beach_Hair", name: "Beach hair", price: 150, rarity: 1 },
    Item { id: 41, piece: "m/Beach_Head", name: "Beach face", price: 120, rarity: 1 },
    Item { id: 42, piece: "m/Beach_Legs", name: "Beach shorts", price: 120, rarity: 1 },
    Item { id: 43, piece: "m/Casual2_Body", name: "Street top", price: 0, rarity: 0 },
    Item { id: 44, piece: "m/Casual2_Feet", name: "Street shoes", price: 0, rarity: 0 },
    Item { id: 45, piece: "m/Casual2_Hair", name: "Street hair", price: 0, rarity: 0 },
    Item { id: 46, piece: "m/Casual2_Head", name: "Street face", price: 0, rarity: 0 },
    Item { id: 47, piece: "m/Casual2_Legs", name: "Street trousers", price: 0, rarity: 0 },
    Item { id: 48, piece: "m/Casual_Body", name: "Casual top", price: 0, rarity: 0 },
    Item { id: 49, piece: "m/Casual_Feet", name: "Casual shoes", price: 0, rarity: 0 },
    Item { id: 50, piece: "m/Casual_Hair", name: "Casual hair", price: 0, rarity: 0 },
    Item { id: 51, piece: "m/Casual_Head", name: "Casual face", price: 0, rarity: 0 },
    Item { id: 52, piece: "m/Casual_Legs", name: "Casual trousers", price: 0, rarity: 0 },
    Item { id: 53, piece: "m/Farmer_Body", name: "Farmer top", price: 180, rarity: 1 },
    Item { id: 54, piece: "m/Farmer_Feet", name: "Farmer shoes", price: 90, rarity: 1 },
    Item { id: 55, piece: "m/Farmer_Head", name: "Straw hat", price: 120, rarity: 1 },
    Item { id: 56, piece: "m/Farmer_Legs", name: "Dungarees", price: 120, rarity: 1 },
    Item { id: 57, piece: "m/Horse_Body", name: "Horse hoodie", price: 1080, rarity: 4 },
    Item { id: 58, piece: "m/Horse_Feet", name: "Horse shoes", price: 540, rarity: 4 },
    Item { id: 59, piece: "m/Horse_Head", name: "Horse mask", price: 720, rarity: 4 },
    Item { id: 60, piece: "m/Horse_Legs", name: "Horse trousers", price: 720, rarity: 4 },
    Item { id: 61, piece: "m/King_Body", name: "Royal armour", price: 1080, rarity: 4 },
    Item { id: 62, piece: "m/King_Feet", name: "Royal shoes", price: 540, rarity: 4 },
    Item { id: 63, piece: "m/King_Hair", name: "Royal mane", price: 900, rarity: 4 },
    Item { id: 64, piece: "m/King_Head", name: "Royal crown", price: 720, rarity: 4 },
    Item { id: 65, piece: "m/King_Legs", name: "Royal trousers", price: 720, rarity: 4 },
    Item { id: 66, piece: "m/Punk_Body", name: "Punk top", price: 360, rarity: 2 },
    Item { id: 67, piece: "m/Punk_Feet", name: "Punk shoes", price: 180, rarity: 2 },
    Item { id: 68, piece: "m/Punk_Hair", name: "Punk hair", price: 300, rarity: 2 },
    Item { id: 69, piece: "m/Punk_Head", name: "Punk face", price: 240, rarity: 2 },
    Item { id: 70, piece: "m/Punk_Legs", name: "Punk trousers", price: 240, rarity: 2 },
    Item { id: 71, piece: "m/SpaceSuit_Body", name: "Space suit", price: 660, rarity: 3 },
    Item { id: 72, piece: "m/SpaceSuit_Feet", name: "Astronaut shoes", price: 330, rarity: 3 },
    Item { id: 73, piece: "m/SpaceSuit_Head", name: "Space helmet", price: 440, rarity: 3 },
    Item { id: 74, piece: "m/SpaceSuit_Legs", name: "Astronaut trousers", price: 440, rarity: 3 },
    Item { id: 75, piece: "m/Suit_Body", name: "Suit jacket", price: 360, rarity: 2 },
    Item { id: 76, piece: "m/Suit_Feet", name: "Business shoes", price: 180, rarity: 2 },
    Item { id: 77, piece: "m/Suit_Hair", name: "Business hair", price: 300, rarity: 2 },
    Item { id: 78, piece: "m/Suit_Head", name: "Business face", price: 240, rarity: 2 },
    Item { id: 79, piece: "m/Suit_Legs", name: "Business trousers", price: 240, rarity: 2 },
    Item { id: 80, piece: "m/Swat_Body", name: "Tactical vest", price: 660, rarity: 3 },
    Item { id: 81, piece: "m/Swat_Feet", name: "SWAT shoes", price: 330, rarity: 3 },
    Item { id: 82, piece: "m/Swat_Head", name: "SWAT mask", price: 440, rarity: 3 },
    Item { id: 83, piece: "m/Swat_Legs", name: "SWAT trousers", price: 440, rarity: 3 },
    Item { id: 84, piece: "m/Worker_Body", name: "Hi-vis vest", price: 180, rarity: 1 },
    Item { id: 85, piece: "m/Worker_Feet", name: "Worker shoes", price: 90, rarity: 1 },
    Item { id: 86, piece: "m/Worker_Head", name: "Hard hat & tache", price: 120, rarity: 1 },
    Item { id: 87, piece: "m/Worker_Legs", name: "Worker trousers", price: 120, rarity: 1 },
    Item { id: 88, piece: "f/Adventurer_Feet", name: "Explorer shoes", price: 180, rarity: 2 },
    Item { id: 89, piece: "f/Adventurer_Body", name: "Explorer top", price: 360, rarity: 2 },
    Item { id: 90, piece: "f/Adventurer_Hair", name: "Explorer hair", price: 300, rarity: 2 },
    Item { id: 91, piece: "f/Adventurer_Head", name: "Explorer face", price: 240, rarity: 2 },
    Item { id: 92, piece: "f/Adventurer_Legs", name: "Explorer trousers", price: 240, rarity: 2 },
    Item { id: 93, piece: "f/Casual_Feet", name: "Casual shoes", price: 0, rarity: 0 },
    Item { id: 94, piece: "f/Casual_Body", name: "Casual top", price: 0, rarity: 0 },
    Item { id: 95, piece: "f/Casual_Hair", name: "Casual hair", price: 0, rarity: 0 },
    Item { id: 96, piece: "f/Casual_Head", name: "Casual face", price: 0, rarity: 0 },
    Item { id: 97, piece: "f/Casual_Legs", name: "Casual trousers", price: 0, rarity: 0 },
    Item { id: 98, piece: "f/Formal_Head", name: "Gala face", price: 240, rarity: 2 },
    Item { id: 99, piece: "f/Formal_Feet", name: "Gala shoes", price: 180, rarity: 2 },
    Item { id: 100, piece: "f/Formal_Body", name: "Gala dress", price: 360, rarity: 2 },
    Item { id: 101, piece: "f/Formal_Hair", name: "Gala hair", price: 300, rarity: 2 },
    Item { id: 102, piece: "f/Formal_Legs", name: "Gala trousers", price: 240, rarity: 2 },
    Item { id: 103, piece: "f/Medieval_Feet", name: "Ranger shoes", price: 330, rarity: 3 },
    Item { id: 104, piece: "f/Medieval_Body", name: "Ranger top", price: 660, rarity: 3 },
    Item { id: 105, piece: "f/Medieval_Hair", name: "Ranger hair", price: 550, rarity: 3 },
    Item { id: 106, piece: "f/Medieval_Head", name: "Ranger hood", price: 440, rarity: 3 },
    Item { id: 107, piece: "f/Medieval_Legs", name: "Ranger trousers", price: 440, rarity: 3 },
    Item { id: 108, piece: "f/Punk_Feet", name: "Punk shoes", price: 180, rarity: 2 },
    Item { id: 109, piece: "f/Punk_Body", name: "Punk top", price: 360, rarity: 2 },
    Item { id: 110, piece: "f/Punk_Hair", name: "Punk hair", price: 300, rarity: 2 },
    Item { id: 111, piece: "f/Punk_Head", name: "Punk face", price: 240, rarity: 2 },
    Item { id: 112, piece: "f/Punk_Legs", name: "Punk trousers", price: 240, rarity: 2 },
    Item { id: 113, piece: "f/SciFi_Feet", name: "Sci-fi shoes", price: 330, rarity: 3 },
    Item { id: 114, piece: "f/SciFi_Body", name: "Sci-fi top", price: 660, rarity: 3 },
    Item { id: 115, piece: "f/SciFi_Hair", name: "Sci-fi hair", price: 550, rarity: 3 },
    Item { id: 116, piece: "f/SciFi_Head", name: "Sci-fi headset", price: 440, rarity: 3 },
    Item { id: 117, piece: "f/SciFi_Legs", name: "Sci-fi trousers", price: 440, rarity: 3 },
    Item { id: 118, piece: "f/Soldier_Feet", name: "Soldier shoes", price: 330, rarity: 3 },
    Item { id: 119, piece: "f/Soldier_Body", name: "Soldier top", price: 660, rarity: 3 },
    Item { id: 120, piece: "f/Soldier_Hair", name: "Soldier hair", price: 550, rarity: 3 },
    Item { id: 121, piece: "f/Soldier_Head", name: "Soldier face", price: 440, rarity: 3 },
    Item { id: 122, piece: "f/Soldier_Legs", name: "Soldier trousers", price: 440, rarity: 3 },
    Item { id: 123, piece: "f/Suit_Feet", name: "Business shoes", price: 180, rarity: 2 },
    Item { id: 124, piece: "f/Suit_Body", name: "Suit jacket", price: 360, rarity: 2 },
    Item { id: 125, piece: "f/Suit_Hair", name: "Business hair", price: 300, rarity: 2 },
    Item { id: 126, piece: "f/Suit_Head", name: "Business face", price: 240, rarity: 2 },
    Item { id: 127, piece: "f/Suit_Legs", name: "Business trousers", price: 240, rarity: 2 },
    Item { id: 128, piece: "f/Witch_Feet", name: "Witch shoes", price: 540, rarity: 4 },
    Item { id: 129, piece: "f/Witch_Body", name: "Witch dress", price: 1080, rarity: 4 },
    Item { id: 130, piece: "f/Witch_Hair", name: "Witch hair", price: 900, rarity: 4 },
    Item { id: 131, piece: "f/Witch_Head", name: "Witch hat", price: 720, rarity: 4 },
    Item { id: 132, piece: "f/Witch_Legs", name: "Witch trousers", price: 720, rarity: 4 },
    Item { id: 133, piece: "f/Worker_Feet", name: "Worker shoes", price: 90, rarity: 1 },
    Item { id: 134, piece: "f/Worker_Body", name: "Worker top", price: 180, rarity: 1 },
    Item { id: 135, piece: "f/Worker_Hair", name: "Worker hair", price: 150, rarity: 1 },
    Item { id: 136, piece: "f/Worker_Head", name: "Hard hat", price: 120, rarity: 1 },
    Item { id: 137, piece: "f/Worker_Legs", name: "Worker trousers", price: 120, rarity: 1 },
];
/// The leaderboards: by rating (MMR), wins, coins, hits, and hits per throw (once you've thrown `ACCURACY_MIN`).
pub const BOARD_RATING: u8 = 0;
pub const BOARD_WINS: u8 = 1;
pub const BOARD_COINS: u8 = 2;
pub const BOARD_HITS: u8 = 3;
pub const BOARD_ACCURACY: u8 = 4;
pub const BOARDS: [(u8, &str); 5] = [(BOARD_RATING, "MMR"), (BOARD_WINS, "Wins"), (BOARD_COINS, "Coins"), (BOARD_HITS, "Hits"), (BOARD_ACCURACY, "Hit %")];
/// The drills' leaderboards: everyone's best, `BOARD_DRILL + Drill::idx` (throwing: most points; drinking
/// and running: fastest).
pub const BOARD_DRILL: u8 = 5;
pub const BOARD_DRILLS: [(u8, &str); 3] = [(BOARD_DRILL, "Throwing"), (BOARD_DRILL + 1, "Drinking"), (BOARD_DRILL + 2, "Running")];
/// Could a drill's result be real? Throwing: up to `DRILL_MAX_PTS`; drinking and running take some seconds.
pub fn drill_ok(kind: u8, v: f32) -> bool {
    v.is_finite()
        && match kind {
            0 => v > 0.0 && v <= crate::game::DRILL_MAX_PTS + 0.5,
            1 => (1.0..600.0).contains(&v),
            2 => (3.0..900.0).contains(&v),
            _ => false,
        }
}
pub const ACCURACY_MIN: u32 = 30;
pub const BOARD_TOP: usize = 50;
/// Everyone's rating before their first match against people.
pub const START_RATING: f32 = 1000.0;
/// One line of the leaderboard. Only online matches against other people count.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct BoardRow {
    pub rank: u32,
    pub code: String,
    pub name: String,
    pub rating: i32,
    pub played: u32,
    pub wins: u32,
    pub hits: u32,
    pub throws: u32,
    pub coins: u32,
    /// on a drill's board: their best
    #[serde(default)]
    pub drill: f32,
    /// their profile picture's revision (0: none)
    #[serde(default)]
    pub pic: u32,
}

/// A profile picture's size: square, at most this many pixels a side, and its base64 at most `PIC_MAX` long.
pub const PIC_PX: u32 = 96;
pub const PIC_MAX: usize = 60_000;
/// Is this (base64) a PNG profile picture that fits?
pub fn pic_ok(b64: &str) -> bool {
    if b64.len() > PIC_MAX {
        return false;
    }
    let Some(b) = b64_decode(b64) else { return false };
    let be = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    b.len() > 24 && b.starts_with(b"\x89PNG\r\n\x1a\n") && &b[12..16] == b"IHDR" && (1..=PIC_PX).contains(&be(16)) && (1..=PIC_PX).contains(&be(20))
}
const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
pub fn b64_encode(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            s.push(if k <= c.len() { B64[(n >> (18 - 6 * k) & 63) as usize] as char } else { '=' });
        }
    }
    s
}
pub fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let s = s.trim_end_matches('=').as_bytes();
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for &ch in s {
        let v = B64.iter().position(|&x| x == ch)? as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

pub const STATUS_FREE: u8 = 0;
pub const STATUS_LOBBY: u8 = 1;
pub const STATUS_MATCH: u8 = 2;
pub const CODE_LEN: usize = 8;
pub const MAX_CHAT: usize = 300;
/// The longest typed message in a room: it has to fit in a speech bubble.
pub const ROOM_CHAT: usize = 120;
/// A room's chat as the server passes it on: no control characters, spaces squeezed, at most `ROOM_CHAT`
/// chars. Empty: nothing to send.
pub fn clean_chat(text: &str) -> String {
    let mut out = String::new();
    for w in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend(w.chars().filter(|c| !c.is_control()));
    }
    out.chars().take(ROOM_CHAT).collect()
}
/// The longest `SProgress` the server keeps.
pub const MAX_PROGRESS: usize = 96 * 1024;
pub const USER_MIN: usize = 3;
/// as long as a player's name: the username is the name
pub const USER_MAX: usize = 16;
pub const PASS_MIN: usize = 8;
pub const PASS_MAX: usize = 128;

/// A username as the server files it: lower case, letters, digits, `.`, `_` and `-`.
pub fn clean_user(u: &str) -> Result<String, String> {
    let u = u.trim().to_lowercase();
    if u.chars().count() < USER_MIN || u.chars().count() > USER_MAX {
        return Err(format!("A username has {USER_MIN} to {USER_MAX} characters"));
    }
    if !u.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) {
        return Err("A username has only letters, digits, . _ and -".into());
    }
    Ok(u)
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Friend {
    pub code: String,
    pub name: String,
    pub online: bool,
    pub status: u8,
    pub unread: u32,
    /// the room they're in (in a lobby or a match), to join or watch; empty when none
    #[serde(default)]
    pub room: String,
    /// their profile picture's revision (0: none; `ToServer::PicGet` fetches it)
    #[serde(default)]
    pub pic: u32,
}

/// Your record with one friend, seen from your side. Hits and throws are the two of you, not your teams.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct PairStats {
    pub together: u32,
    pub together_wins: u32,
    pub against: u32,
    pub my_wins: u32,
    pub their_wins: u32,
    pub my_throws: u32,
    pub my_hits: u32,
    pub their_throws: u32,
    pub their_hits: u32,
    pub seconds: u32,
    /// the latest first
    pub recent: Vec<PairMatch>,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PairMatch {
    pub at: u64,
    pub arena: String,
    pub together: bool,
    pub won: bool,
    pub my_hits: u32,
    pub their_hits: u32,
    pub seconds: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ChatMsg {
    pub id: u64,
    /// the sender's friend code
    pub from: String,
    pub text: String,
    /// unix seconds
    pub at: u64,
}

pub const PHASE_LOBBY: u8 = 0;
pub const PHASE_PLAYING: u8 = 1;
pub const PHASE_OVER: u8 = 2;
pub const CONN_GOOD: u8 = 0;
pub const CONN_SLOW: u8 = 1;
pub const CONN_AWAY: u8 = 2;

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct RoomInfo {
    pub code: String,
    pub name: String,
    /// players (not those watching)
    pub n: usize,
    /// a match is on, or it's full: it can only be watched
    #[serde(default)]
    pub playing: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Member {
    pub id: u32,
    pub name: String,
    pub team: u8,
    pub look: [u8; 7], // shirt, skin, hair, shorts, voice, hat, level
    /// body, build, hair and clothes (see the game's `body::Wear`)
    #[serde(default)]
    pub wear: [u8; 8],
    /// the beer they drink: how their bottles look (the game's `scene::BEERS`)
    #[serde(default)]
    pub beer: u8,
    /// the ball they throw (the game's `scene::BALLS`)
    #[serde(default)]
    pub ball: u8,
    /// in a tournament's lobby: the team of people they're in (`TOURNEY_SQUADS`)
    #[serde(default)]
    pub squad: u8,
    /// connection gone; their seat is kept for them
    pub away: bool,
}

pub fn team_of(ms: &[Member], t: u8) -> Vec<&Member> {
    ms.iter().filter(|m| m.team == t).collect()
}
/// Who plays player `i` of team `t`: person k plays player k; a short team shares the spares, and
/// someone who dropped out is covered by whoever is still there. Nobody there: the computer.
/// A team has three players, so it takes three people at most (see `TEAM_MAX`).
pub fn owner_of(ms: &[Member], t: usize, i: usize) -> Option<&Member> {
    let hs: Vec<&Member> = ms.iter().filter(|m| m.team as usize == t && !m.away).collect();
    if hs.is_empty() {
        None
    } else {
        Some(hs[i % hs.len()])
    }
}
/// The players person `id` works on team `t`: their DRINK button and run pads are theirs alone.
pub fn owned(ms: &[Member], t: usize, id: u32) -> Who {
    [0, 1, 2].map(|i| owner_of(ms, t, i).map_or(false, |m| m.id == id))
}
pub const TEAM_MAX: usize = 3;
/// The "team" of those who only watch: on neither side, they play no one, and the match never waits
/// for them. `Team { team: SPECTATOR }` sits out, a team number sits back in (in the lobby).
pub const SPECTATOR: u8 = 2;
/// How many may watch a room besides the players.
pub const MAX_WATCHERS: usize = 12;
/// Set a game's sides from the roster. `me` is None on the server, which is on nobody's side.
pub fn set_sides(g: &mut Game, ms: &[Member], me: Option<u32>) {
    g.mode = Mode::Online;
    for t in 0..2 {
        g.humans[t] = ms.iter().filter(|m| m.team as usize == t && !m.away).count() as u8;
    }
    g.my_team = me.and_then(|id| ms.iter().find(|m| m.id == id)).filter(|m| m.team < SPECTATOR).map(|m| m.team as usize);
    for t in 0..2 {
        for i in 0..3 {
            g.my_players[t][i] = me.is_some() && owner_of(ms, t, i).map(|m| m.id) == me;
        }
    }
}

// ---------- snapshots ----------
/// Everything a screen needs to draw the match. Always complete, so any snapshot repairs a screen.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Snap {
    pub m: u32, // which match
    pub q: u32, // snapshot number
    pub st: u8,
    pub tu: u8,
    pub hi: i8,
    pub wi: i8,
    pub be: [f32; 6],
    pub ou: [bool; 6],
    pub sf: [u32; 2],
    pub ht: [u32; 2],
    pub th: [u32; 2],
    pub ix: [u8; 2],
    pub pl: Vec<[f32; 8]>, // 6 players + referee: x, z, yaw, mode, phase, flags(sip|hold<<1|point<<2|smoking<<3|reach<<4), throw_t, look
    pub rs: f32,           // referee smoke clock
    pub ba: [f32; 6],      // ball position, velocity
    pub bh: i8,
    pub bf: bool,
    pub bc: f32,
    pub bo: [f32; 3], // bottle: theta, tip x, tip z
    pub gz: [f32; 4],
    pub dc: Vec<[f32; 6]>, // each player's drink: gauge, cough, stop_show, hold, hold time, breath rate
    pub rc: Vec<[f32; 3]>, // each player's run pads: last foot, lock, early
    pub kn: Vec<[f32; 5]>,
    pub sn: [f32; 6], // each player's sneaky sip
    pub rp: bool, // runners still out
    pub rr: [i8; 2], // who runs: first and second runner (below 0: nobody)
    pub status: String,
    pub pz: f32, // match paused: seconds until it goes on anyway (below 0: not paused)
    pub pw: u32, // …waiting for this person
    pub al: f32, // seconds until an idle thrower's ball is thrown for them (below 0: no clock)
    pub rb: i8,  // the Strafbier on its way: team * 3 + player (below 0: none)
    pub rh: bool, // …in the referee's hand
    pub tb: i8,   // who threw the ball in the air: team * 3 + player (below 0: nobody)
    pub dg: u32, // digest of the state, see `Game::digest`
    #[serde(default)]
    pub ko: f32, // the kick-off still to go (seconds, `Game::kickoff`): nobody throws yet
    pub ev: Vec<(u32, Ev)>,
    pub sx: Vec<(u32, Sfx)>,
}

fn st_code(s: State) -> u8 {
    match s {
        State::Menu => 0,
        State::Aim => 1,
        State::CpuAim => 2,
        State::Flight => 3,
        State::Run => 4,
        State::Stopped => 5,
        State::Over => 6,
    }
}
fn st_of(c: u8) -> State {
    [State::Menu, State::Aim, State::CpuAim, State::Flight, State::Run, State::Stopped, State::Over][c.min(6) as usize]
}
fn mode_code(m: AMode) -> f32 {
    match m {
        AMode::Idle => 0.0,
        AMode::Run => 1.0,
        AMode::Bend => 2.0,
        AMode::Cheer => 3.0,
        AMode::Sit => 4.0,
    }
}
fn mode_of(c: f32) -> AMode {
    [AMode::Idle, AMode::Run, AMode::Bend, AMode::Cheer, AMode::Sit][(c as usize).min(4)]
}
/// Millimetres are plenty, and keep the JSON short.
fn q(x: f32) -> f32 {
    (x * 1000.0).round() / 1000.0
}

/// The server keeps recent events and sounds, numbered, so a slow screen that skipped snapshots still
/// gets them and notices when it has missed some. Each is kept for a limited time.
#[derive(Default)]
pub struct EvLog {
    pub ev: Vec<(u32, Ev)>,
    pub sx: Vec<(u32, Sfx)>,
    ev_t: Vec<f32>,
    sx_t: Vec<f32>,
    ev_seq: u32,
    sx_seq: u32,
}
impl EvLog {
    pub fn push_ev(&mut self, e: Ev, now: f32) {
        self.ev_seq += 1;
        self.ev.push((self.ev_seq, e));
        self.ev_t.push(now);
    }
    pub fn push_sx(&mut self, s: Sfx, now: f32) {
        self.sx_seq += 1;
        self.sx.push((self.sx_seq, s));
        self.sx_t.push(now);
    }
    pub fn prune(&mut self, now: f32) {
        while self.ev_t.first().map_or(false, |t| now - *t > 5.0) {
            self.ev_t.remove(0);
            self.ev.remove(0);
        }
        while self.sx_t.first().map_or(false, |t| now - *t > 0.6) {
            self.sx_t.remove(0);
            self.sx.remove(0);
        }
    }
}

/// What a screen has predicted and the server has not confirmed yet (see `apply_snapshot`).
#[derive(Clone, Default)]
pub struct Pred {
    /// last inputs sent, by kind
    pub throw_n: u32,
    pub hold_n: u32,
    pub pad_n: u32,
    pub sent_n: u32,
    /// how long ago a predicted throw was made; a throw nobody confirms is dropped
    pub throw_age: f32,
    /// measured round trip: how far this screen's own actions run ahead of the snapshots
    pub rtt: f32,
    /// how far ahead of the server's the ball on this screen is (our own throw)
    pub lead: f32,
    /// sounds already played for a prediction, not to be played again when the server's come in
    pub skip_step: u32,
    pub skip_throw: u32,
    pub skip_bounce: u32,
    pub skip_touch: u32,
    pub skip_bottle: u32,
    /// the ball on screen minus the ball it's flying towards: a snapshot's correction, fading away
    pub ball_err: Vec3,
    /// the bottle tipping on this screen ahead of the server's: (how long, how long to wait for the
    /// server to agree, our own throw)
    pub bottle: Option<(f32, f32, bool)>,
    pub last_ev: u32,
    pub last_sx: u32,
    pub last_q: u32,
    pub match_id: u32,
    /// events the server no longer had by the time a snapshot got through
    pub missed_ev: u32,
    pub skipped_snaps: u32,
    pub digest: u32,
    pub snap_age: f32,
}

impl Game {
    pub fn snapshot(&self, m: u32, seq: u32, log: &EvLog) -> Snap {
        let mut pl = Vec::with_capacity(7);
        let pack = |p: &crate::game::Person| {
            let a = &p.anim;
            let flags = (a.sip as u8) | (a.hold as u8) << 1 | (a.point as u8) << 2 | (a.smoking as u8) << 3 | (a.reach as u8) << 4;
            [q(p.pos.x), q(p.pos.z), q(p.yaw), mode_code(a.mode), q(a.phase), flags as f32, q(a.throw_t), q(a.look)]
        };
        for t in &self.teams {
            for p in &t.players {
                pl.push(pack(p));
            }
        }
        pl.push(pack(&self.referee));
        let mut be = [0.0; 6];
        let mut ou = [false; 6];
        for t in 0..2 {
            for i in 0..3 {
                be[t * 3 + i] = q(self.teams[t].beers[i]);
                ou[t * 3 + i] = self.teams[t].out[i];
            }
        }
        let mut dc = Vec::with_capacity(6);
        let mut rc = Vec::with_capacity(6);
        let mut sn = [-1.0; 6];
        for t in 0..2 {
            for i in 0..3 {
                let d = &self.teams[t].dc[i];
                dc.push([q(d.p), q(d.cough), q(d.stop_show), d.hold as u8 as f32, q(d.ht), q(d.mul)]);
                let r = &self.teams[t].rc[i];
                let last = match r.last {
                    None => 0.0,
                    Some(Foot::L) => 1.0,
                    Some(Foot::R) => 2.0,
                };
                rc.push([last, q(r.lock), self.teams[t].early[i]]);
                sn[t * 3 + i] = self.sneak_progress_of(t, i).map_or(-1.0, q);
            }
        }
        Snap {
            m,
            q: seq,
            st: st_code(self.state),
            tu: self.turn as u8,
            hi: self.hitter.map_or(-1, |h| h as i8),
            wi: self.win.map_or(-1, |w| w as i8),
            be,
            ou,
            sf: [self.teams[0].straf, self.teams[1].straf],
            ht: [self.teams[0].hits, self.teams[1].hits],
            th: [self.teams[0].throws, self.teams[1].throws],
            ix: [self.teams[0].idx as u8, self.teams[1].idx as u8],
            pl,
            rs: q(self.referee.anim.smoke_t),
            ba: [q(self.ball.x), q(self.ball.y), q(self.ball.z), q(self.ball_vel.x), q(self.ball_vel.y), q(self.ball_vel.z)],
            bh: self.holder.map_or(-1, |(t, i)| (t * 3 + i) as i8),
            bf: self.ball_free,
            bc: self.ball_curve,
            bo: [q(self.theta), self.tip_dir.x, self.tip_dir.z],
            gz: [q(self.gaze_col[0]), q(self.gaze_col[1]), q(self.gaze_col[2]), q(self.gaze_op)],
            dc,
            rc,
            kn: self.knocked.iter().map(|((t, i, k), d)| [*t as f32, *i as f32, *k as f32, d[0], d[1]]).collect(),
            sn,
            rp: self.run_phase_active(),
            rr: self.runners().map_or([-1; 2], |(_, a, b)| [a as i8, b.map_or(-1, |b| b as i8)]),
            status: self.status_text_for(None),
            pz: -1.0,
            pw: 0,
            al: -1.0,
            rb: self.ref_bottle.map_or(-1, |(t, i)| (t * 3 + i) as i8),
            rh: self.ref_hold,
            tb: self.thrown_by.map_or(-1, |(t, i)| (t * 3 + i) as i8),
            dg: self.digest(),
            ko: self.kickoff,
            ev: log.ev.clone(),
            sx: log.sx.clone(),
        }
    }

    /// A fingerprint of what decides the match. The server compares a screen's fingerprint for a
    /// snapshot with its own, which catches a screen that isn't showing the real match.
    pub fn digest(&self) -> u32 {
        let mut h: u32 = 0x811c_9dc5;
        let mut add = |v: i32| {
            for b in v.to_le_bytes() {
                h = (h ^ b as u32).wrapping_mul(0x0100_0193);
            }
        };
        add(st_code(self.state) as i32);
        add(self.turn as i32);
        add(self.hitter.map_or(-1, |x| x as i32));
        add(self.win.map_or(-1, |x| x as i32));
        add(self.holder.map_or(-1, |(t, i)| (t * 3 + i) as i32));
        for t in &self.teams {
            for i in 0..3 {
                add((t.beers[i] * 1000.0).round() as i32);
                add(t.out[i] as i32);
            }
            add(t.straf as i32);
            add(t.hits as i32);
            add(t.throws as i32);
            add(t.idx as i32);
        }
        h
    }

    /// Mirror: take a snapshot from the server. `ack` is the last of our inputs it includes; whatever
    /// we predicted beyond that stays on screen. Returns the new sounds; events are worded here.
    pub fn apply_snapshot(&mut self, s: &Snap, ack: u32) -> Vec<Sfx> {
        self.mirror = true;
        self.mode = Mode::Online;
        let prev = self.state;
        if s.q != self.pred.last_q.wrapping_add(1) && self.pred.last_q != 0 && s.q > self.pred.last_q {
            self.pred.skipped_snaps += s.q - self.pred.last_q - 1;
        }
        self.pred.last_q = s.q;
        self.pred.snap_age = 0.0;
        // our own predictions, kept through this snapshot if the server hasn't seen them yet
        let holding = ack < self.pred.hold_n;
        let padding = ack < self.pred.pad_n;
        let throwing = ack < self.pred.throw_n && self.pred.throw_age < 2.0;
        let kept_dc: [_; 2] = [self.teams[0].dc.clone(), self.teams[1].dc.clone()];
        let kept_last = [0, 1].map(|t| self.teams[t].rc.clone().map(|r| r.last));
        let (kept_ball, kept_target) = (self.ball, self.ball_target);
        let kept_curve = self.ball_curve;

        self.state = st_of(s.st);
        self.turn = s.tu as usize & 1;
        self.hitter = (s.hi >= 0).then_some(s.hi as usize & 1);
        self.win = (s.wi >= 0).then_some(s.wi as usize & 1);
        for t in 0..2 {
            for i in 0..3 {
                self.teams[t].beers[i] = s.be[t * 3 + i];
                self.teams[t].out[i] = s.ou[t * 3 + i];
            }
            self.teams[t].straf = s.sf[t];
            self.teams[t].hits = s.ht[t];
            self.teams[t].throws = s.th[t];
            self.teams[t].idx = s.ix[t] as usize % 3;
            for i in 0..3 {
                let k = t * 3 + i;
                let (Some(sd), Some(sr)) = (s.dc.get(k), s.rc.get(k)) else { continue };
                let mine = self.my_players[t][i];
                let d = &mut self.teams[t].dc[i];
                d.cough = sd[1];
                d.stop_show = sd[2];
                d.hold = sd[3] > 0.5;
                d.ht = sd[4];
                d.mul = sd[5];
                // the gauge on your own screen runs a round trip ahead of what the server reports
                let lead = if mine && d.hold { self.pred.rtt } else { 0.0 };
                d.p = sd[0] + lead * (0.35 + d.ht * 0.28) * d.mul;
                let r = &mut self.teams[t].rc[i];
                r.last = match sr[0] as u8 {
                    1 => Some(Foot::L),
                    2 => Some(Foot::R),
                    _ => None,
                };
                r.lock = sr[1];
                self.teams[t].early[i] = sr[2];
            }
            self.teams[t].drinking = self.hitter == Some(t) && self.state == State::Run;
        }
        let dt_snap = 1.0 / SNAP_HZ;
        let unpack = |p: &mut crate::game::Person, v: &[f32; 8]| {
            let tg = vec3(v[0], 0.0, v[1]);
            let was = p.net_target.unwrap_or(tg);
            // keep moving at this pace until the next snapshot comes in
            p.net_vel = if tg.distance(was) > 1.5 { Vec3::ZERO } else { (tg - p.net_from) / dt_snap };
            p.net_from = tg;
            p.net_target = Some(tg);
            p.yaw = v[2];
            let a = &mut p.anim;
            a.mode = mode_of(v[3]);
            if (a.phase - v[4]).abs() > 1.0 {
                a.phase = v[4];
            }
            let f = v[5] as u8;
            a.sip = f & 1 != 0;
            a.hold = f & 2 != 0;
            a.point = f & 4 != 0;
            a.smoking = f & 8 != 0;
            a.reach = f & 16 != 0;
            if v[6] >= 0.0 && a.throw_t < 0.0 {
                a.throw_t = v[6];
            }
        };
        for (k, v) in s.pl.iter().enumerate().take(7) {
            if k < 6 {
                unpack(&mut self.teams[k / 3].players[k % 3], v);
                self.teams[k / 3].players[k % 3].anim.look = v[7];
            } else {
                unpack(&mut self.referee, v);
                self.net_look = v[7];
            }
        }
        for t in 0..2 {
            let drinking = self.teams[t].drinking;
            for i in 0..3 {
                let beer = self.teams[t].beers[i];
                let a = &mut self.teams[t].players[i].anim;
                a.carry = a.sip || (drinking && beer > 0.0);
            }
        }
        self.referee.anim.smoke_t = s.rs;
        // the ball on our screen is ahead of the server's while it is our own throw
        self.ball_target = Some((vec3(s.ba[0], s.ba[1], s.ba[2]), vec3(s.ba[3], s.ba[4], s.ba[5])));
        self.holder = (s.bh >= 0).then_some(((s.bh / 3) as usize & 1, (s.bh % 3) as usize));
        self.ball_free = s.bf;
        self.ball_curve = s.bc;
        self.net_theta = s.bo[0];
        if self.pred.bottle.is_none() {
            self.tip_dir = vec3(s.bo[1], 0.0, s.bo[2]);
        }
        self.gaze_col = [s.gz[0], s.gz[1], s.gz[2]];
        self.gaze_op = s.gz[3];
        self.knocked = s.kn.iter().map(|v| ((v[0] as usize & 1, v[1] as usize % 3, v[2] as usize % 4), [v[3], v[4]])).collect();
        self.net_sneak = s.sn;
        self.net_run = s.rp;
        self.net_ri = s.rr;
        self.net_status = s.status.clone();
        self.net_pause = (s.pz >= 0.0).then_some((s.pw, s.pz));
        self.net_aim_left = s.al;
        // the server's kick-off, a little late by the time it's here: this screen waits at least as long
        self.kickoff = s.ko;
        self.ref_bottle = (s.rb >= 0).then_some(((s.rb / 3) as usize & 1, (s.rb % 3) as usize));
        self.ref_hold = s.rh;
        self.thrown_by = (s.tb >= 0).then_some(((s.tb / 3) as usize & 1, (s.tb % 3) as usize));
        self.pred.digest = self.digest();
        // the ball on our screen is ahead of the server's while it is our own throw (the state has to be
        // the snapshot's for this: what the ball may run into)
        if s.bf && self.pred.lead > 0.0 {
            for _ in 0..(self.pred.lead / STEP).round() as u32 {
                self.mirror_step(STEP, false);
            }
        }

        // and now put back what we know better than this snapshot does
        if self.state == State::Aim && self.my_players[self.turn][self.teams[self.turn].idx] {
            self.holder = None; // the ball is in your hand on the screen, see `aim_ball`
        }
        if let Some(t) = self.my_team {
            for i in (0..3).filter(|&i| self.my_players[t][i]) {
                if holding {
                    let (d, k) = (&mut self.teams[t].dc[i], &kept_dc[t][i]);
                    d.hold = k.hold;
                    d.ht = k.ht;
                    d.p = k.p;
                }
                if padding {
                    self.teams[t].rc[i].last = kept_last[t][i];
                }
            }
        }
        if throwing && self.state == State::Aim {
            let t = self.turn;
            self.thrown_by = Some((t, self.teams[t].idx));
            self.teams[t].idx = (self.teams[t].idx + 1) % 3;
            self.teams[t].throws += 1;
            self.state = State::Flight;
            self.holder = None;
            self.ball_free = true;
            self.ball = kept_ball;
            self.ball_target = kept_target;
            self.ball_curve = kept_curve;
        }
        // (and still once the hit's been judged, while the ball rolls on)
        if !self.ball_free || matches!(self.state, State::Aim | State::CpuAim) {
            self.pred.lead = 0.0;
        }
        if matches!(self.state, State::Aim | State::CpuAim) && self.net_theta < 0.01 {
            self.pred.bottle = None;
        }
        // the ball goes on from where it is on screen; the jump to the server's fades out
        if let Some((bp, _)) = self.ball_target {
            let e = self.ball - bp;
            self.pred.ball_err = if self.ball_free && e.length() < 2.0 { e } else { Vec3::ZERO };
        }
        if self.state != State::Run {
            self.pred.skip_step = 0;
        }
        if prev != State::Flight && self.state == State::Flight {
            self.trail.clear();
        }
        // events and sounds we haven't had yet
        if let Some((first, _)) = s.ev.first() {
            if *first > self.pred.last_ev + 1 {
                self.pred.missed_ev += *first - self.pred.last_ev - 1;
            }
        }
        let evs: Vec<Ev> = s.ev.iter().filter(|(n, _)| *n > self.pred.last_ev).map(|(_, e)| *e).collect();
        let sxs: Vec<Sfx> = s.sx.iter().filter(|(n, _)| *n > self.pred.last_sx).map(|(_, e)| *e).collect();
        self.pred.last_ev = s.ev.last().map_or(self.pred.last_ev, |x| x.0.max(self.pred.last_ev));
        self.pred.last_sx = s.sx.last().map_or(self.pred.last_sx, |x| x.0.max(self.pred.last_sx));
        for e in evs {
            self.mirror_event(e);
        }
        let mut out = Vec::with_capacity(sxs.len());
        for x in sxs {
            match x {
                Sfx::Step if self.pred.skip_step > 0 => self.pred.skip_step -= 1,
                Sfx::Throw if self.pred.skip_throw > 0 => self.pred.skip_throw -= 1,
                Sfx::Bounce(_) if self.pred.skip_bounce > 0 => self.pred.skip_bounce -= 1,
                Sfx::Touch(_) if self.pred.skip_touch > 0 => self.pred.skip_touch -= 1,
                Sfx::Bottle(i) if (i - 0.3).abs() > 1e-4 && self.pred.skip_bottle > 0 => self.pred.skip_bottle -= 1,
                Sfx::CanHit => {
                    self.splash_at(self.ball, 14);
                    out.push(x);
                }
                _ => out.push(x),
            }
        }
        out
    }

    fn mirror_event(&mut self, e: Ev) {
        self.word(e);
        // the stats page and the little effects that only exist on a screen
        match e {
            Ev::Hit(team, ring, curve) => self.stat_ev.push(StatEv::Hit { team, ring, curve }),
            Ev::Stop => self.stat_ev.push(StatEv::Stop),
            Ev::Unseen(team, _) => self.stat_ev.push(StatEv::Unseen { team }),
            Ev::SneakOk(team) => self.stat_ev.push(StatEv::Sneak { team }),
            Ev::Straf(team, foul) => {
                self.stat_ev.push(StatEv::Straf { team });
                if foul == crate::game::Foul::Spill {
                    let p = (0..3).find(|k| self.teams[team].beers[*k] > 0.0).unwrap_or(0);
                    let hp = self.teams[team].players[p].hand();
                    self.splash_at(hp, 18);
                }
            }
            _ => {}
        }
    }

    /// Mirror: show our own throw right away. The server's snapshots take over once it has it.
    pub fn predict_throw(&mut self, spec: ThrowSpec, n: u32) {
        let t = self.turn;
        self.launch(t, spec);
        self.ball_target = Some((self.ball, self.ball_vel));
        self.pred.throw_n = n;
        self.pred.throw_age = 0.0;
        self.pred.skip_throw += 1;
        self.pred.lead = self.pred.rtt;
        self.pred.ball_err = Vec3::ZERO;
        (self.pred.skip_bounce, self.pred.skip_touch, self.pred.skip_bottle) = (0, 0, 0);
        self.phys_acc = 0.0;
    }

    /// Mirror: the ball flying on between snapshots, and a bottle it hit tipping, in the game's own steps.
    fn mirror_physics(&mut self, dt: f32, on: bool) {
        self.phys_acc = (self.phys_acc + dt).min(0.1);
        while self.phys_acc >= STEP {
            self.phys_acc -= STEP;
            if self.ball_free && (on || self.pred.snap_age < 0.5) {
                self.mirror_step(STEP, self.pred.lead > 0.0);
            }
            if let Some((_, _, own)) = self.pred.bottle {
                let (mut th, mut om, mut fa) = (self.theta, self.omega, self.bottle_falling);
                if let Some(o) = Self::bottle_motion(&mut th, &mut om, &mut fa, STEP, self.grav) {
                    if own {
                        self.pred.skip_bottle += 1;
                        self.sfx.push(Sfx::Bottle(o / 8.0));
                    }
                }
                (self.theta, self.omega, self.bottle_falling) = (th, om, fa);
            }
        }
    }

    /// Mirror: one step of the ball it's flying towards, with the game's own physics, and what it runs
    /// into (the bottle, a can, a wall) without judging anything: the server does. `own`: our own throw,
    /// ahead of the server, so its sounds play now (and the server's for it are skipped).
    fn mirror_step(&mut self, h: f32, own: bool) {
        let Some((mut p, mut v)) = self.ball_target else { return };
        let mut curve = self.ball_curve;
        let mut sfx = Vec::new();
        if let Some(imp) = Self::ball_motion(&mut p, &mut v, &mut curve, h, self.grav) {
            sfx.push(Sfx::Bounce(imp / 4.0));
        }
        // the server's bottle still stands
        if self.state == State::Flight && self.net_theta < 0.01 {
            if let Some((omega, tip, hard)) = Self::bottle_touch(&mut p, &mut v, &mut curve) {
                if self.pred.bottle.is_none() {
                    (self.omega, self.theta, self.tip_dir, self.bottle_falling) = (omega, 0.0, tip, true);
                    self.pred.bottle = Some((0.0, self.pred.lead + 0.3, own));
                    sfx.push(Sfx::Touch(hard / 4.0));
                }
            }
        }
        let _ = self.can_touch(p, &mut v);
        if let Some(w) = Self::wall_bounce(&mut p, &mut v, &mut curve, self.bounds) {
            sfx.push(Sfx::Bounce(w / 3.0));
        }
        self.ball_target = Some((p, v));
        self.ball_curve = curve;
        if own {
            for x in sfx {
                match x {
                    Sfx::Bounce(_) => self.pred.skip_bounce += 1,
                    _ => self.pred.skip_touch += 1,
                }
                self.sfx.push(x);
            }
        }
    }

    /// Mirror: start showing a new match. Inputs keep counting up: the server's seat remembers the
    /// last one it took (`a`) across matches, and turns down any number it has already seen.
    pub fn mirror_begin(&mut self, m: u32) {
        self.reset_game();
        self.mirror = true;
        self.mode = Mode::Online;
        let (rtt, sent_n) = (self.pred.rtt, self.pred.sent_n);
        self.pred = Pred { match_id: m, rtt, sent_n, ..Pred::default() };
        self.stat_ev.clear();
    }

    /// Mirror: move things smoothly toward the last snapshot.
    pub fn mirror_tick(&mut self, dt: f32, ref_mouth: Vec3, ref_tip: Vec3) {
        self.clock += dt;
        self.kickoff = (self.kickoff - dt).max(0.0);
        self.game_time += dt;
        self.pred.snap_age += dt;
        self.pred.throw_age += dt;
        let k = 1.0 - (-14.0 * dt).exp();
        // carry on for a moment if a snapshot is late, but don't run off when the server is gone
        let on = self.pred.snap_age < 0.2 && self.net_pause.is_none();
        let ease = |p: &mut crate::game::Person| {
            if let Some(tg) = p.net_target.as_mut() {
                if on {
                    *tg += p.net_vel * dt;
                }
                let tg = *tg;
                if p.pos.distance(tg) > 3.0 {
                    p.pos = tg;
                } else {
                    p.pos = p.pos.lerp(tg, k);
                }
            }
        };
        for t in 0..2 {
            for i in 0..3 {
                ease(&mut self.teams[t].players[i]);
            }
        }
        ease(&mut self.referee);
        self.mirror_physics(dt, on);
        // the bottle: tipping on its own once the ball on this screen has hit it (in `mirror_physics`),
        // kept as it lands until the server's is somewhere else (stood back up, or never hit after all)
        if let Some((age, wait, _)) = self.pred.bottle.as_mut() {
            *age += dt;
            let (age, wait) = (*age, *wait);
            let wrong = self.bottle_falling && self.net_theta < 0.01;
            let moved = !self.bottle_falling && (self.net_theta - self.theta).abs() > 0.3;
            if age > wait && (wrong || moved) {
                self.pred.bottle = None;
                self.bottle_falling = false;
            }
        } else {
            self.theta += (self.net_theta - self.theta) * (1.0 - (-30.0 * dt).exp());
        }
        self.referee.anim.look += (self.net_look - self.referee.anim.look) * (1.0 - (-18.0 * dt).exp());
        self.pred.ball_err *= (-12.0 * dt).exp();
        if let Some((tgt, vel)) = self.ball_target {
            self.ball_vel = vel;
            let was = self.ball;
            self.ball = tgt + self.pred.ball_err;
            if self.ball_free {
                let d = self.ball - was;
                let sp = (d.x * d.x + d.z * d.z).sqrt();
                if sp > 1e-4 {
                    let ax = vec3(d.z, 0.0, -d.x).normalize();
                    self.ball_rot = glam::Quat::from_axis_angle(ax, sp / BR * Game::spin_look(self.ball.y)) * self.ball_rot;
                }
                self.spin_seen(vel, dt);
            }
        }
        if let Some((t, i)) = self.holder {
            if !self.ball_free {
                self.ball = self.teams[t].players[i].hand();
            }
        } else if self.kickoff > 0.0 {
            self.ball_to_thrower();
        }
        if self.state == State::Flight && self.trail.last().map_or(true, |p| p.distance(self.ball) > 0.12) {
            self.trail.push(self.ball);
            if self.trail.len() > 40 {
                self.trail.remove(0);
            }
        }
        for t in 0..2 {
            let can = self.state == State::Run && self.hitter == Some(t);
            for d in self.teams[t].dc.iter_mut() {
                if d.cough > 0.0 {
                    d.cough -= dt;
                    d.p = (d.p - dt * 0.5).max(0.0);
                } else if d.hold && can {
                    d.ht += dt;
                    d.p = (d.p + dt * (0.35 + d.ht * 0.28) * d.mul.max(0.8)).min(1.0);
                } else {
                    d.p = (d.p - dt * 0.9).max(0.0);
                }
                if d.stop_show > 0.0 {
                    d.stop_show -= dt;
                }
            }
            for rc in self.teams[t].rc.iter_mut() {
                for d in rc.down.iter_mut() {
                    *d -= dt;
                }
                if rc.msg_t > 0.0 {
                    rc.msg_t -= dt;
                }
                if rc.lock > 0.0 {
                    rc.lock -= dt;
                }
            }
        }
        self.mirror_anim(dt, ref_mouth, ref_tip);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_and_pictures() {
        use super::*;
        for b in [&b""[..], b"f", b"fo", b"foo", b"foob", b"fooba", b"foobar"] {
            assert_eq!(b64_decode(&b64_encode(b)).as_deref(), Some(b));
        }
        assert_eq!(b64_encode(b"foobar"), "Zm9vYmFy");
        // a 96x96 PNG's header passes, a bigger one or not a PNG doesn't
        let head = |w: u32, h: u32| {
            let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
            b.extend(w.to_be_bytes());
            b.extend(h.to_be_bytes());
            b.extend([8, 6, 0, 0, 0]);
            b64_encode(&b)
        };
        assert!(pic_ok(&head(96, 96)));
        assert!(!pic_ok(&head(97, 96)));
        assert!(!pic_ok(&b64_encode(b"GIF89a, not a png at all")));
        assert!(!pic_ok("not base64!"));
    }
    /// A tournament: the people's teams meet in the final at the earliest, every round halves the field, and
    /// there's one champion at the end, whoever wins what.
    #[test]
    fn tourney_spreads_the_people() {
        let names: Vec<String> = (0..8).map(|k| format!("T{k}")).collect();
        let t = super::Tourney::new(16, &names, 7);
        // 8 teams of people in 16: never two of them in the same first-round match
        for p in t.alive.chunks(2) {
            assert!(!(p[0] < 8 && p[1] < 8), "{:?}", t.alive);
        }
    }
    #[test]
    fn tourney_runs_to_a_champion() {
        for size in TOURNEY_SIZES {
            for seed in 1..20u64 {
                let mut t = super::Tourney::new(size, &["A".into(), "B".into()], seed);
                assert_eq!(t.names.len(), size as usize);
                let mut sorted = t.alive.clone();
                sorted.sort();
                assert_eq!(sorted, (0..size).collect::<Vec<_>>(), "everyone once in the bracket");
                let (a, b) = (t.alive.iter().position(|e| *e == 0).unwrap(), t.alive.iter().position(|e| *e == 1).unwrap());
                assert!((a < size as usize / 2) != (b < size as usize / 2), "the two halves of the bracket");
                let mut n = 0;
                while t.champion.is_none() {
                    let (x, y) = t.pending()[0];
                    t.record(x, y, if (seed + n) % 3 == 0 { y } else { x });
                    n += 1;
                    assert!(n < 64);
                }
                assert_eq!(n, size as u64 - 1, "a knock-out has one match fewer than teams");
                let tree = t.tree();
                assert_eq!(tree.len() as u8, t.rounds(), "every round in the tree");
                assert_eq!(tree.last().unwrap()[0].2, t.champion, "the final's winner is the champion");
                assert_eq!(t.round + 1, t.rounds());
            }
        }
    }
    use super::*;
    use crate::game::{Foul, ThrowSpec};

    #[test]
    fn invite_links() {
        assert_eq!(join_code(&format!("{JOIN_URL}AB12")).as_deref(), Some("AB12"));
        assert_eq!(join_code("https://game.flunkcie.nl/join/ab12/").as_deref(), Some("AB12"));
        assert_eq!(join_code("ab12").as_deref(), Some("AB12"));
        assert_eq!(join_code("https://game.flunkcie.nl/join/"), None);
        assert_eq!(join_code("AB12<script>"), None);
    }

    fn two() -> Vec<Member> {
        vec![Member { id: 1, name: "A".into(), team: 0, look: [0; 7], wear: [0; 8], beer: 0, ball: 0, squad: 0, away: false }, Member { id: 2, name: "B".into(), team: 1, look: [0; 7], wear: [0; 8], beer: 0, ball: 0, squad: 0, away: false }]
    }
    fn server() -> (Game, EvLog) {
        let mut g = Game::new(11);
        g.start_match(Mode::Online, 1);
        set_sides(&mut g, &two(), None);
        g.restart_online();
        (g, EvLog::default())
    }
    fn screen(me: u32) -> Game {
        let mut g = Game::new(1);
        g.mirror_begin(1);
        set_sides(&mut g, &two(), Some(me));
        g
    }
    fn perfect(g: &Game) -> ThrowSpec {
        let o = g.teams[0].players[0].hand();
        ThrowSpec { origin: o, yaw: (-o.x).atan2(-o.z), dist: (o.x * o.x + o.z * o.z).sqrt() - 0.3, curve: 0.0, ring: 2 }
    }
    fn wire(s: &Snap) -> Snap {
        serde_json::from_str(&serde_json::to_string(s).unwrap()).unwrap()
    }

    #[test]
    fn digest_survives_the_wire() {
        let (mut srv, log) = server();
        let mut m = screen(2);
        for q in 1..600 {
            srv.tick(1.0 / 60.0, Vec3::ZERO, Vec3::ZERO);
            if q == 30 {
                srv.launch(0, perfect(&srv));
            }
            if q % 3 == 0 {
                let s = wire(&srv.snapshot(1, q, &log));
                m.apply_snapshot(&s, 0);
                assert_eq!(m.pred.digest, s.dg, "snapshot {q}");
            }
        }
    }
    #[test]
    fn own_throw_is_shown_at_once_and_stale_snapshots_dont_undo_it() {
        let (mut srv, log) = server();
        let mut m = screen(1);
        m.apply_snapshot(&wire(&srv.snapshot(1, 1, &log)), 0);
        assert!(m.local_aiming());
        assert_eq!(m.holder, None, "the ball is in your hand");
        let spec = perfect(&m);
        m.predict_throw(ThrowSpec { origin: spec.origin, yaw: spec.yaw, dist: spec.dist, curve: 0.0, ring: 2 }, 1);
        assert_eq!(m.state, State::Flight);
        assert!(!m.local_aiming(), "no second throw");
        for _ in 0..6 {
            m.mirror_tick(1.0 / 60.0, Vec3::ZERO, Vec3::ZERO);
        }
        let flown = m.ball;
        // a snapshot from before the server got the throw
        srv.tick(1.0 / 60.0, Vec3::ZERO, Vec3::ZERO);
        m.apply_snapshot(&wire(&srv.snapshot(1, 2, &log)), 0);
        assert_eq!(m.state, State::Flight);
        assert_eq!(m.teams[0].throws, 1);
        assert!(!m.local_aiming());
        assert_eq!(m.ball, flown, "the ball doesn't jump back");
        // the server has it now
        srv.launch(0, perfect(&srv));
        m.apply_snapshot(&wire(&srv.snapshot(1, 3, &log)), 1);
        assert_eq!(m.state, State::Flight);
        assert_eq!(m.teams[0].throws, 1);
        // a throw the server never confirms is given up on
        let mut m2 = screen(1);
        let (srv2, log2) = server();
        m2.apply_snapshot(&wire(&srv2.snapshot(1, 1, &log2)), 0);
        m2.predict_throw(perfect(&m2), 1);
        for _ in 0..130 {
            m2.mirror_tick(1.0 / 60.0, Vec3::ZERO, Vec3::ZERO);
        }
        m2.apply_snapshot(&wire(&srv2.snapshot(1, 2, &log2)), 0);
        assert_eq!(m2.state, State::Aim);
    }
    #[test]
    fn hold_prediction_waits_for_the_ack() {
        let (mut srv, log) = server();
        srv.launch(0, perfect(&srv));
        for _ in 0..200 {
            srv.tick(1.0 / 60.0, Vec3::ZERO, Vec3::ZERO);
        }
        assert_eq!(srv.state, State::Run);
        let mut m = screen(1);
        m.teams[0].dc[0].hold = true;
        m.pred.hold_n = 5;
        m.apply_snapshot(&wire(&srv.snapshot(1, 1, &log)), 4);
        assert!(m.teams[0].dc[0].hold, "the server hasn't got the press yet");
        m.apply_snapshot(&wire(&srv.snapshot(1, 2, &log)), 5);
        assert!(!m.teams[0].dc[0].hold, "now the server decides");
    }
    #[test]
    fn events_are_delivered_once_and_gaps_are_noticed() {
        let (srv, mut log) = server();
        let mut m = screen(2);
        log.push_ev(Ev::Straf(1, Foul::False), 0.0);
        m.apply_snapshot(&wire(&srv.snapshot(1, 1, &log)), 0);
        let n = m.stat_ev.len();
        assert_eq!(n, 1);
        m.apply_snapshot(&wire(&srv.snapshot(1, 2, &log)), 0);
        assert_eq!(m.stat_ev.len(), n, "not twice");
        // later events, the ones between were pruned before this screen got them
        log.push_ev(Ev::Stop, 1.0);
        log.push_ev(Ev::Stop, 9.0);
        log.prune(9.0);
        m.apply_snapshot(&wire(&srv.snapshot(1, 9, &log)), 0);
        assert_eq!(m.pred.missed_ev, 1);
        assert_eq!(m.pred.skipped_snaps, 6);
    }
    #[test]
    fn nobody_waits_for_a_thrower_who_is_gone() {
        let (mut srv, _) = server();
        assert_eq!(srv.state, State::Aim);
        let mut ms = two();
        ms[0].away = true;
        set_sides(&mut srv, &ms, None);
        srv.sides_changed();
        assert_eq!(srv.state, State::CpuAim);
        for _ in 0..240 {
            srv.tick(1.0 / 60.0, Vec3::ZERO, Vec3::ZERO);
        }
        assert_ne!(srv.state, State::CpuAim, "the computer threw");
    }
    #[test]
    fn stop_grace_forgives_a_slow_connection() {
        let run = |grace: f32| {
            let (mut g, _) = server();
            g.stop_grace = [grace; 2];
            g.launch(0, perfect(&g));
            for _ in 0..200 {
                g.tick(1.0 / 60.0, Vec3::ZERO, Vec3::ZERO);
            }
            g.drink_press(0, crate::game::ALL);
            let mut t = 0;
            while g.state == State::Run && t < 30000 {
                g.tick(1.0 / 60.0, Vec3::ZERO, Vec3::ZERO);
                for d in g.teams[0].dc.iter_mut() {
                    d.p = 0.0; // never choke, keep holding
                }
                g.teams[0].beers = [1.0; 3];
                t += 1;
            }
            g.teams[0].dc[0].stop_watch
        };
        assert!(run(0.4) > run(0.0) + 0.3);
    }

    #[test]
    fn a_new_match_keeps_counting_inputs() {
        // the server's seat remembers the last input it took across matches: starting again from 1
        // would have every throw, sip and step of the next match turned down as old news
        let mut m = screen(1);
        m.pred.sent_n = 57;
        m.pred.throw_n = 50;
        m.mirror_begin(2);
        assert_eq!(m.pred.sent_n, 57);
        assert_eq!((m.pred.throw_n, m.pred.match_id), (0, 2));
    }
    #[test]
    fn the_thrower_is_known_while_the_ball_flies() {
        // two people on a team: once thrown, `idx` is already the next one's, a teammate's
        let ms = crowd();
        let mut g = Game::new(5);
        g.start_match(Mode::Online, 1);
        set_sides(&mut g, &ms, None);
        g.restart_online();
        let o = g.teams[0].players[0].hand();
        g.launch(0, ThrowSpec { origin: o, yaw: (-o.x).atan2(-o.z), dist: 3.0, curve: 0.0, ring: 0 });
        assert_eq!((g.thrown_by, g.teams[0].idx), (Some((0, 0)), 1));
        let mut m = Game::new(1);
        m.mirror_begin(1);
        set_sides(&mut m, &ms, Some(1));
        m.apply_snapshot(&wire(&g.snapshot(1, 1, &EvLog::default())), 0);
        assert_eq!(m.thrown_by, Some((0, 0)));
        // and on the thrower's own screen, before the server has the throw
        let (srv, log) = server();
        let mut p = screen(1);
        p.apply_snapshot(&wire(&srv.snapshot(1, 1, &log)), 0);
        p.predict_throw(perfect(&p), 1);
        p.apply_snapshot(&wire(&srv.snapshot(1, 2, &log)), 0);
        assert_eq!(p.thrown_by, Some((0, 0)));
    }
    /// The thrower's own screen, online with a round trip of `rtt`, against the same throw offline:
    /// the furthest the ball is apart, and the bottle's angle, over the throw's first 2.5 s.
    fn online_vs_offline(rtt: f32, aim: impl Fn(ThrowSpec) -> ThrowSpec) -> (f32, f32) {
        let (mut srv, log) = server();
        let (mut off, _) = server();
        let mut m = screen(1);
        m.pred.rtt = rtt;
        m.apply_snapshot(&wire(&srv.snapshot(1, 1, &log)), 0);
        let spec = aim(perfect(&srv));
        let dt = 1.0 / 60.0;
        let delay = (rtt / 2.0 / dt).round() as usize;
        off.launch(0, spec);
        m.predict_throw(spec, 1);
        // what's on its way to the screen: (frame it arrives, snapshot, ack)
        let mut wire_q: Vec<(usize, Snap, u32)> = Vec::new();
        let (mut ball, mut theta) = (0.0f32, 0.0f32);
        let mut q = 1;
        for f in 0..150 {
            if f == delay {
                srv.launch(0, spec);
            }
            srv.tick(dt, Vec3::ZERO, Vec3::ZERO);
            off.tick(dt, Vec3::ZERO, Vec3::ZERO);
            if f % 3 == 0 {
                q += 1;
                // made at the end of frame f, there `delay` frames later: at the start of frame f + delay + 1
                wire_q.push((f + delay + 1, wire(&srv.snapshot(1, q, &log)), if f >= delay { 1 } else { 0 }));
            }
            while wire_q.first().map_or(false, |w| w.0 <= f) {
                let (_, s, a) = wire_q.remove(0);
                m.apply_snapshot(&s, a);
            }
            m.tick(dt, Vec3::ZERO, Vec3::ZERO);
            ball = ball.max(m.ball.distance(off.ball));
            theta = theta.max((m.theta - off.theta).abs());
        }
        (ball, theta)
    }
    #[test]
    fn a_throw_online_looks_like_one_offline() {
        // round trips of 2, 6 and 12 frames: the screen knows its own, so its ball and bottle are where
        // they'd be offline, give or take a few millimetres
        for rtt in [2.0 / 60.0, 0.1, 0.2] {
            for (what, aim) in [
                ("hit", Box::new(|s| s) as Box<dyn Fn(ThrowSpec) -> ThrowSpec>),
                ("miss", Box::new(|s: ThrowSpec| ThrowSpec { yaw: s.yaw + 0.12, ..s })),
                ("long", Box::new(|s: ThrowSpec| ThrowSpec { dist: s.dist + 3.0, ..s })),
                ("curve", Box::new(|s: ThrowSpec| ThrowSpec { yaw: s.yaw - 0.2, curve: 1.0, ..s })),
            ] {
                let (ball, theta) = online_vs_offline(rtt, aim);
                assert!(ball < 0.01 && theta < 0.01, "{what} at {:.0} ms: the ball {ball:.3} m off, the bottle {theta:.3}", rtt * 1000.0);
            }
        }
    }
    #[test]
    fn http_address_of_the_server() {
        assert_eq!(http_url("wss://flunkiebal.flunkcie.nl"), "https://flunkiebal.flunkcie.nl");
        assert_eq!(http_url("ws://127.0.0.1:8787/"), "http://127.0.0.1:8787");
    }

    fn crowd() -> Vec<Member> {
        // three on the first team, two on the second
        let m = |id: u32, team: u8| Member { id, name: format!("P{id}"), team, look: [0; 7], wear: [0; 8], beer: 0, ball: 0, squad: 0, away: false };
        vec![m(1, 0), m(2, 0), m(3, 0), m(4, 1), m(5, 1)]
    }
    fn hit_by(g: &mut Game, t: usize) {
        g.state = State::Aim;
        g.turn = t;
        let o = g.teams[t].players[g.teams[t].idx].hand();
        g.launch(t, ThrowSpec { origin: o, yaw: (-o.x).atan2(-o.z), dist: (o.x * o.x + o.z * o.z).sqrt() - 0.3, curve: 0.0, ring: 0 });
        for _ in 0..400 {
            g.tick(1.0 / 60.0, Vec3::ZERO, Vec3::ZERO);
            if g.state == State::Run {
                return;
            }
        }
        panic!("no hit");
    }
    #[test]
    fn everyone_drinks_their_own_beer() {
        let ms = crowd();
        let mut g = Game::new(5);
        g.start_match(Mode::Online, 1);
        set_sides(&mut g, &ms, None);
        g.restart_online();
        hit_by(&mut g, 0);
        assert_eq!(owned(&ms, 0, 2), [false, true, false]);
        g.drink_press(0, owned(&ms, 0, 2));
        for _ in 0..30 {
            g.tick(1.0 / 60.0, Vec3::ZERO, Vec3::ZERO);
        }
        let b = g.teams[0].beers;
        assert!(b[1] < 1.0, "the one holding drinks");
        assert_eq!((b[0], b[2]), (1.0, 1.0), "the others don't: {b:?}");
        assert!(g.teams[0].dc[1].hold && !g.teams[0].dc[0].hold);
        // a screen shows its own gauge, not a teammate's
        let mut m = Game::new(1);
        m.mirror_begin(1);
        set_sides(&mut m, &ms, Some(1));
        m.apply_snapshot(&wire(&g.snapshot(1, 1, &EvLog::default())), 0);
        assert!(m.teams[0].dc[1].hold && !m.teams[0].dc[0].hold);
        assert_eq!(m.teams[0].lead(m.my_players[0]), Some(0));
    }
    #[test]
    fn everyone_runs_their_own_runner() {
        let ms = crowd();
        let mut g = Game::new(5);
        g.start_match(Mode::Online, 1);
        set_sides(&mut g, &ms, None);
        g.restart_online();
        hit_by(&mut g, 0);
        let (rt, a, b) = g.runners().unwrap();
        assert_eq!(rt, 1);
        let b = b.unwrap();
        // two people on that team: one runner each
        let (wa, wb) = (owner_of(&ms, 1, a).unwrap().id, owner_of(&ms, 1, b).unwrap().id);
        assert_ne!(wa, wb);
        let (b0, b20) = { let r = g.run.as_ref().unwrap(); (r.boost, r.boost2) };
        g.pad_press(1, owned(&ms, 1, wa), Foot::L);
        let r = g.run.as_ref().unwrap();
        assert!(r.boost > b0 && r.boost2 <= b20, "only their own runner speeds up");
        // the mirror knows who runs, so only those two get pads
        let mut m = Game::new(1);
        m.mirror_begin(1);
        set_sides(&mut m, &ms, Some(wb));
        m.apply_snapshot(&wire(&g.snapshot(1, 1, &EvLog::default())), 0);
        assert_eq!(m.running_of(1, m.my_players[1]), (false, true));
    }
    #[test]
    fn knocking_over_a_beer_is_its_owners_strafbier() {
        let (mut g, _) = server();
        g.turn = 0;
        g.state = State::Flight;
        g.holder = None;
        g.ball_free = true;
        let cp = g.teams[1].can_pos(1, 0);
        g.ball = vec3(cp[0], BR, cp[1] + 0.4);
        g.ball_vel = vec3(0.0, 0.0, -3.0);
        for _ in 0..60 {
            g.tick(1.0 / 60.0, Vec3::ZERO, Vec3::ZERO);
        }
        assert_eq!(g.knocked.len(), 1, "the ball rolled into their beer");
        assert_eq!((g.teams[0].straf, g.teams[1].straf), (0, 1));
    }
}
