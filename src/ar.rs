//! Augmented reality: you play from your own player's spot, life-size. ARCore (`MainActivity`'s `ArCore`)
//! tracks the phone in metres with gravity up, finds the floor and measures the room's light; each camera
//! frame comes over with the pose it was taken from (`parse_frame`), and the match is drawn from exactly
//! there over that picture, so it stays put on the floor as you move.
//!
//! Placing (`Mode`): at first the match is life-size round you, where you stand your player's spot and the
//! way the phone faces towards the bottle (`Mode::Stand`, following you until you tap); a tap puts it down
//! and ARCore pins it there (an anchor, kept up to date as it learns the room). `Mode::Edit` moves it by
//! hand: drag it, pinch to size it, twist to turn it; it always sits on a surface ARCore has found (the
//! floor, a table: `CamFrame::planes`).
//! Only the match itself is drawn (`gfx::ArBg` draws the camera's picture behind it; shadows fall on the
//! real floor, `gfx::kind::CATCHER`). Standing on your player's spot hides them (`scene::build_people`:
//! anyone the camera is in), so it's you holding the ball; the throw goes where the phone points.
//!
//! `Ar::start(true)` (debug `ar:sim`) is a made-up camera over a patterned floor, for the desktop, the
//! browser and the tests.

use glam::{vec2, vec3, Mat3, Mat4, Quat, Vec2, Vec3};
use std::sync::Arc;

/// The camera's picture as it comes off the sensor (its own orientation): Y, then U and V at half size (I420).
pub struct CamImage {
    pub id: u64,
    pub w: u32,
    pub h: u32,
    pub yuv: Vec<u8>,
}

/// A camera's focal lengths and centre, in pixels (pixel centres at whole numbers).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Intr {
    pub fx: f32,
    pub fy: f32,
    pub cx: f32,
    pub cy: f32,
}
impl Intr {
    /// The same camera on the picture turned `rot` degrees clockwise (`w`×`h` before turning).
    pub fn turned(self, w: f32, h: f32, rot: u32) -> Intr {
        let Intr { fx, fy, cx, cy } = self;
        match rot {
            90 => Intr { fx: fy, fy: fx, cx: h - 1.0 - cy, cy: cx },
            180 => Intr { fx, fy, cx: w - 1.0 - cx, cy: h - 1.0 - cy },
            270 => Intr { fx: fy, fy: fx, cx: cy, cy: w - 1.0 - cx },
            _ => self,
        }
    }
    fn ray(&self, uv: Vec2) -> Vec3 {
        vec3((uv.x - self.cx) / self.fx, (uv.y - self.cy) / self.fy, 1.0)
    }
}

/// Where the camera is: its axes in the world (x right, y down, z forward: the picture's) and its position,
/// in metres, y up.
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub r: Mat3,
    pub t: Vec3,
}

/// The camera's axes for the picture turned upright, from its axes for the sensor's picture.
fn upright(r: Mat3, rot: u32) -> Mat3 {
    match rot {
        90 => Mat3::from_cols(-r.y_axis, r.x_axis, r.z_axis),
        180 => Mat3::from_cols(-r.x_axis, -r.y_axis, r.z_axis),
        270 => Mat3::from_cols(r.y_axis, -r.x_axis, r.z_axis),
        _ => r,
    }
}

/// The heading of a rotation: which way its forward (+z) points, about up.
fn yaw_of(q: Quat) -> f32 {
    let f = q * Vec3::Z;
    f.x.atan2(f.z)
}

/// A camera frame as `ArCore` hands it over: a 128-byte header, then I420.
pub struct CamFrame {
    pub img: CamImage,
    /// to turn the picture upright, clockwise
    pub rot: u32,
    /// the camera for the upright picture
    pub pose: Pose,
    /// the camera on its own (sensor) picture
    pub k: Intr,
    /// 0 tracking, 1 paused (`reason`: ARCore's `TrackingFailureReason`), 2 stopped
    pub track: u8,
    pub reason: u8,
    /// the floor's height, once ARCore has found it
    pub floor: Option<f32>,
    /// ARCore's light estimate: the picture's brightness (about 0.4 in a lit room) and its colour
    pub light: Option<(f32, Vec3)>,
    /// where the match is pinned now (position, heading), as ARCore keeps it up to date
    pub anchor: Option<(Vec3, f32)>,
    /// the level surfaces facing up: height and outline (x, z)
    pub planes: Vec<(f32, Vec<Vec2>)>,
}

pub fn parse_frame(b: &[u8], id: u64) -> Option<CamFrame> {
    const HEADER: usize = 128;
    if b.len() < HEADER {
        return None;
    }
    let i32_at = |o: usize| i32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    let f32_at = |o: usize| f32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    if i32_at(0) != 0x4152_4331 {
        return None;
    }
    let (w, h, rot) = (i32_at(4) as u32, i32_at(8) as u32, i32_at(12).rem_euclid(360) as u32);
    let (track, reason) = (i32_at(16).clamp(0, 2) as u8, i32_at(20).clamp(0, 255) as u8);
    let t = vec3(f32_at(24), f32_at(28), f32_at(32));
    let q = Quat::from_xyzw(f32_at(36), f32_at(40), f32_at(44), f32_at(48)).normalize();
    let k = Intr { fx: f32_at(52), fy: f32_at(56), cx: f32_at(60), cy: f32_at(64) };
    let floor = Some(f32_at(68)).filter(|y| y.is_finite());
    let light = Some((f32_at(72), vec3(f32_at(76), f32_at(80), f32_at(84)))).filter(|l| l.0 >= 0.0);
    let anchor = (i32_at(88) == 1).then(|| {
        let aq = Quat::from_xyzw(f32_at(104), f32_at(108), f32_at(112), f32_at(116)).normalize();
        (vec3(f32_at(92), f32_at(96), f32_at(100)), yaw_of(aq))
    });
    let n = (w * h + 2 * (w / 2) * (h / 2)) as usize;
    if w < 64 || h < 64 || b.len() < HEADER + n || !q.is_finite() || !t.is_finite() || k.fx <= 0.0 {
        return None;
    }
    // after the picture: the surfaces
    let mut planes = Vec::new();
    let mut o = HEADER + n;
    if b.len() >= o + 4 {
        let count = i32_at(o).clamp(0, 64);
        o += 4;
        for _ in 0..count {
            if b.len() < o + 8 {
                break;
            }
            let (y, corners) = (f32_at(o), i32_at(o + 4).clamp(0, 256) as usize);
            o += 8;
            if b.len() < o + corners * 8 {
                break;
            }
            planes.push((y, (0..corners).map(|c| vec2(f32_at(o + c * 8), f32_at(o + c * 8 + 4))).collect()));
            o += corners * 8;
        }
    }
    // ARCore's camera is OpenGL's (x right, y up along the picture as it's read out, looking down −z): ours
    // looks down +z with y down the picture
    let r = Mat3::from_quat(q) * Mat3::from_diagonal(vec3(1.0, -1.0, -1.0));
    Some(CamFrame { img: CamImage { id, w, h, yuv: b[HEADER..HEADER + n].to_vec() }, rot, pose: Pose { r: upright(r, rot), t }, k, track, reason, floor, light, anchor, planes })
}

// ---------- a made-up camera, for testing ----------
/// A patterned floor seen by a phone held by someone standing on their spot: pictures and poses as ARCore's come.
pub struct Sim {
    pub w: u32,
    pub h: u32,
    pub k: Intr,
    pub rot: u32,
    t: f32,
}
fn hash(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841);
    h ^= h >> 13;
    h = h.wrapping_mul(0x9e37_79b1);
    h ^= h >> 16;
    (h & 0xffff) as f32 / 65535.0
}
/// The floor's pattern at (x, z): blotches, and tiles a sixth of a metre across.
fn floor_pattern(x: f32, z: f32) -> f32 {
    let noise = |x: f32, z: f32| {
        let (ix, iz) = (x.floor() as i32, z.floor() as i32);
        let (fx, fz) = (x - ix as f32, z - iz as f32);
        let (sx, sz) = (fx * fx * (3.0 - 2.0 * fx), fz * fz * (3.0 - 2.0 * fz));
        let a = hash(ix, iz) + (hash(ix + 1, iz) - hash(ix, iz)) * sx;
        let b = hash(ix, iz + 1) + (hash(ix + 1, iz + 1) - hash(ix, iz + 1)) * sx;
        a + (b - a) * sz
    };
    let n = noise(x * 3.0, z * 3.0) * 0.5 + noise(x * 9.0, z * 9.0) * 0.3;
    let tile = hash((x * 6.0).floor() as i32, (z * 6.0).floor() as i32);
    (0.3 + 0.35 * n + 0.25 * (tile - 0.5)).clamp(0.02, 0.98)
}
/// The made-up room's surfaces: the floor, and a table 0.75 m high to the left.
fn sim_planes() -> Vec<(f32, Vec<Vec2>)> {
    vec![(0.0, vec![vec2(-20.0, -20.0), vec2(20.0, -20.0), vec2(20.0, 20.0), vec2(-20.0, 20.0)]), (0.75, vec![vec2(-2.2, -2.0), vec2(-1.0, -2.0), vec2(-1.0, -1.2), vec2(-2.2, -1.2)])]
}
impl Sim {
    fn new() -> Sim {
        // a sensor picture lying on its side, as phones' are
        Sim { w: 640, h: 360, k: Intr { fx: 520.0, fy: 520.0, cx: 319.5, cy: 179.5 }, rot: 90, t: 0.0 }
    }
    /// The phone at time `t`: held at chest height, looking ahead and a little down, swaying as hands do.
    fn pose(t: f32) -> Pose {
        let pos = vec3(0.12 * (t * 0.4).sin(), 1.45 + 0.03 * (t * 0.9).sin(), 0.08 * (t * 0.3).sin());
        let f = vec3(0.15 * (t * 0.25).sin(), -0.3, -1.0).normalize();
        let right = f.cross(Vec3::Y).normalize();
        let down = f.cross(right);
        Pose { r: Mat3::from_cols(right, down, f), t: pos }
    }
    fn frame(&mut self, dt: f32, id: u64) -> CamFrame {
        self.t += dt.min(0.1);
        let p = Sim::pose(self.t);
        let (w, h) = (self.w as usize, self.h as usize);
        let up = self.k.turned(self.w as f32, self.h as f32, self.rot);
        let mut yuv = vec![128u8; w * h + 2 * (w / 2) * (h / 2)];
        for ys in 0..h {
            for xs in 0..w {
                // this sensor pixel in the upright picture (turned 90° clockwise)
                let d = p.r * up.ray(vec2((h - 1 - ys) as f32, xs as f32));
                let v = if d.y < -0.01 {
                    let x = p.t + d * (-p.t.y / d.y);
                    floor_pattern(x.x, x.z) * (1.0 - (x.distance(p.t) / 40.0).min(0.6))
                } else {
                    0.75
                };
                yuv[ys * w + xs] = (v * 255.0) as u8;
            }
        }
        CamFrame { img: CamImage { id, w: self.w, h: self.h, yuv }, rot: self.rot, pose: p, k: self.k, track: 0, reason: 0, floor: Some(0.0), light: Some((0.45, Vec3::ONE)), anchor: None, planes: sim_planes() }
    }
}

// ---------- the AR session ----------
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    /// waiting for the camera (or the permission to use it)
    Starting,
    Denied,
    /// Google Play Services for AR is being installed
    Installing,
    /// this phone can't do AR
    Unsupported,
    /// the camera wouldn't open (another app has it, say)
    CamError,
    /// tracking, but the floor isn't found yet
    Scanning,
    Tracking,
    /// ARCore lost track: why (its `TrackingFailureReason`)
    Lost(u8),
}

/// What the match is doing on the floor.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// life-size round you, your player's spot where you stand, the bottle the way you face: follows you
    /// until you tap
    Stand,
    /// put down, pinned to the room
    Placed,
    /// being moved by hand: drag, pinch, twist; a tap puts it down
    Edit,
}

/// Where the match is in ARCore's world: where its middle (the bottle) stands, which way it's turned, and
/// how big it is (1 = life-size).
#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub pos: Vec3,
    pub yaw: f32,
    pub scale: f32,
}

/// Life-size, the spot you stood on is the one of your players whose throw it is: the match slides along
/// the line under you (`Ar.shift`, game metres) as the throw goes round your team.

enum Source {
    Phone,
    Sim(Sim),
}

pub struct Ar {
    src: Source,
    pub status: Status,
    /// the picture on screen, and the pose it was taken from
    pub img: Option<Arc<CamImage>>,
    pub pose: Option<Pose>,
    rot: u32,
    /// the camera on the upright picture, and that picture's size
    k_up: Intr,
    up: Vec2,
    pub floor: Option<f32>,
    planes: Vec<(f32, Vec<Vec2>)>,
    pub field: Option<Field>,
    pub mode: Mode,
    /// the room's light: brightness (1 = a well-lit room) and colour
    pub light: f32,
    pub tint: Vec3,
    /// show the arena round you instead of the camera's picture: only looking (and walking) round is AR
    pub arena: bool,
    /// the spot you stood on when the match was put round you, and how far the match has slid since so
    /// that your player whose throw it is stands there (`follow_thrower`)
    stood: Vec3,
    pub shift: Vec3,
    frames: u64,
}

/// Whether (x, z) is inside the outline.
fn inside(poly: &[Vec2], p: Vec2) -> bool {
    let mut odd = false;
    let mut j = poly.len().wrapping_sub(1);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            odd = !odd;
        }
        j = i;
    }
    odd
}

impl Ar {
    pub fn start(sim: bool) -> Ar {
        let src = if sim { Source::Sim(Sim::new()) } else { Source::Phone };
        #[cfg(target_os = "android")]
        if !sim {
            crate::android::ar_start();
        }
        Ar { src, status: Status::Starting, img: None, pose: None, rot: 0, k_up: Intr { fx: 1.0, fy: 1.0, cx: 0.0, cy: 0.0 }, up: Vec2::ONE, floor: None, planes: Vec::new(), field: None, mode: Mode::Stand, light: 1.0, tint: Vec3::ONE, arena: false, stood: Vec3::ZERO, shift: Vec3::ZERO, frames: 0 }
    }
    pub fn stop(&mut self) {
        #[cfg(target_os = "android")]
        if matches!(self.src, Source::Phone) {
            crate::android::ar_stop();
        }
    }

    /// Take the newest camera frame, if there is one. `home`: your player's spot in the game, where you
    /// stand while the match is life-size round you (`Mode::Stand`).
    pub fn tick(&mut self, dt: f32, home: Vec3) {
        let id = self.frames + 1;
        let frame = match &mut self.src {
            Source::Sim(sim) => Some(sim.frame(dt, id)),
            Source::Phone => {
                #[cfg(target_os = "android")]
                {
                    match crate::android::ar_state().as_str() {
                        "denied" => self.status = Status::Denied,
                        "install" => self.status = Status::Installing,
                        "unsupported" => self.status = Status::Unsupported,
                        "error" => self.status = Status::CamError,
                        "asking" | "starting" => self.status = Status::Starting,
                        _ => {}
                    }
                    crate::android::ar_frame().and_then(|b| parse_frame(&b, id))
                }
                #[cfg(not(target_os = "android"))]
                {
                    self.status = Status::Unsupported;
                    None
                }
            }
        };
        let Some(f) = frame else { return };
        self.frames = id;
        let (w, h) = (f.img.w as f32, f.img.h as f32);
        self.rot = f.rot;
        self.k_up = f.k.turned(w, h, f.rot);
        self.up = if f.rot == 90 || f.rot == 270 { vec2(h, w) } else { vec2(w, h) };
        if let Some((px, cc)) = f.light {
            let target = (px / 0.45).clamp(0.3, 1.6);
            self.light += (target - self.light) * 0.1;
            let tint = (cc / cc.max_element().max(0.1)).clamp(Vec3::splat(0.6), Vec3::ONE);
            self.tint += (tint - self.tint) * 0.1;
        }
        if f.floor.is_some() {
            self.floor = f.floor;
        }
        if f.track == 0 {
            self.planes = f.planes;
        }
        // ARCore keeps the anchor where the room is as it learns it better: the match goes with it
        if let (Mode::Placed, Some(a), Some(fl)) = (self.mode, f.anchor, self.field.as_mut()) {
            fl.pos = a.0;
            fl.yaw = a.1;
        }
        self.status = match (f.track, self.floor) {
            (0, None) => Status::Scanning,
            (0, Some(_)) => Status::Tracking,
            _ => Status::Lost(f.reason),
        };
        if f.track == 0 {
            self.pose = Some(f.pose);
        }
        self.img = Some(Arc::new(f.img));
        if self.mode == Mode::Stand {
            self.stand_here(home);
        }
    }

    /// Life-size round you: your spot under the phone, the bottle the way it faces.
    fn stand_here(&mut self, home: Vec3) {
        let (Some(p), Some(y)) = (self.pose, self.floor) else { return };
        let f = p.r.z_axis;
        if vec2(f.x, f.z).length() < 0.2 {
            // looking straight down: no way to tell where ahead is
            return;
        }
        let fwd = vec3(f.x, 0.0, f.z).normalize();
        let hg = vec2(home.x, home.z);
        // the game's way from the bottle to your spot points back at you
        let yaw = (-fwd.x).atan2(-fwd.z) - if hg.length() > 0.1 { hg.x.atan2(hg.y) } else { 0.0 };
        let you = vec3(p.t.x, y, p.t.z);
        self.field = Some(Field { pos: you - Mat3::from_rotation_y(yaw) * vec3(home.x, 0.0, home.z), yaw, scale: 1.0 });
        self.stood = vec3(home.x, 0.0, home.z);
        self.shift = Vec3::ZERO;
    }

    /// Your player whose throw it is (`Some` while it's yours to come) stands where you stood: the match
    /// glides sideways under you. Only life-size: a match on a table stays as it is.
    pub fn follow_thrower(&mut self, thrower: Option<Vec3>, dt: f32) {
        let target = match thrower {
            _ if self.scale() < 0.6 || self.mode == Mode::Stand => Vec3::ZERO,
            Some(h) => self.stood - vec3(h.x, 0.0, h.z),
            None => self.shift,
        };
        self.shift = self.shift.lerp(target, 1.0 - (-4.0 * dt).exp());
    }

    /// A tap: put the match down (standing in it, or moving it). False if there's nothing to put down yet.
    pub fn tap(&mut self) -> bool {
        if self.status != Status::Tracking || self.field.is_none() || self.mode == Mode::Placed {
            return false;
        }
        self.mode = Mode::Placed;
        #[cfg(target_os = "android")]
        if let (Source::Phone, Some(f)) = (&self.src, self.field) {
            crate::android::ar_anchor(f.pos, f.yaw);
        }
        true
    }
    /// Move it by hand (`drag`, `pinch`, `twist`) until the next tap.
    pub fn edit(&mut self) {
        if self.field.is_none() {
            return;
        }
        self.mode = Mode::Edit;
        #[cfg(target_os = "android")]
        if matches!(self.src, Source::Phone) {
            crate::android::ar_unanchor();
        }
    }
    /// Back to life-size round you, following you until a tap.
    pub fn stand(&mut self) {
        self.mode = Mode::Stand;
        #[cfg(target_os = "android")]
        if matches!(self.src, Source::Phone) {
            crate::android::ar_unanchor();
        }
    }
    pub fn scale(&self) -> f32 {
        self.field.map_or(1.0, |f| f.scale)
    }

    /// The ray from the camera through a point of the screen (`w`×`h`, from its top-left): from, way.
    fn ray(&self, w: f32, h: f32, at: Vec2) -> Option<(Vec3, Vec3)> {
        let p = self.pose?;
        let s = (w / self.up.x).max(h / self.up.y);
        let u = (at - vec2(w, h) * 0.5) / s + self.up * 0.5 - Vec2::splat(0.5);
        Some((p.t, p.r * self.k_up.ray(u)))
    }
    /// The nearest surface along a ray.
    fn hit(&self, from: Vec3, d: Vec3) -> Option<Vec3> {
        let mut best: Option<(f32, Vec3)> = None;
        for (y, poly) in &self.planes {
            if d.y > -1e-4 || from.y <= *y {
                continue;
            }
            let t = (y - from.y) / d.y;
            let p = from + d * t;
            if inside(poly, vec2(p.x, p.z)) && best.map_or(true, |b| t < b.0) {
                best = Some((t, p));
            }
        }
        best.map(|b| b.1)
    }
    /// Editing: the finger went from `a` to `b` (screen points): the match slides along with it, onto
    /// whatever surface the finger is over.
    pub fn drag(&mut self, w: f32, h: f32, a: Vec2, b: Vec2) {
        let Some(f) = self.field.as_mut().filter(|_| self.mode == Mode::Edit).copied() else { return };
        let (Some((o0, d0)), Some((o1, d1))) = (self.ray(w, h, a), self.ray(w, h, b)) else { return };
        // where the finger was on the match's own level, and where it is now: on a surface, or that level
        let on_level = |o: Vec3, d: Vec3, y: f32| (d.y < -1e-4 && o.y > y).then(|| o + d * ((y - o.y) / d.y));
        let Some(p0) = on_level(o0, d0, f.pos.y) else { return };
        let p1 = match self.hit(o1, d1) {
            Some(p) => p,
            None => match on_level(o1, d1, f.pos.y) {
                Some(p) => p,
                None => return,
            },
        };
        let mut pos = f.pos + vec3(p1.x - p0.x, 0.0, p1.z - p0.z);
        // never further than the floor is seen to go: keep it within 30 m of the phone
        if let Some(pose) = self.pose {
            let off = vec2(pos.x - pose.t.x, pos.z - pose.t.z).clamp_length_max(30.0);
            pos = vec3(pose.t.x + off.x, pos.y, pose.t.z + off.y);
        }
        pos.y = p1.y;
        self.field = Some(Field { pos, ..f });
    }
    /// Editing: pinch (× size) and twist (radians, clockwise on screen) it about its middle.
    pub fn pinch(&mut self, zoom: f32, twist: f32) {
        if self.mode != Mode::Edit {
            return;
        }
        if let Some(f) = self.field.as_mut() {
            f.scale = (f.scale * zoom).clamp(0.02, 2.0);
            // clockwise seen on screen is clockwise seen from above, looking down at it
            f.yaw -= twist;
        }
    }

    /// AR world from game world.
    pub fn ar_from_game(&self) -> Option<Mat4> {
        let f = self.field?;
        Some(Mat4::from_translation(f.pos) * Mat4::from_rotation_y(f.yaw) * Mat4::from_scale(Vec3::splat(f.scale)) * Mat4::from_translation(self.shift))
    }

    /// The match's camera: view-projection in game metres, its position and a point it looks at, for a
    /// screen `w`×`h` that shows the camera's picture filling it (cropped, not stretched). None while
    /// ARCore has lost track (the match would hang in front of the camera) or nothing is placed.
    pub fn camera(&self, w: f32, h: f32) -> Option<(Mat4, Vec3, Vec3)> {
        if self.status != Status::Tracking {
            return None;
        }
        let p = self.pose?;
        let f = self.field?;
        let back = Mat3::from_rotation_y(-f.yaw);
        let r = back * p.r;
        let pos = back * (p.t - f.pos) / f.scale - self.shift;
        // a GL-style view: x right, y up, looking down −z
        let cam = Mat4::from_cols(r.x_axis.extend(0.0), (-r.y_axis).extend(0.0), (-r.z_axis).extend(0.0), pos.extend(1.0));
        let view = cam.inverse();
        let s = (w / self.up.x).max(h / self.up.y);
        let k = self.k_up;
        let (cx, cy) = (k.cx + 0.5, k.cy + 0.5);
        let (ax, bx) = (2.0 * s * k.fx / w, 2.0 * s * (cx - self.up.x * 0.5) / w);
        let (ay, by) = (2.0 * s * k.fy / h, -2.0 * s * (cy - self.up.y * 0.5) / h);
        // 5 cm in front of the phone, in game metres
        let near = 0.05 / f.scale.max(0.02);
        // reversed-Z with no far plane, as `Cam::view_proj`
        let proj = Mat4::from_cols(glam::vec4(ax, 0.0, 0.0, 0.0), glam::vec4(0.0, ay, 0.0, 0.0), glam::vec4(-bx, -by, 0.0, -1.0), glam::vec4(0.0, 0.0, near, 0.0));
        Some((proj * view, pos, pos + r.z_axis * 3.0))
    }

    /// How the screen (uv 0…1) maps onto the sensor's picture (uv 0…1): `[ax, ay, a0, _, bx, by, b0, _]`.
    pub fn screen_to_image(&self, w: f32, h: f32) -> [f32; 8] {
        let s = (w / self.up.x).max(h / self.up.y);
        let (a, b) = (w / (s * self.up.x), h / (s * self.up.y));
        // screen → upright: u = a·(x − ½) + ½, v = b·(y − ½) + ½; then upright → sensor
        let (u, v) = ([a, 0.0, 0.5 - a * 0.5], [0.0, b, 0.5 - b * 0.5]);
        let neg = |r: [f32; 3]| [-r[0], -r[1], 1.0 - r[2]];
        let (sx, sy) = match self.rot {
            90 => (v, neg(u)),
            180 => (neg(u), neg(v)),
            270 => (neg(v), u),
            _ => (u, v),
        };
        [sx[0], sx[1], sx[2], 0.0, sy[0], sy[1], sy[2], 0.0]
    }

    /// The camera picture to draw behind the match.
    pub fn background(&self, w: f32, h: f32) -> Option<crate::gfx::ArBg> {
        Some(crate::gfx::ArBg { img: self.img.clone()?, map: self.screen_to_image(w, h) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(r: Mat3, t: Vec3, k: Intr, p: Vec3) -> Vec2 {
        let c = r.transpose() * (p - t);
        vec2(k.fx * c.x / c.z + k.cx, k.fy * c.y / c.z + k.cy)
    }

    #[test]
    fn arcores_camera_turns_upright_with_its_picture() {
        // a camera on its side, as ARCore reports it for a phone held upright, some point in front of it
        let (w, h) = (640.0, 480.0);
        let k = Intr { fx: 500.0, fy: 505.0, cx: 322.0, cy: 236.0 };
        let r_s = Mat3::from_quat(Quat::from_rotation_y(0.4) * Quat::from_rotation_x(-0.3) * Quat::from_rotation_z(0.2));
        let t = vec3(0.3, 1.4, -0.2);
        let p = t + r_s * vec3(0.3, -0.2, 2.0);
        for rot in [90, 180, 270] {
            let s = project(r_s, t, k, p);
            let u = project(upright(r_s, rot), t, k.turned(w, h, rot), p);
            // where that sensor pixel lands in the upright picture
            let want = match rot {
                90 => vec2(h - 1.0 - s.y, s.x),
                180 => vec2(w - 1.0 - s.x, h - 1.0 - s.y),
                _ => vec2(s.y, w - 1.0 - s.x),
            };
            assert!(u.distance(want) < 1e-3, "{rot}: {u} vs {want}");
        }
    }

    #[test]
    fn frames_come_over_from_java() {
        let (w, h) = (64u32, 64u32);
        let mut b = vec![0u8; 128 + (w * h + 2 * (w / 2) * (h / 2)) as usize];
        let mut put = |o: usize, v: [u8; 4]| b[o..o + 4].copy_from_slice(&v);
        put(0, 0x4152_4331i32.to_le_bytes());
        put(4, (w as i32).to_le_bytes());
        put(8, (h as i32).to_le_bytes());
        put(12, 0i32.to_le_bytes());
        // looking straight ahead (−z), 1.5 m up
        for (o, v) in [(28, 1.5f32), (48, 1.0), (52, 50.0), (56, 50.0), (60, 32.0), (64, 32.0), (68, 0.0), (72, 0.4), (76, 1.0), (80, 1.0), (84, 1.0)] {
            put(o, v.to_le_bytes());
        }
        let f = parse_frame(&b, 1).unwrap();
        assert_eq!(f.floor, Some(0.0));
        assert!((f.pose.t.y - 1.5).abs() < 1e-6);
        // forward is −z, the picture's down is down
        assert!(f.pose.r.z_axis.distance(-Vec3::Z) < 1e-5);
        assert!(f.pose.r.y_axis.distance(-Vec3::Y) < 1e-5);
    }

    #[test]
    fn you_stand_on_your_spot_facing_the_bottle() {
        let mut ar = Ar::start(true);
        // your player's spot: the middle of the far end
        let home = vec3(0.0, 0.0, 6.45);
        for _ in 0..3 {
            ar.tick(1.0 / 30.0, home);
        }
        assert_eq!(ar.status, Status::Tracking);
        assert!(ar.tap());
        let (vp, pos, _) = ar.camera(360.0, 740.0).unwrap();
        // the camera is where you are: on your spot, at your phone's height
        assert!(vec2(pos.x - home.x, pos.z - home.z).length() < 0.3, "{pos}");
        assert!((pos.y - 1.45).abs() < 0.1);
        // the bottle is ahead, in the middle of the screen (side to side)
        let c = vp * glam::vec4(0.0, 0.0, 0.0, 1.0);
        assert!(c.w > 0.0 && (c.x / c.w).abs() < 0.2, "{c}");
        // the other team, further on, is further away
        assert!((vp * glam::vec4(0.0, 0.0, -6.45, 1.0)).w > c.w + 5.0);
        // put down, it stays put as you walk on
        let before = ar.ar_from_game().unwrap();
        for _ in 0..30 {
            ar.tick(1.0 / 30.0, home);
        }
        assert!(ar.ar_from_game().unwrap().abs_diff_eq(before, 1e-6));
    }

    #[test]
    fn your_next_thrower_comes_to_where_you_stand() {
        let mut ar = Ar::start(true);
        let home = vec3(0.0, 0.0, 6.45);
        for _ in 0..3 {
            ar.tick(1.0 / 30.0, home);
        }
        ar.tap();
        // the next throw is your player on the left: after a moment they stand where you do
        let left = vec3(-1.5, 0.0, 6.45);
        for _ in 0..90 {
            ar.follow_thrower(Some(left), 1.0 / 30.0);
        }
        let (_, pos, _) = ar.camera(360.0, 740.0).unwrap();
        assert!(vec2(pos.x - left.x, pos.z - left.z).length() < 0.3, "{pos}");
        // the other team's throw: it stays put
        let before = ar.shift;
        ar.follow_thrower(None, 1.0);
        assert!(ar.shift.distance(before) < 1e-4);
    }

    #[test]
    fn moved_by_hand_it_lands_on_the_table() {
        let mut ar = Ar::start(true);
        let home = vec3(0.0, 0.0, 6.45);
        for _ in 0..3 {
            ar.tick(1.0 / 30.0, home);
        }
        ar.tap();
        ar.edit();
        ar.pinch(0.05, 0.0);
        // drag from the bottle on screen to where the table is
        let (w, h) = (360.0, 740.0);
        let (vp, ..) = ar.camera(w, h).unwrap();
        let c = vp * glam::vec4(0.0, 0.0, 0.0, 1.0);
        let from = vec2((c.x / c.w * 0.5 + 0.5) * w, (0.5 - c.y / c.w * 0.5) * h);
        let table = vec3(-1.6, 0.75, -1.6);
        let p = ar.pose.unwrap();
        let tc = p.r.transpose() * (table - p.t);
        let k = ar.k_up;
        let s = (w / ar.up.x).max(h / ar.up.y);
        let to = (vec2(k.fx * tc.x / tc.z + k.cx, k.fy * tc.y / tc.z + k.cy) + Vec2::splat(0.5) - ar.up * 0.5) * s + vec2(w, h) * 0.5;
        ar.drag(w, h, from, to);
        let f = ar.field.unwrap();
        assert!((f.pos.y - 0.75).abs() < 1e-4, "on the table: {}", f.pos);
        assert!(vec2(f.pos.x - table.x, f.pos.z - table.z).length() < 0.05, "{}", f.pos);
        assert!(ar.tap());
        assert_eq!(ar.mode, Mode::Placed);
    }

    #[test]
    fn the_screen_shows_the_middle_of_the_picture() {
        let mut ar = Ar::start(true);
        ar.rot = 90;
        ar.up = vec2(4.0, 8.0);
        let m = ar.screen_to_image(4.0, 8.0);
        // the screen's top-right is the sensor's top-left, turned 90° clockwise
        let (sx, sy) = (m[0] + m[2], m[4] + m[6]);
        assert!(sx.abs() < 1e-5 && sy.abs() < 1e-5, "{sx} {sy}");
    }
}
