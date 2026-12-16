//! Cinematic mode, in a match (a camera button on the HUD; a spectator's Director): the camera works like
//! a film crew. It picks its shots by what's going on: lining up a throw gets low hero angles, the long
//! lens, over the shoulder; the throw is followed through the air; a hit cuts to the bottle; a run is
//! tracked close by and wide, with the drinkers' faces in between; quiet moments get drone, crane and
//! top-down shots. A shot stays on several seconds, and what happens only cuts it short when it doesn't
//! show it already. While it's your own throw to line up, your own camera is back (`app`).
//!
//! Also the spectator's other cameras (`Spect`): flying free, following one player, the wide TV angle.

use crate::game::{AMode, Game, State};
use glam::{vec2, vec3, Vec2, Vec3};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shot {
    Orbit,
    Crane,
    Dolly,
    Bottle,
    Tele,
    Shoulder,
    Referee,
    SkyTilt,
    Ball,
    Runner,
    RunnerClose,
    Drinker,
    Hero,
    Legs,
    Drone,
    TopDown,
    Broadcast,
}
/// While a throw is lined up.
const AIMING: [Shot; 6] = [Shot::Hero, Shot::Shoulder, Shot::Tele, Shot::Legs, Shot::Orbit, Shot::Referee];
/// While the other team runs and drinks.
const RUNNING: [Shot; 5] = [Shot::RunnerClose, Shot::Runner, Shot::Drinker, Shot::Broadcast, Shot::Drinker];
/// The screen shape the shots are framed for (width / height).
const WIDE: f32 = 16.0 / 9.0;
/// The shortest a shot is on before what happens in the match may cut away from it.
const MIN_HOLD: f32 = 2.5;
/// The same for the hit, which is worth cutting to sooner.
const HIT_HOLD: f32 = 1.2;
/// Everything else: wide, from above, a breather.
const QUIET: [Shot; 7] = [Shot::Drone, Shot::Crane, Shot::TopDown, Shot::SkyTilt, Shot::Dolly, Shot::Broadcast, Shot::Bottle];

impl Shot {
    pub fn name(self) -> &'static str {
        match self {
            Shot::Orbit => "Orbit",
            Shot::Crane => "Crane",
            Shot::Dolly => "Dolly",
            Shot::Bottle => "Bottle cam",
            Shot::Tele => "Long lens",
            Shot::Shoulder => "Over the shoulder",
            Shot::Referee => "The referee",
            Shot::SkyTilt => "Tilt down",
            Shot::Ball => "Ball cam",
            Shot::Runner => "Tracking",
            Shot::RunnerClose => "Run cam",
            Shot::Drinker => "Down in one",
            Shot::Hero => "Hero angle",
            Shot::Legs => "Through the legs",
            Shot::Drone => "Drone",
            Shot::TopDown => "From above",
            Shot::Broadcast => "Broadcast",
        }
    }
}

pub struct Cine {
    pub shot: Shot,
    pub t: f32,
    dur: f32,
    /// counts the cuts; each shot's own choices (which side, which way) come from it
    n: u32,
    state: State,
    toppled: bool,
    /// seconds since the screen was last touched (the controls show for a while after)
    pub touched: f32,
    /// the person a shot is about (team, player)
    who: (usize, usize),
    /// a cut decided this frame, made the next (shot, how long, about whom): the frame before it can be
    /// kept, for a broadcast's sweep from one shot to the next
    pending: Option<(Shot, f32, (usize, usize))>,
    /// the cut was made this frame
    pub cut_now: bool,
    /// the camera was someone else's (your own throw) and the match went on without this one
    away: bool,
}

fn hash(n: u32, k: u32) -> f32 {
    let mut h = n.wrapping_mul(0x9e37_79b1) ^ k.wrapping_mul(0x85eb_ca77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 13;
    (h >> 8) as f32 / (1u32 << 24) as f32
}
fn ease(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}
fn pick(list: &[Shot], n: u32, not: Shot) -> Shot {
    let s = list[(hash(n, 1) * list.len() as f32) as usize % list.len()];
    if s == not {
        list[((hash(n, 1) * list.len() as f32) as usize + 1) % list.len()]
    } else {
        s
    }
}

impl Cine {
    pub fn new(seed: u32) -> Cine {
        Cine { shot: Shot::Drone, t: 0.0, dur: 4.0, n: seed, state: State::Menu, toppled: false, touched: 0.0, who: (0, 0), pending: None, cut_now: false, away: false }
    }
    fn cut(&mut self, shot: Shot, dur: f32) {
        self.pending = Some((shot, dur, self.who));
    }
    /// A cut is coming next frame: this one is the last of the shot on now.
    pub fn cutting(&self) -> bool {
        self.pending.is_some()
    }
    /// The camera is someone else's this frame (your own throw): the next `tick` starts on a shot that
    /// fits what's going on by then, at once.
    pub fn away(&mut self) {
        self.away = true;
    }
    fn take(&mut self) {
        if let Some((shot, dur, who)) = self.pending.take() {
            self.n = self.n.wrapping_add(1);
            self.shot = shot;
            self.t = 0.0;
            self.dur = dur;
            self.who = who;
        }
    }
    /// A frame on: a cut decided last frame is made now; otherwise what's next is decided (`decide`).
    pub fn tick(&mut self, g: &Game, dt: f32) {
        self.cut_now = false;
        if self.away {
            // back from your own camera: straight onto the bottle going over, or a shot for what's on now
            // (an old shot's last frame would flash up first otherwise)
            self.away = false;
            self.pending = None;
            self.state = g.state;
            let down = !g.bottle_up;
            if down && !self.toppled {
                self.cut(Shot::Bottle, 3.2);
            } else {
                self.t = self.dur;
                self.decide(g, 0.0);
            }
            self.toppled = down;
            self.take();
            return;
        }
        if self.pending.is_some() {
            self.take();
            self.cut_now = true;
            return;
        }
        let keep = self.who;
        self.decide(g, dt);
        // the shot on now keeps its person until the cut
        if let Some(p) = self.pending.as_mut() {
            p.2 = self.who;
            self.who = keep;
        }
    }
    /// The next shot: on what happens in the match, or when this one has run its time. Shots are long
    /// enough to watch: what happens only cuts away from a shot that's been on `MIN_HOLD` s and doesn't
    /// show it already (`fits`); otherwise the shot just ends sooner and the next fits what's on.
    fn decide(&mut self, g: &Game, dt: f32) {
        self.t += dt;
        self.touched += dt;
        let toppled = !g.bottle_up;
        if toppled && !self.toppled {
            self.toppled = toppled;
            // the hit: the bottle going over, close up (the ball cam is on its way there already)
            if !matches!(self.shot, Shot::Bottle | Shot::Ball) && self.t >= HIT_HOLD {
                return self.cut(Shot::Bottle, 3.2);
            }
        }
        self.toppled = toppled;
        if g.state != self.state {
            self.state = g.state;
            if !self.fits(g) {
                if self.t >= MIN_HOLD {
                    match g.state {
                        State::Flight => {
                            let s = if hash(self.n, 9) < 0.55 { Shot::Ball } else { Shot::Broadcast };
                            return self.cut(s, 3.6);
                        }
                        State::Run => {
                            if let Some(f) = runner(g) {
                                self.who = f;
                                return self.cut(Shot::RunnerClose, 4.0);
                            }
                        }
                        _ => {}
                    }
                }
                // the next shot comes as soon as this one has been on long enough
                self.dur = self.dur.min(self.t.max(MIN_HOLD));
            }
        }
        if self.t >= self.dur {
            let (list, base): (&[Shot], f32) = match g.state {
                State::Run => (&RUNNING, 4.5),
                State::Aim | State::CpuAim => (&AIMING, 5.0),
                State::Flight => (&[Shot::Ball, Shot::Broadcast], 3.0),
                _ => (&QUIET, 7.0),
            };
            let s = pick(list, self.n, self.shot);
            match s {
                Shot::Drinker => {
                    if let Some(d) = drinker(g, self.n) {
                        self.who = d;
                    } else {
                        return self.cut(Shot::Broadcast, base);
                    }
                }
                Shot::Runner | Shot::RunnerClose => {
                    if let Some(f) = runner(g) {
                        self.who = f;
                    }
                }
                Shot::Hero | Shot::Shoulder | Shot::Tele | Shot::Legs | Shot::Orbit => self.who = thrower(g),
                _ => {}
            }
            self.cut(s, base + hash(self.n, 2) * 3.0);
        }
    }
    /// Whether the shot on now still shows what's going on (the match just moved on to `g.state`).
    fn fits(&self, g: &Game) -> bool {
        // the wide ones show everything
        if matches!(self.shot, Shot::Drone | Shot::TopDown | Shot::Broadcast | Shot::Crane) {
            return true;
        }
        match g.state {
            State::Aim | State::CpuAim => AIMING.contains(&self.shot) && self.who == thrower(g),
            State::Flight => matches!(self.shot, Shot::Shoulder | Shot::Ball),
            State::Run => matches!(self.shot, Shot::Bottle | Shot::Runner | Shot::RunnerClose | Shot::Drinker),
            _ => true,
        }
    }
    /// Where the camera is, what it looks at, and the lens (vertical field of view, degrees), for a screen
    /// `aspect` (width / height) wide.
    pub fn cam(&self, g: &Game, aspect: f32) -> (Vec3, Vec3, f32) {
        let u = (self.t / self.dur).clamp(0.0, 1.0);
        let e = ease(u);
        let side = if hash(self.n, 3) < 0.5 { -1.0 } else { 1.0 };
        let a0 = hash(self.n, 4) * std::f32::consts::TAU;
        // handheld: a little drift and bob, more on the close, moving shots
        let tt = self.t + self.n as f32 * 7.0;
        let shake = vec3((tt * 1.3).sin() + (tt * 2.9).sin() * 0.4, (tt * 1.7).sin() * 0.7 + (tt * 5.3).sin() * 0.2, (tt * 1.1).cos()) * 0.012;
        let person = |w: (usize, usize)| g.teams[w.0.min(1)].players[w.1.min(2)].pos;
        let who = person(self.who);
        let to_mid = |p: Vec3| vec3(-p.x, 0.0, -p.z).normalize_or(Vec3::Z);
        let (p, l, fov) = match self.shot {
            Shot::Orbit => {
                // fast round the one about to throw
                let a = a0 + side * 1.1 * u;
                (who + vec3(a.sin() * 2.6, 1.2, a.cos() * 2.6), who + vec3(0.0, 1.2, 0.0), 40.0)
            }
            Shot::Crane => {
                let from = vec3(a0.sin() * 4.0, 0.5, a0.cos() * 4.0);
                let to = vec3(a0.sin() * 13.0, 9.5, a0.cos() * 13.0);
                (from.lerp(to, e), vec3(0.0, 0.6 - 0.5 * e, 0.0), 48.0)
            }
            Shot::Dolly => {
                let z = -8.0 + 16.0 * u;
                let z = if hash(self.n, 5) < 0.5 { z } else { -z };
                (vec3(side * 5.5, 0.45, z), vec3(0.0, 0.95, z * 0.55), 38.0)
            }
            Shot::Bottle => {
                let a = a0 + side * 0.5 * u;
                (vec3(a.sin() * 0.85, 0.12, a.cos() * 0.85), vec3(0.0, 0.14, 0.0), 30.0)
            }
            Shot::Tele => {
                let from = vec3(side * 2.5, 1.4, -who.z.signum() * 18.0);
                (from + shake * 8.0, who + vec3(0.0, 1.3, 0.0) + shake * 2.0, 13.0)
            }
            Shot::Shoulder => {
                let dir = to_mid(who);
                let right = vec3(dir.z, 0.0, -dir.x);
                (who - dir * (1.4 - 0.5 * e) + right * side * 0.5 + vec3(0.0, 1.6, 0.0), vec3(0.0, 0.3, 0.0) + shake, 44.0)
            }
            Shot::Referee => {
                let r = g.referee.pos;
                let out = to_mid(r) * -1.0;
                let along = vec3(out.z, 0.0, -out.x) * side;
                (r - out * (2.0 - 0.4 * e) + along * 0.6 + vec3(0.0, 0.7, 0.0), r + vec3(0.0, 1.55, 0.0) + shake, 34.0)
            }
            Shot::SkyTilt => {
                let at = vec3(side * 3.0, 1.0, 9.0 * if hash(self.n, 6) < 0.5 { 1.0 } else { -1.0 });
                let sky = at + vec3(-at.x * 0.3, 14.0, -at.z * 1.6);
                (at, sky.lerp(vec3(0.0, 0.5, 0.0), ease(u * 1.4)), 54.0)
            }
            Shot::Ball => {
                let v = vec3(g.ball_vel.x, 0.0, g.ball_vel.z);
                let dir = if v.length() > 0.3 { v.normalize() } else { to_mid(g.ball) };
                let right = vec3(dir.z, 0.0, -dir.x);
                (g.ball - dir * 2.4 + right * side * 0.6 + vec3(0.0, 0.5, 0.0), g.ball + dir * 1.5, 46.0)
            }
            Shot::Runner => {
                // a long lens from the side, panning with them
                let out = vec3(if who.x >= 0.0 { 1.0 } else { -1.0 }, 0.0, 0.0);
                (who + out * 7.0 + vec3(0.0, 1.1, -who.z.signum() * 1.5) + shake * 4.0, who + vec3(0.0, 1.0, 0.0), 22.0)
            }
            Shot::RunnerClose => {
                // right beside them, running along, a wide lens: the dust in your face
                let out = vec3(if who.x >= 0.0 { 1.0 } else { -1.0 }, 0.0, 0.0);
                (who + out * 1.4 + vec3(0.0, 0.7, -who.z.signum() * 0.4) + shake * 3.0, who + vec3(0.0, 0.9, 0.0) + shake, 60.0)
            }
            Shot::Drinker => {
                // in front of them, face height, the can going up
                let face = who + vec3(0.0, 1.45, 0.0);
                let out = to_mid(who);
                let right = vec3(out.z, 0.0, -out.x) * side;
                (face + out * (1.1 - 0.25 * e) + right * 0.35 - vec3(0.0, 0.15, 0.0) + shake, face + shake * 0.5, 30.0)
            }
            Shot::Hero => {
                // low in front of the thrower, looking up at them against the sky
                let out = to_mid(who);
                let right = vec3(out.z, 0.0, -out.x) * side;
                (who + out * (2.0 - 0.6 * e) + right * 0.6 + vec3(0.0, 0.25, 0.0), who + vec3(0.0, 1.35, 0.0) + shake, 36.0)
            }
            Shot::Legs => {
                // low behind someone on the other team, the thrower framed between their legs
                let other = (1 - self.who.0.min(1), (self.n as usize) % 3);
                let o = person(other);
                let dir = (who - o).normalize_or(Vec3::Z);
                (o - dir * 0.6 + vec3(0.0, 0.32, 0.0), who + vec3(0.0, 0.9, 0.0), 40.0)
            }
            Shot::Drone => {
                let a = a0 + side * 0.25 * u;
                let r = 16.0 - 3.0 * e;
                (vec3(a.sin() * r, 9.0 + 2.0 * e, a.cos() * r), vec3(0.0, 0.0, 0.0), 46.0)
            }
            Shot::TopDown => {
                let a = a0 + side * 0.4 * u;
                (vec3(a.sin() * 0.5, 15.0 - 3.0 * e, a.cos() * 0.5), vec3(0.0, 0.0, 0.0), 50.0)
            }
            Shot::Broadcast => Spect::wide(g, side),
        };
        // the shots are framed for a wide screen: a narrower one (a phone held upright) opens the lens up
        // until it sees most of what a wide one would across
        let k = (WIDE / aspect.max(0.2)).max(1.0).powf(0.6);
        let fov = (2.0 * ((fov * 0.5).to_radians().tan() * k).atan()).to_degrees().min(100.0);
        (p, l, fov)
    }
}

/// The one about to throw (team, player).
fn thrower(g: &Game) -> (usize, usize) {
    (g.turn.min(1), g.teams[g.turn.min(1)].idx.min(2))
}
/// A player who's running now (team, player).
fn runner(g: &Game) -> Option<(usize, usize)> {
    (0..2).flat_map(|t| (0..3).map(move |i| (t, i))).find(|&(t, i)| g.teams[t].players[i].anim.mode == AMode::Run && g.teams[t].players[i].visible)
}
/// Someone drinking now.
fn drinker(g: &Game, n: u32) -> Option<(usize, usize)> {
    let all: Vec<(usize, usize)> = (0..2).flat_map(|t| (0..3).map(move |i| (t, i))).filter(|&(t, i)| g.teams[t].players[i].anim.sip && g.teams[t].players[i].visible).collect();
    (!all.is_empty()).then(|| all[n as usize % all.len()])
}

// ---------- the spectator's cameras ----------
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SpecMode {
    /// the cinematic cuts (`Cine`)
    Director,
    /// free: orbit a point. One finger turns round it, two fingers sideways move it, two fingers up and down
    /// (or a pinch) zoom; with a mouse, drag to turn, right-drag to move, the wheel to zoom (WASD/arrows, Q/E)
    Free,
    /// behind one player
    Follow,
    /// the TV angle, high on the side, following the ball
    Wide,
}
pub const SPEC_MODES: [(SpecMode, &str); 4] = [(SpecMode::Director, "Director"), (SpecMode::Free, "Free"), (SpecMode::Follow, "Follow"), (SpecMode::Wide, "Wide")];

pub struct Spect {
    pub mode: SpecMode,
    /// the free camera: the point it turns round, how far from it, and which way it looks
    pub target: Vec3,
    pub dist: f32,
    pub yaw: f32,
    pub pitch: f32,
    /// who `Follow` follows (team, player)
    pub follow: (usize, usize),
    /// from the screen since the last frame, in points: one finger's drag (turn), two fingers' sideways
    /// (move) and up/down (zoom); and the pinch, as a factor
    pub orbit: Vec2,
    pub pan: f32,
    pub zoom: f32,
    pub pinch: f32,
}
impl Default for Spect {
    fn default() -> Self {
        Spect { mode: SpecMode::Director, target: vec3(0.0, 0.8, 0.0), dist: 14.0, yaw: (-9.0f32).atan2(-9.0), pitch: -0.35, follow: (0, 0), orbit: Vec2::ZERO, pan: 0.0, zoom: 0.0, pinch: 1.0 }
    }
}
impl Spect {
    fn fwd(&self) -> Vec3 {
        vec3(self.yaw.sin() * self.pitch.cos(), self.pitch.sin(), self.yaw.cos() * self.pitch.cos())
    }
    /// The free camera, a frame on: `keys` is (forward, right, up) from a keyboard, moving the point.
    pub fn fly(&mut self, dt: f32, keys: Vec3) {
        const NEAR: f32 = 2.0;
        // turning: the world follows the finger
        self.yaw -= self.orbit.x * 0.006;
        self.pitch = (self.pitch - self.orbit.y * 0.006).clamp(-1.45, -0.03);
        let flat = vec3(self.yaw.sin(), 0.0, self.yaw.cos());
        let right = vec3(-flat.z, 0.0, flat.x);
        // moving the point sideways, as if the ground were dragged along: further off, further per point
        self.target -= right * self.pan * self.dist * 0.0022;
        // zooming: up is in; in past the nearest, the point itself goes forward, so you can travel
        let want = self.dist * (self.zoom * 0.006).exp() / self.pinch.max(0.05);
        if want < NEAR {
            self.target += flat * (NEAR - want);
        }
        self.dist = want.clamp(NEAR, 60.0);
        self.orbit = Vec2::ZERO;
        self.pan = 0.0;
        self.zoom = 0.0;
        self.pinch = 1.0;
        let speed = 4.0 + self.dist * 0.6;
        self.target += (flat * keys.x + right * keys.y + Vec3::Y * keys.z * 0.5) * speed * dt;
        self.target.y = self.target.y.clamp(0.0, 20.0);
        let r = vec2(self.target.x, self.target.z);
        if r.length() > 120.0 {
            let k = 120.0 / r.length();
            self.target.x *= k;
            self.target.z *= k;
        }
    }
    pub fn free_cam(&self) -> (Vec3, Vec3, f32) {
        let mut pos = self.target - self.fwd() * self.dist;
        pos.y = pos.y.max(0.3);
        (pos, self.target, 55.0)
    }
    /// Behind the followed player, looking across the pitch past them.
    pub fn follow_cam(&self, g: &Game) -> (Vec3, Vec3) {
        let p = g.teams[self.follow.0.min(1)].players[self.follow.1.min(2)].pos;
        let out = vec3(p.x, 0.0, p.z).normalize_or(Vec3::Z);
        (p + out * 3.2 + vec3(0.0, 1.9, 0.0), p + vec3(0.0, 1.0, 0.0) - out * 2.0)
    }
    /// The TV camera: high on one side, panning with the ball.
    pub fn wide(g: &Game, side: f32) -> (Vec3, Vec3, f32) {
        let z = g.ball.z.clamp(-12.0, 12.0);
        (vec3(side * 15.0, 7.0, z * 0.6), vec3(0.0, 0.4, z * 0.8), 40.0)
    }
    /// Start the free camera from where the camera is now: turning round what it looks at.
    pub fn take_over(&mut self, pos: Vec3, look: Vec3) {
        let d = (look - pos).normalize_or(Vec3::Z);
        // the point: where the view meets the height of a person, or a way ahead
        let t = if d.y < -0.05 { ((pos.y - 0.8) / -d.y).clamp(3.0, 40.0) } else { 12.0 };
        self.target = pos + d * t;
        self.dist = t;
        self.yaw = d.x.atan2(d.z);
        self.pitch = d.y.clamp(-1.0, 1.0).asin().clamp(-1.45, -0.03);
    }
}
