//! What can be heard: every sound in the game, and how it's rendered (`sfx`, `amb`).

use super::dsp::{Clip, Rng};
use super::{amb, sfx};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Cue {
    // ball, bottle, beers
    Throw,
    BounceGrass,
    BounceHard,
    BounceWood,
    BallBottle,
    BottleGrass,
    BottleHard,
    BottleSet,
    CanKnock,
    // the referee
    WhistleTwo,
    WhistleLong,
    WhistleFoul,
    // people
    Gulp,
    Cough,
    StepGrass,
    StepHard,
    StepWood,
    Cheer,
    Aww,
    Ooh,
    Clap,
    Claps,
    Crowd,
    Lighter,
    CanOpen,
    Slap,
    // little tunes
    HitSting,
    MissSting,
    WinSting,
    LoseSting,
    Spin,
    // the menus
    Tap,
    TapBig,
    Tick,
    Back,
    ToggleOn,
    ToggleOff,
    SwishUp,
    SwishDown,
    Chime,
    Pop,
    LevelUp,
    Denied,
    // now and then, round about
    Sparrow,
    Blackbird,
    Tit,
    Pigeon,
    BikeBell,
    Gull,
    CarPass,
    Train,
    Clink,
    Cutlery,
    Creak,
    Whoo,
    // always there (loops)
    Leaves,
    City,
    Wind,
    Room,
    Fridge,
    Vent,
    Traffic,
    Crickets,
    Babble,
    Music,
}
use Cue::*;

pub const ALL: [Cue; 65] = [
    Throw, BounceGrass, BounceHard, BounceWood, BallBottle, BottleGrass, BottleHard, BottleSet, CanKnock, WhistleTwo, WhistleLong, WhistleFoul, Gulp, Cough, StepGrass, StepHard, StepWood, Cheer, Aww, Ooh, Clap, Claps, Crowd, Lighter, CanOpen, Slap, HitSting, MissSting, WinSting, LoseSting, Spin, Tap, TapBig, Tick, Back, ToggleOn, ToggleOff, SwishUp, SwishDown, Chime, Pop, LevelUp, Denied, Sparrow, Blackbird, Tit, Pigeon, BikeBell, Gull, CarPass, Train, Clink, Cutlery, Creak, Whoo, Leaves, City, Wind, Room, Fridge, Vent, Traffic, Crickets, Babble, Music,
];
pub const MAX_VARS: usize = 8;

impl Cue {
    /// How many takes of it there are: played in turn at random, never the same twice running.
    pub fn vars(self) -> u32 {
        match self {
            StepGrass | StepHard | StepWood | Clap => 8,
            Gulp | Tap | Tick => 6,
            BounceGrass | BounceHard | BounceWood | BallBottle | Throw | Sparrow | Blackbird | Clink => 4,
            BottleGrass | BottleHard | CanKnock | Cough | Cheer | Aww | Ooh | Tit | Cutlery | Whoo | Creak => 3,
            HitSting | Pigeon | BikeBell | Gull | CarPass | Slap | BottleSet => 2,
            _ => 1,
        }
    }
    /// Plays round and round.
    pub fn is_loop(self) -> bool {
        matches!(self, Leaves | City | Wind | Room | Fridge | Vent | Traffic | Crickets | Babble | Music)
    }
    pub fn is_ui(self) -> bool {
        matches!(self, Tap | TapBig | Tick | Back | ToggleOn | ToggleOff | SwishUp | SwishDown | Chime | Pop | LevelUp | Denied)
    }
    /// Rendered in several goes (a few ms each), so no single frame waits long for it.
    pub fn steps(self) -> u32 {
        match self {
            Crowd => 16,
            Babble => 10,
            _ => 1,
        }
    }
}

/// One sound being rendered, step by step.
pub struct Job {
    pub cue: Cue,
    pub var: u32,
    step: u32,
    clip: Clip,
}
impl Job {
    pub fn new(cue: Cue, var: u32) -> Job {
        Job { cue, var, step: 0, clip: Clip::default() }
    }
    /// Do the next part; the clip once it's done.
    pub fn step(&mut self) -> Option<Clip> {
        let r = &mut Rng::new(self.cue as u32 * 7919 + self.var * 104729 + self.step * 31);
        let (cue, var, k) = (self.cue, self.var, self.step);
        let c = &mut self.clip;
        let v = var as usize;
        match cue {
            Crowd => sfx::crowd(c, r, k),
            Babble => amb::babble(c, r, k),
            _ => {
                *c = match cue {
                    Throw => sfx::throw(r),
                    BounceGrass => sfx::bounce(r, 0),
                    BounceHard => sfx::bounce(r, 1),
                    BounceWood => sfx::bounce(r, 2),
                    BallBottle => sfx::ball_bottle(r),
                    BottleGrass => sfx::bottle_fall(r, false),
                    BottleHard => sfx::bottle_fall(r, true),
                    BottleSet => sfx::bottle_set(r),
                    CanKnock => sfx::can_knock(r),
                    WhistleTwo => sfx::whistle(r, &[(0.0, 0.16), (0.25, 0.5)], 1.0),
                    WhistleLong => sfx::whistle(r, &[(0.0, 0.95)], 0.9),
                    WhistleFoul => sfx::whistle(r, &[(0.0, 0.11), (0.17, 0.28), (0.36, 1.15)], 1.3),
                    Gulp => sfx::gulp(r),
                    Cough => sfx::cough(r, v),
                    StepGrass => sfx::step(r, 0),
                    StepHard => sfx::step(r, 1),
                    StepWood => sfx::step(r, 2),
                    Cheer => sfx::shout(r, 0),
                    Aww => sfx::shout(r, 1),
                    Ooh => sfx::shout(r, 2),
                    Whoo => sfx::shout(r, 3),
                    Clap => sfx::clap(r),
                    Claps => sfx::claps(r),
                    Lighter => sfx::lighter(r),
                    CanOpen => sfx::can_open(r),
                    Slap => sfx::slap(r),
                    HitSting => sfx::hit_sting(r, v),
                    MissSting => sfx::miss_sting(r),
                    WinSting => sfx::win_sting(r),
                    LoseSting => sfx::lose_sting(r),
                    Spin => sfx::spin(r),
                    Tap => sfx::tap(r, 1.0),
                    TapBig => sfx::tap_big(r),
                    Tick => sfx::tick(r),
                    Back => sfx::tap(r, 0.68),
                    ToggleOn => sfx::toggle(r, true),
                    ToggleOff => sfx::toggle(r, false),
                    SwishUp => sfx::swish(r, true),
                    SwishDown => sfx::swish(r, false),
                    Chime => sfx::chime(r),
                    Pop => sfx::pop(r),
                    LevelUp => sfx::level_up(r),
                    Denied => sfx::denied(r),
                    Sparrow => amb::sparrow(r),
                    Blackbird => amb::blackbird(r),
                    Tit => amb::tit(r),
                    Pigeon => amb::pigeon(r),
                    BikeBell => amb::bike_bell(r),
                    Gull => amb::gull(r),
                    CarPass => amb::car_pass(r, v),
                    Train => amb::train(r),
                    Clink => amb::clink(r),
                    Cutlery => amb::cutlery(r),
                    Creak => amb::creak(r),
                    Leaves => amb::leaves(r),
                    City => amb::city(r),
                    Wind => amb::wind(r),
                    Room => amb::room(r),
                    Fridge => amb::fridge(r),
                    Vent => amb::vent(r),
                    Traffic => amb::traffic(r),
                    Crickets => amb::crickets(r),
                    Music => amb::music(r),
                    Crowd | Babble => unreachable!(),
                };
            }
        }
        self.step += 1;
        (self.step >= cue.steps()).then(|| std::mem::take(&mut self.clip))
    }
}

// ---------- the bank as shipped ----------

/// Every take, rendered ahead of time (`tools/sounds.sh`) into one stereo MP3 that the game
/// decodes at startup (the browser off the main thread, natively on the sound thread), so no
/// device spends seconds synthesising. `sounds.txt` says where each take is in it.
pub const MP3: &[u8] = include_bytes!("../../assets/sounds.mp3");
pub const INDEX: &str = include_str!("../../assets/sounds.txt");
/// A click at this sample of the stream, to find its start by whatever delay the decoder adds.
const MARK: usize = 4410;
/// Around each take: silence, or for a loop its own other end, so the codec sees it go round.
const PAD: usize = 2048;

pub struct Entry {
    pub cue: Cue,
    pub var: u32,
    pub start: usize,
    pub len: usize,
    pub stereo: bool,
    pub hash: u64,
}

/// What's in `sounds.txt`: a line per take, `Cue var start len stereo hash`.
pub fn index(text: &str) -> Vec<Entry> {
    text.lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let name = *f.first()?;
            let cue = *ALL.iter().find(|c| format!("{c:?}") == name)?;
            Some(Entry { cue, var: f.get(1)?.parse().ok()?, start: f.get(2)?.parse().ok()?, len: f.get(3)?.parse().ok()?, stereo: *f.get(4)? == "1", hash: u64::from_str_radix(f.get(5)?, 16).ok()? })
        })
        .collect()
}

/// A take's fingerprint, to tell whether the shipped bank is still what the code makes.
pub fn hash(c: &Clip) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for x in c.l.iter().chain(c.r.iter()) {
        for b in ((x * 32767.0) as i16).to_le_bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
    }
    h
}

/// The stream to encode (at `RATE`) and its index.
pub fn stream(takes: &[(Cue, u32, Clip)]) -> (Clip, String) {
    let mut s = Clip::default();
    s.l.resize(MARK * 2, 0.0);
    s.l[MARK - 1] = 0.5;
    s.l[MARK] = 1.0;
    s.l[MARK + 1] = 0.5;
    s.r = s.l.clone();
    let mut text = String::from("# made by tools/sounds.sh: cue take start length stereo hash\n");
    for (cue, var, c) in takes {
        let n = c.len();
        let r = if c.is_stereo() { &c.r } else { &c.l };
        let pad = |s: &mut Clip, from: usize| {
            for k in 0..PAD {
                let j = from + k;
                let lp = cue.is_loop() && n >= PAD;
                s.l.push(if lp { c.l[j % n] } else { 0.0 });
                s.r.push(if lp { r[j % n] } else { 0.0 });
            }
        };
        pad(&mut s, n.saturating_sub(PAD));
        let start = s.len();
        s.l.extend_from_slice(&c.l);
        s.r.extend_from_slice(r);
        pad(&mut s, 0);
        text += &format!("{cue:?} {var} {start} {n} {} {:016x}\n", c.is_stereo() as u8, hash(c));
    }
    (s, text)
}

/// Cuts the takes out of the decoded stream (both channels at `RATE`).
pub fn cut(l: &[f32], r: &[f32], index: &[Entry]) -> Vec<(Cue, u32, Clip)> {
    let look = (MARK + 3000).min(l.len());
    let Some(at) = (0..look).max_by(|a, b| l[*a].abs().total_cmp(&l[*b].abs())) else { return Vec::new() };
    let off = at.saturating_sub(MARK);
    index
        .iter()
        .filter_map(|e| {
            let (a, b) = (e.start + off, e.start + off + e.len);
            if b > l.len() || b > r.len() {
                return None;
            }
            let c = Clip { l: l[a..b].to_vec(), r: if e.stereo { r[a..b].to_vec() } else { Vec::new() } };
            Some((e.cue, e.var, c))
        })
        .collect()
}
