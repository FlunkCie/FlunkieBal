//! Turns the game state into draw instances: people (built from primitives and animated
//! procedurally), the Vondelpark set, the bottle, ball, beers, the referee's gaze and smoke.

use crate::game::{self, AMode, Game, Person, State, BR, H, R};
use crate::gfx::{inst, kind, DrawList, Mesh, SkinDraw};
use crate::body;
use crate::model::Model;
use glam::{vec3, Mat4, Quat, Vec3};
use std::f32::consts::PI;

/// sRGB hex → linear RGB.
pub fn hex(c: u32) -> [f32; 3] {
    let f = |v: u32| ((v & 255) as f32 / 255.0).powf(2.2);
    [f(c >> 16), f(c >> 8), f(c)]
}
pub fn t(x: f32, y: f32, z: f32) -> Mat4 {
    Mat4::from_translation(vec3(x, y, z))
}
pub fn s(x: f32, y: f32, z: f32) -> Mat4 {
    Mat4::from_scale(vec3(x, y, z))
}
pub fn su(v: f32) -> Mat4 {
    Mat4::from_scale(Vec3::splat(v))
}
pub fn rx(a: f32) -> Mat4 {
    Mat4::from_rotation_x(a)
}
pub fn ry(a: f32) -> Mat4 {
    Mat4::from_rotation_y(a)
}
pub fn rz(a: f32) -> Mat4 {
    Mat4::from_rotation_z(a)
}
pub fn lerp(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k.clamp(0.0, 1.0)
}

#[derive(Clone, Copy)]
pub struct Look {
    pub shirt: [f32; 3],
    pub skin: [f32; 3],
    pub hair: [f32; 3],
    pub shorts: [f32; 3],
    pub shoes: [f32; 3],
    pub socks: [f32; 3],
    pub cap: Option<[f32; 3]>,
    pub stripes: bool,
    pub hat: u8,
    /// body, build, hair and clothes
    pub wear: body::Wear,
    /// the beer they drink (`BEERS`)
    pub beer: u8,
    /// the ball they throw (`BALLS`)
    pub ball: u8,
}

const SKINS: [u32; 5] = [0xd9a98a, 0xc98e66, 0x9a6544, 0x6e4329, 0xe2b597];
const HAIRS: [u32; 6] = [0x2a1c13, 0x5a3a1e, 0xb08a4f, 0x1a1a1a, 0x7b4a2a, 0xd8c08a];
const PANTS: [u32; 5] = [0x2b3a57, 0x3c4c6e, 0x1f1f22, 0x4a4f3a, 0x55606e];
const SHOES: [u32; 5] = [0xeeeeee, 0x2a2a2a, 0x8a3a2a, 0xd8d0c0, 0x30507a];

pub fn player_look(team_color: [f32; 3], i: usize, n: usize) -> Look {
    // the three shirts of a team differ a touch, like the JavaScript version's teamShade
    let k = (i as f32 - 1.0) * 0.06;
    let shirt = [(team_color[0] * (1.0 + k)).min(1.0), (team_color[1] * (1.0 + k)).min(1.0), (team_color[2] * (1.0 + k)).min(1.0)];
    Look {
        shirt,
        skin: hex(SKINS[n % 5]),
        hair: hex(HAIRS[(n * 2 + 1) % 6]),
        shorts: hex(PANTS[n % 5]),
        shoes: hex(SHOES[(n + 2) % 5]),
        socks: hex(0xf0f0ea),
        cap: None,
        stripes: false,
        hat: 0,
        wear: body::Wear::random(&mut { let mut rng = game::Rng::new(n as u64 * 7919 + 3); move || rng.f() }),
        beer: (n % BEERS.len()) as u8,
        ball: 0,
    }
}
/// Someone the game puts on the pitch: anyone at all, from a seed (the same seed, the same person).
pub fn random_look(team_color: [f32; 3], seed: u64) -> Look {
    let mut rng = game::Rng::new(seed);
    let mut r = || rng.f();
    let pick = |r: &mut dyn FnMut() -> f32, n: usize| ((r() * n as f32) as usize).min(n - 1);
    use crate::save::{HAIR_OPTS, SHORTS_OPTS, SKIN_OPTS};
    let skin = hex(SKIN_OPTS[pick(&mut r, SKIN_OPTS.len())]);
    let hair = hex(HAIR_OPTS[pick(&mut r, HAIR_OPTS.len())]);
    let shorts = hex(SHORTS_OPTS[pick(&mut r, SHORTS_OPTS.len())]);
    // now and then one of the shop's hats
    let hat = if r() < 0.12 { crate::net::SHOP[pick(&mut r, crate::net::SHOP.len())].0 } else { 0 };
    let wear = body::Wear::random(&mut r);
    let beer = pick(&mut r, BEERS.len()) as u8;
    Look { shirt: team_color, skin, hair, shorts, shoes: hex(0x2a2a2a), socks: hex(0xf0f0ea), cap: None, stripes: false, hat, wear, beer, ball: 0 }
}
pub fn ref_look() -> Look {
    Look { shirt: hex(0xf4f4f0), skin: hex(0xc98e66), hair: hex(0x1a1a1a), shorts: hex(0x161616), shoes: hex(0x161616), socks: hex(0x161616), cap: Some(hex(0x111111)), stripes: true, hat: 0, wear: body::Wear { build: 3, ..body::Wear::starter(0) }, beer: 0, ball: 0 }
}

pub struct Rig {
    pub hand_r: Vec3,
    /// the middle of the right palm, where a bottle is held (a little past the wrist, `PALM`)
    pub palm: Vec3,
    /// where the middle of a ball held in that hand is
    pub ball: Vec3,
    pub hand_r_m: Mat4,
    pub mouth: Vec3,
    pub head: Mat4,
    pub feet: [Vec3; 2],
}

/// Draw one person (the skinned model) and return where their hand and mouth are.
pub fn person(dl: &mut DrawList, model: &Model, p: &Person, lk: &Look, draw: bool) -> Rig {
    use crate::anim::{ANKLE, HIP_X, STAND_HIP};
    use crate::model::Key;
    let mut o = p.vis.pose;
    // the poses are made for longer legs: heights and steps shrink with the legs, the feet keep under the
    // hip joints, and sitting the hips go on the crate whatever the legs do
    let rig = &model.rigs[lk.wear.rig().min(model.rigs.len() - 1)];
    let lg = rig.legs;
    let kv = lg.stand / STAND_HIP;
    o.hip *= kv;
    o.hip.y = lerp(o.hip.y, lg.seat, p.vis.w_sit);
    // bending down for the can: these long legs squat deeper and lean further to get there
    let sm = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    let c = p.vis.carry_t;
    let reach = sm(c / crate::anim::CAN_GRAB) * (1.0 - sm((c - crate::anim::CAN_GRAB) / 0.42));
    o.hip.y -= 0.16 * reach;
    o.hip.z -= 0.04 * reach;
    o.lean += 0.2 * reach;
    for f in o.foot.iter_mut() {
        let y = lg.ankle + (f.y - ANKLE) * kv;
        *f = *f * kv + vec3(f.x.signum() * (lg.hip_x - HIP_X * kv), 0.0, 0.0);
        f.y = y;
    }
    let q = |m: Mat4| Quat::from_mat4(&m).normalize();
    let mut j = [Quat::IDENTITY; crate::model::NKEYS];
    let pelvis = ry(o.pel_yaw) * rz(o.pel_roll);
    j[Key::Hips as usize] = q(pelvis);
    let spine = pelvis * rx(o.lean) * ry(o.twist) * rz(o.side);
    j[Key::Spine as usize] = q(spine);
    j[Key::Neck as usize] = q(spine * ry(o.head_yaw * 0.4));
    let head = spine * ry(o.head_yaw) * rx(o.head_pitch);
    j[Key::Head as usize] = q(head);
    for (ai, sd) in [(0usize, 1.0f32), (1, -1.0)] {
        let [fwd, out, elbow] = o.arm[ai];
        let sh = spine * rz(sd * out) * rx(-fwd);
        let el = sh * rx(-elbow);
        let (ks, ke, kw) = if ai == 0 { (Key::Sh1, Key::El1, Key::Wr1) } else { (Key::Sh0, Key::El0, Key::Wr0) };
        j[ks as usize] = q(sh);
        j[ke as usize] = q(el);
        j[kw as usize] = q(el);
    }
    // legs: two-bone IK from the hip joint to the foot target, so feet land on the ground
    let pinv = pelvis.inverse();
    for (li, sd) in [(0usize, 1.0f32), (1, -1.0)] {
        let hj = o.hip + pelvis.transform_vector3(vec3(sd * lg.hip_x, -lg.hip_drop, lg.hip_z));
        let vp = pinv.transform_vector3(o.foot[li] - hj);
        let abd = vp.x.atan2(-vp.y).clamp(-0.5, 0.5);
        let vy = -(vp.x * vp.x + vp.y * vp.y).sqrt();
        let (l1, l2) = (lg.thigh, lg.shin);
        let d = (vy * vy + vp.z * vp.z).sqrt().clamp(0.2, (l1 + l2) * 0.999);
        let down = vp.z.atan2(-vy);
        let a1 = ((l1 * l1 + d * d - l2 * l2) / (2.0 * l1 * d)).clamp(-1.0, 1.0).acos();
        let knee = PI - ((l1 * l1 + l2 * l2 - d * d) / (2.0 * l1 * l2)).clamp(-1.0, 1.0).acos();
        let hip = pelvis * rz(abd) * rx(-(down + a1));
        let kn = hip * rx(knee);
        let (kh, kk) = if li == 0 { (Key::Hip1, Key::Knee1) } else { (Key::Hip0, Key::Knee0) };
        j[kh as usize] = q(hip);
        j[kk as usize] = q(kn);
    }
    let root = t(p.pos.x, p.pos.y, p.pos.z) * ry(p.vis.yaw);
    // a build sizes the whole person, the pose with them
    let build = &body::BUILDS[lk.wear.build as usize % body::BUILDS.len()];
    let person_m = root * su(build.scale);
    let feet_q = q(ry(o.pel_yaw * 0.5));
    let mut posed = rig.pose(&j, o.hip, person_m, feet_q, build);
    // these bodies aren't built like the one the poses were made on: where the right hand has to be somewhere
    // (the can on the ground, the lips), the arm is bent to get it there
    let sip = p.vis.sip_k();
    // which way a palm faces, holding something: in towards the body and forward (the right hand is on −x)
    let palm_n = root.transform_vector3(vec3(0.8, 0.25, 0.55)).normalize();
    // drinking, the palm goes to where it holds the bottle with its neck at the lips: in front of the face
    // and up, the bottom tipped up (`sip_palm`); reaching, to the can on the ground; online, another
    // person's aim (`Vis::hand_to`: where their ball is, the palm under it)
    let want = if let Some(ball) = p.vis.hand_to {
        Some((ball - palm_n * BALL_OFF, 1.0))
    } else if sip >= reach && sip > 0.01 {
        Some((sip_palm(posed.head.transform_point3(body::MOUTH), root, lk.beer), sip))
    } else if reach > 0.01 {
        Some((person_m.transform_point3(CAN_AT / build.scale), reach))
    } else {
        None
    };
    if let Some((target, w)) = want {
        let [sh, el] = posed.arm_r;
        // the arm reaches for the wrist: the palm is a hand's width further on
        let target = target - (target - sh).normalize_or(Vec3::NEG_Y) * PALM;
        let goal = posed.hand_r.lerp(target, w);
        let (l1, l2) = (sh.distance(el), el.distance(posed.hand_r));
        let d = (goal - sh).clamp_length(0.05, (l1 + l2) * 0.999);
        let dl = d.length();
        let dn = d / dl;
        // the elbow goes down and out to the right
        let pole = root.transform_vector3(vec3(-0.6, -1.0, -0.3)).normalize();
        let perp = (pole - dn * pole.dot(dn)).normalize_or(Vec3::NEG_Y);
        let a = (l1 * l1 - l2 * l2 + dl * dl) / (2.0 * dl);
        let e = sh + dn * a + perp * (l1 * l1 - a * a).max(0.0).sqrt();
        let inv = Quat::from_mat4(&root).inverse();
        let down = Vec3::NEG_Y;
        let u1 = inv * (e - sh).normalize();
        let u2 = inv * (sh + d - e).normalize();
        j[Key::Sh0 as usize] = Quat::from_rotation_arc(down, u1);
        j[Key::El0 as usize] = Quat::from_rotation_arc(down, u2);
        j[Key::Wr0 as usize] = j[Key::El0 as usize];
        posed = rig.pose(&j, o.hip, person_m, feet_q, build);
    }
    if draw {
        // where they meet the ground, less light gets in
        dl.blend.push((Mesh::Quad, inst(t(p.pos.x, 0.012, p.pos.z) * rx(-PI * 0.5) * su(0.85 * build.scale), [0.0, 0.0, 0.0, 0.62], [kind::SOFT, 0.0, 0.0, 0.0])));
        let c = |v: [f32; 3]| [v[0], v[1], v[2], 1.0];
        dl.skinned.push(SkinDraw {
            bones: posed.joints,
            colors: [c(lk.shirt), c(lk.skin), c(lk.shorts), c(lk.shoes), c(lk.socks), c(lk.hair), c(lk.shoes), c(lk.socks)],
            stripe: if lk.stripes { model.stripe_f } else { 0.0 },
            parts: model.dress(lk.wear),
        });
        let hf = hat_frame(posed.head);
        if let Some(cap) = lk.cap {
            hat(dl, hf, 1, cap);
        } else if lk.hat > 0 {
            hat(dl, hf, lk.hat, [0.0; 3]);
        }
    }
    let mouth = posed.head.transform_point3(body::MOUTH);
    let hand_r_m = root * Mat4::from_translation(root.inverse().transform_point3(posed.hand_r)) * Mat4::from_quat(j[Key::Wr0 as usize]);
    let fore = (posed.hand_r - posed.arm_r[1]).normalize_or(Vec3::NEG_Y);
    let palm = posed.hand_r + fore * PALM;
    // a ball held sits on the palm, the fingers round it: out from the palm, square to the forearm
    let n = (palm_n - fore * palm_n.dot(fore)).normalize_or(palm_n);
    Rig { hand_r: posed.hand_r, palm, ball: palm + n * BALL_OFF, hand_r_m, mouth, head: posed.head, feet: posed.feet }
}

/// Where the can stands when someone bends down for it: at their feet, in front (person-local).
const CAN_AT: Vec3 = vec3(-0.06, 0.12, 0.4);
/// From the wrist to the middle of the palm.
pub const PALM: f32 = 0.065;
/// From the palm to the middle of a ball held in it (a little less than its radius: the fingers spread round it).
const BALL_OFF: f32 = BR * 0.85;
/// How far the bottom of a bottle at the lips is tipped up (radians above level, from the mouth out).
const SIP_TILT: f32 = 0.55;
/// Where the palm holds a beer while drinking from it: out from the mouth, forward and up, as far as the
/// neck is from the grip, so the neck is at the lips. `root`: the person's frame (forward is +z).
fn sip_palm(mouth: Vec3, root: Mat4, beer: u8) -> Vec3 {
    let fwd = root.transform_vector3(Vec3::Z).normalize_or(Vec3::Z);
    let (h, ..) = BEERS[beer as usize % BEERS.len()].shape.dims();
    mouth + (fwd * SIP_TILT.cos() + Vec3::Y * SIP_TILT.sin()) * (h - beer_grip(beer))
}
/// A beer in someone's right hand: upright in the palm (beside it, the fingers round it), and as it goes up
/// (`k`, 0…1) its neck to the lips, the bottom tipped up through the palm. Its base's frame.
pub fn held_bottle(palm: Vec3, mouth: Vec3, yaw: f32, beer: u8, k: f32) -> Mat4 {
    let (h, r, ..) = BEERS[beer as usize % BEERS.len()].shape.dims();
    let grip = beer_grip(beer);
    // in towards the body from the palm (the right hand is on their −x side)
    let inward = vec3(yaw.cos(), 0.0, -yaw.sin());
    let base_low = palm - Vec3::Y * grip + inward * (r + 0.01);
    let out = (palm - mouth).normalize_or(Vec3::Y);
    let base_up = mouth + out * h;
    let k = k.clamp(0.0, 1.0);
    let up = Vec3::Y.lerp(-out, k).normalize_or(Vec3::Y);
    Mat4::from_translation(base_low.lerp(base_up, k)) * Mat4::from_quat(Quat::from_rotation_arc(Vec3::Y, up))
}

/// Hats 1–5 are no longer worn (the faces have hats of their own; 1 is still the referee's cap); from 6 on
/// they're the shop's (`proto::SHOP`), bought with coins.
pub const HAT_NAMES: [&str; 11] = ["None", "Cap", "Bucket", "Shades", "Band", "Crown", "Beanie", "Party", "Top hat", "Viking", "Beer helmet"];

/// What's in the hand during an emote: a smoking cigarette, or a Buzzball on its way to the lips.
fn emote_prop(dl: &mut DrawList, p: &Person, rig: &Rig, cam: &Cam, seed: usize) {
    use crate::anim::{emote_lift, EMOTES, EMOTE_BUZZ, EMOTE_SMOKE};
    let (i, et) = (p.anim.emote - 1, p.anim.emote_t);
    let dur = EMOTES[i as usize % EMOTES.len()].2;
    // in the hand once the arm is on its way, gone again as it comes back
    if et < 0.15 || et > dur - 0.2 {
        return;
    }
    let lift = emote_lift(i, et);
    if i == EMOTE_SMOKE {
        let cig = rig.hand_r_m * t(0.0, -0.02, 0.04) * rx(PI * 0.5);
        dl.solid(Mesh::Cyl, cig * s(0.0048, 0.07, 0.0048), hex(0xf4f1ea));
        let tip = cig.transform_point3(vec3(0.0, 0.037, 0.0));
        dl.add.push((Mesh::Quad, inst(billboard(cam.pos, tip, 0.04 + 0.04 * lift), [1.0, 0.45, 0.12, 0.45 + 0.5 * lift], [kind::SOFT, 0.0, 0.0, 0.0])));
        // what he breathes out rises from his mouth, right after the drag
        let u = et % 2.6;
        if u > 1.0 {
            for k in 0..9 {
                let a = u - 1.0 - k as f32 * 0.07;
                if a > 0.0 && a < 1.5 {
                    let f = a / 1.5;
                    let seed = ((seed * 7 + k) as f32 * 0.618).fract();
                    let at = rig.mouth + vec3(0.05 * (a * 2.3 + k as f32).sin() * f, 0.3 * a - 0.04 * (1.0 - f), 0.05 * (a * 1.7 + k as f32 * 2.0).cos() * f);
                    dl.blend.push((Mesh::Quad, inst(billboard(cam.pos, at, 0.06 + 0.5 * f.sqrt()), [0.86, 0.86, 0.85, 0.42 * (1.0 - f).powf(1.5) * (a * 12.0).min(1.0)], [kind::PUFF, seed, f, 1.0])));
                }
            }
        }
    } else if i == EMOTE_BUZZ {
        let up = Vec3::Y.lerp((rig.mouth - rig.hand_r).normalize_or(Vec3::Y), lift).normalize_or(Vec3::Y);
        crate::arenas::buzz(dl, Mat4::from_translation(rig.hand_r - up * 0.05) * Mat4::from_quat(Quat::from_rotation_arc(Vec3::Y, up)), seed);
    }
}
/// Where a hat sits on a head: a frame at the hat line, sized so that a hat made for a head 21 cm wide fits.
pub fn hat_frame(head: Mat4) -> Mat4 {
    head * Mat4::from_translation(body::CRANIUM + vec3(0.0, 0.07, 0.03)) * su(body::CRANIUM_R * 0.9 / 0.106)
}
/// Hats sit on the hat frame (`hat_frame`, +Z forward).
pub fn hat(dl: &mut DrawList, m: Mat4, h: u8, tint: [f32; 3]) {
    match h {
        1 => {
            let c = if tint == [0.0; 3] { hex(0x1d3557) } else { tint };
            dl.solid(Mesh::Hemi, m * t(0.0, 0.0, -0.004) * s(0.104, 0.085, 0.112), c);
            dl.solid(Mesh::Cube, m * t(0.0, 0.006, 0.118) * rx(-0.12) * s(0.15, 0.012, 0.09), c);
        }
        2 => {
            let c = hex(0xb8a27a);
            dl.solid(Mesh::Cyl, m * t(0.0, 0.045, 0.0) * s(0.096, 0.085, 0.1), c);
            dl.solid(Mesh::Cone, m * t(0.0, 0.0, 0.0) * s(0.17, 0.03, 0.17), c);
        }
        3 => {
            let (lens, frame) = ([0.01, 0.01, 0.012], hex(0x222222));
            for sd in [-1.0f32, 1.0] {
                dl.push(Mesh::Cube, m * t(sd * 0.039, -0.042, 0.1) * ry(sd * 0.3) * s(0.054, 0.034, 0.01), [lens[0], lens[1], lens[2], 1.0], [kind::LIT, 0.0, 1.0, 0.0]);
                dl.solid(Mesh::Cube, m * t(sd * 0.1, -0.036, 0.03) * ry(sd * 0.1) * s(0.006, 0.008, 0.12), frame);
            }
            dl.solid(Mesh::Cube, m * t(0.0, -0.034, 0.108) * s(0.02, 0.006, 0.006), frame);
        }
        4 => {
            dl.solid(Mesh::Cyl, m * t(0.0, -0.012, 0.004) * s(0.1, 0.028, 0.112), hex(0xd43c3c));
            dl.solid(Mesh::Cyl, m * t(0.0, -0.012, 0.004) * s(0.101, 0.008, 0.113), hex(0xf2f2f2));
        }
        5 => {
            let gold = hex(0xe8b42a);
            dl.push(Mesh::Cyl, m * t(0.0, 0.02, 0.0) * s(0.078, 0.045, 0.078), [gold[0], gold[1], gold[2], 1.0], [kind::LIT, 0.15, 1.0, 0.0]);
            for i in 0..5 {
                let a = i as f32 / 5.0 * PI * 2.0;
                dl.push(Mesh::Cone, m * t(a.sin() * 0.072, 0.065, a.cos() * 0.072) * s(0.016, 0.05, 0.016), [gold[0], gold[1], gold[2], 1.0], [kind::LIT, 0.15, 1.0, 0.0]);
                dl.solid(Mesh::Sphere, m * t(a.sin() * 0.079, 0.02, a.cos() * 0.079) * su(0.009), hex(0xc8102e));
            }
        }
        6 => {
            // a knitted beanie with a pompom
            let c = hex(0xc8323c);
            dl.solid(Mesh::Hemi, m * t(0.0, -0.03, -0.004) * s(0.106, 0.11, 0.114), c);
            dl.solid(Mesh::Cyl, m * t(0.0, -0.035, -0.004) * s(0.108, 0.035, 0.116), hex(0xe8e2d0));
            dl.solid(Mesh::Sphere, m * t(0.0, 0.085, -0.004) * su(0.03), hex(0xe8e2d0));
        }
        7 => {
            // a striped party cone, worn at an angle
            let cone = m * t(0.02, 0.0, 0.0) * rz(-0.25);
            dl.solid(Mesh::Cone, cone * t(0.0, 0.1, 0.0) * s(0.07, 0.2, 0.07), hex(0x8a5ad0));
            dl.solid(Mesh::Cyl, cone * t(0.0, 0.07, 0.0) * s(0.05, 0.022, 0.05), hex(0xe8b02a));
            dl.solid(Mesh::Cyl, cone * t(0.0, 0.13, 0.0) * s(0.029, 0.018, 0.029), hex(0xe8b02a));
            dl.solid(Mesh::Sphere, cone * t(0.0, 0.205, 0.0) * su(0.018), hex(0xf2f2f2));
        }
        8 => {
            // a top hat: tall, black, with a band
            let black = hex(0x141414);
            dl.solid(Mesh::Cyl, m * t(0.0, 0.07, 0.0) * s(0.092, 0.15, 0.098), black);
            dl.solid(Mesh::Cyl, m * t(0.0, 0.0, 0.0) * s(0.16, 0.008, 0.17), black);
            dl.solid(Mesh::Cyl, m * t(0.0, 0.02, 0.0) * s(0.094, 0.022, 0.1), hex(0x7a1e24));
        }
        9 => {
            // a Viking helmet: iron cap, a rim and two horns
            let iron = hex(0x8a8f96);
            dl.push(Mesh::Hemi, m * t(0.0, -0.01, -0.004) * s(0.11, 0.1, 0.118), [iron[0], iron[1], iron[2], 1.0], [kind::LIT, 0.2, 1.0, 0.0]);
            dl.solid(Mesh::Cyl, m * t(0.0, -0.01, -0.004) * s(0.113, 0.02, 0.121), hex(0x6b4424));
            for sd in [-1.0f32, 1.0] {
                dl.solid(Mesh::Cone, m * t(sd * 0.13, 0.05, 0.0) * rz(-sd * 0.9) * s(0.026, 0.11, 0.026), hex(0xf0e6cc));
            }
        }
        10 => {
            // the beer helmet: two cans, and straws down to the mouth
            let c = hex(0xe8b02a);
            dl.solid(Mesh::Hemi, m * t(0.0, -0.004, -0.004) * s(0.106, 0.08, 0.114), c);
            for sd in [-1.0f32, 1.0] {
                let can = m * t(sd * 0.13, 0.03, 0.0) * rz(sd * 0.25) * rx(PI);
                dl.push(Mesh::Cyl, can * s(0.033, 0.12, 0.033), [0.82, 0.82, 0.86, 1.0], [kind::LIT, 0.3, 1.0, 0.0]);
                dl.solid(Mesh::Cyl, can * s(0.034, 0.06, 0.034), hex(0x2f86b8));
                dl.solid(Mesh::Cube, m * t(sd * 0.1, -0.07, 0.07) * ry(-sd * 0.6) * rx(0.9) * s(0.006, 0.16, 0.006), hex(0xd43c3c));
            }
        }
        _ => {}
    }
}

// ---------- props ----------
/// A beer crate with its open top showing: walls, handle slots and a dozen bottles. The opening is at +Y,
/// the bottom at y = 0; 40 by 30 cm and 30 cm high.
pub fn open_crate(dl: &mut DrawList, m: Mat4, col: [f32; 3]) {
    let dark = [col[0] * 0.55, col[1] * 0.55, col[2] * 0.55];
    const W: f32 = 0.018;
    dl.solid(Mesh::Cube, m * t(0.0, W * 0.5, 0.0) * s(0.4, W, 0.3), dark);
    for sd in [1.0f32, -1.0] {
        dl.solid(Mesh::Cube, m * t(sd * (0.2 - W * 0.5), 0.15, 0.0) * s(W, 0.3, 0.3), col);
        dl.solid(Mesh::Cube, m * t(0.0, 0.15, sd * (0.15 - W * 0.5)) * s(0.4, 0.3, W), col);
        dl.solid(Mesh::Cube, m * t(sd * 0.201, 0.24, 0.0) * s(0.004, 0.04, 0.12), dark);
    }
    // the bottles, necks up out of their slots, full and capped
    for ix in 0..4 {
        for iz in 0..3 {
            let (x, z) = ((ix as f32 - 1.5) * 0.088, (iz as f32 - 1.0) * 0.086);
            let b = m * t(x, W, z) * ry((ix * 3 + iz) as f32 * 1.3);
            glass(dl, Mesh::Beer, b, AMBER, 1, 0.86, BOTTLE_H, 0.0325);
            dl.push(Mesh::Cyl, b * t(0.0, 0.2455, 0.0) * s(0.0158, 0.006, 0.0158), [0.82, 0.74, 0.48, 1.0], [kind::LIT, 0.25, 0.0, 0.0]);
        }
    }
}
pub const BOTTLE_H: f32 = 0.25;
/// Amber glass, as beer comes in: what it lets through, and how much it shows when empty.
const AMBER: [f32; 4] = [0.62, 0.3, 0.08, 0.42];
/// Glass (or clear plastic) round what's in it (`kind::GLASS`): the far wall, then the near one. `fill` is how
/// full, along the bottle's own height `h` and radius `r` (base at the origin of `m`, up its y); the liquid's
/// surface stays level however the bottle leans (`liquid`: 1 beer, 2 water). Full of something, it casts a shadow.
#[allow(clippy::too_many_arguments)]
pub fn glass(dl: &mut DrawList, mesh: Mesh, m: Mat4, col: [f32; 4], liquid: u8, fill: f32, h: f32, r: f32) {
    let up = m.transform_vector3(Vec3::Y).normalize_or(Vec3::Y);
    let mid = m.transform_point3(vec3(0.0, h * 0.5, 0.0));
    // how high the bottle stands as it leans, and where in that the liquid comes to: about its volume
    let tall = h * up.y.abs() + 2.0 * r * (1.0 - up.y * up.y).max(0.0).sqrt();
    let level = if liquid == 0 { -1e3 } else { mid.y - tall * 0.5 + tall * fill.clamp(0.0, 1.0) };
    let shadow = if liquid != 0 && fill > 0.05 { 1.0 } else { 0.0 };
    dl.blend.push((mesh, inst(m, col, [kind::GLASS, level, 0.0, liquid as f32 + 4.0])));
    dl.blend.push((mesh, inst(m, col, [kind::GLASS, level, shadow, liquid as f32])));
}
/// The shape of a beer bottle.
#[derive(Clone, Copy, PartialEq)]
pub enum Shape {
    Longneck,
    Pijpje,
    Steinie,
    Beugel,
    /// a 33 cl can (`Mesh::Can`): opaque, painted all over
    Can,
    /// a round cocktail can, like a BuzzBallz: a ball with a band round it and a lid
    Ball,
}
impl Shape {
    pub fn mesh(self) -> Mesh {
        match self {
            Shape::Longneck => Mesh::Beer,
            Shape::Pijpje => Mesh::Pijpje,
            Shape::Steinie => Mesh::Steinie,
            Shape::Beugel => Mesh::Beugel,
            Shape::Can => Mesh::Can,
            Shape::Ball => Mesh::Sphere,
        }
    }
    /// height (to the top of the lip), the body's radius, the label (from, to), the neck's foil or label
    /// (middle, radius), where the hand holds it (from the base)
    pub fn dims(self) -> (f32, f32, (f32, f32), (f32, f32), f32) {
        match self {
            Shape::Longneck => (0.2445, 0.0325, (0.045, 0.135), (0.216, 0.0153), 0.125),
            Shape::Pijpje => (0.22, 0.029, (0.04, 0.112), (0.197, 0.0146), 0.11),
            Shape::Steinie => (0.185, 0.032, (0.03, 0.095), (0.165, 0.0163), 0.085),
            Shape::Beugel => (0.252, 0.0355, (0.05, 0.135), (0.0, 0.0), 0.12),
            Shape::Can => (0.115, 0.033, (0.012, 0.1), (0.0, 0.0), 0.06),
            Shape::Ball => (0.121, 0.052, (0.04, 0.064), (0.0, 0.0), 0.05),
        }
    }
}
/// One beer's bottle, as you'd know it across a park (no logos): shape, glass (what it lets through, and how
/// much it shows), the label, a band on it, the cap or the neck's foil.
pub struct BeerStyle {
    pub name: &'static str,
    pub shape: Shape,
    pub glass: [f32; 4],
    pub label: u32,
    pub band: u32,
    pub cap: u32,
}
const GREEN: [f32; 4] = [0.22, 0.58, 0.24, 0.4];
/// The beers you can pick (`Profile.beer`, online `Member.beer`): the big Dutch ones, and a few more. New
/// ones go at the end: the number is what's saved and sent.
/// The balls you can throw (profile sheet): a name, three colours for its picture, the level it unlocks at
/// (`save::UNLOCKS`). The shader's `ball_mat` draws them, in the same order; the number is what's saved and
/// sent, so new ones go at the end.
pub struct BallStyle {
    pub name: &'static str,
    pub cols: [u32; 3],
}
pub const BALLS: [BallStyle; 8] = [
    BallStyle { name: "Classic", cols: [0xf5bd1f, 0x1a4db3, 0xf2eddb] },
    BallStyle { name: "Beach", cols: [0xe6201a, 0xf2f2f2, 0x1a62e0] },
    BallStyle { name: "Sunset", cols: [0xff7320, 0xe6387f, 0x5c248f] },
    BallStyle { name: "Midnight", cols: [0x0b0b0d, 0x33ff73, 0x141417] },
    BallStyle { name: "Ice", cols: [0xf2f7ff, 0x8cccff, 0xd1ebff] },
    BallStyle { name: "Gold", cols: [0xffb338, 0xd99420, 0xffd88a] },
    BallStyle { name: "Basket", cols: [0xd95c17, 0x080808, 0xd95c17] },
    BallStyle { name: "Disco", cols: [0xd9d9e0, 0x8c8c99, 0xf5f5ff] },
];

pub const BEERS: [BeerStyle; 12] = [
    BeerStyle { name: "Heineken", shape: Shape::Longneck, glass: GREEN, label: 0x1d6b34, band: 0xc8102e, cap: 0x1d6b34 },
    BeerStyle { name: "Amstel", shape: Shape::Pijpje, glass: AMBER, label: 0xc0141c, band: 0xd8b45a, cap: 0xc0141c },
    BeerStyle { name: "Grolsch", shape: Shape::Beugel, glass: GREEN, label: 0x1f4f2c, band: 0xf2efe4, cap: 0xf4f2ec },
    BeerStyle { name: "Bavaria", shape: Shape::Pijpje, glass: GREEN, label: 0xeeeef0, band: 0x1f4a9a, cap: 0x1f4a9a },
    BeerStyle { name: "Hertog Jan", shape: Shape::Steinie, glass: AMBER, label: 0xe8dcb4, band: 0x8a1a1a, cap: 0xb8923a },
    BeerStyle { name: "Brand", shape: Shape::Pijpje, glass: AMBER, label: 0xf2eee4, band: 0xc41a1e, cap: 0xc41a1e },
    BeerStyle { name: "Dommelsch", shape: Shape::Pijpje, glass: AMBER, label: 0x1c2f63, band: 0xd8b45a, cap: 0xd8b45a },
    BeerStyle { name: "Gulpener", shape: Shape::Pijpje, glass: AMBER, label: 0x24452e, band: 0xc9a23a, cap: 0xc9a23a },
    BeerStyle { name: "Brouwers", shape: Shape::Pijpje, glass: AMBER, label: 0xf0e6cc, band: 0x1b3f8b, cap: 0x1b3f8b },
    BeerStyle { name: "BuzzBallz", shape: Shape::Ball, glass: AMBER, label: 0xff4fa3, band: 0x2ac4e0, cap: 0xc4c4c8 },
    BeerStyle { name: "Dors", shape: Shape::Can, glass: AMBER, label: 0xd4202a, band: 0xf2c230, cap: 0xc4c4c8 },
    BeerStyle { name: "Jupiler", shape: Shape::Steinie, glass: AMBER, label: 0xc8102e, band: 0xf2e6c8, cap: 0xc8102e },
];
/// A beer's bottle (`BEERS`), its base at the origin, `fill` of it left.
pub fn beer_bottle(dl: &mut DrawList, m: Mat4, beer: u8, fill: f32) {
    let b = &BEERS[beer as usize % BEERS.len()];
    let (h, r, (l0, l1), (ny, nr), _) = b.shape.dims();
    let (label, band, cap) = (hex(b.label), hex(b.band), hex(b.cap));
    let solid = |c: [f32; 3]| [c[0], c[1], c[2], 1.0];
    // cans: painted metal, nothing to see through
    match b.shape {
        Shape::Can => {
            dl.push(Mesh::Can, m, solid(label), [kind::LIT, 0.45, 1.0, 0.0]);
            dl.push(Mesh::Cyl, m * t(0.0, (l0 + l1) * 0.5, 0.0) * s(r * 1.004, (l1 - l0) * 0.18, r * 1.004), solid(band), [kind::LIT, 0.45, 0.0, 0.0]);
            dl.push(Mesh::Cyl, m * t(0.0, 0.1115, 0.0) * s(0.0268, 0.004, 0.0268), solid(cap), [kind::LIT, 0.6, 0.0, 0.0]);
            return;
        }
        Shape::Ball => {
            dl.push(Mesh::Sphere, m * t(0.0, r, 0.0) * su(r), solid(label), [kind::LIT, 0.08, 1.0, 0.0]);
            dl.push(Mesh::Cyl, m * t(0.0, r, 0.0) * s(r * 1.03, 0.018, r * 1.03), solid(band), [kind::LIT, 0.08, 0.0, 0.0]);
            dl.push(Mesh::Cyl, m * t(0.0, h - 0.009, 0.0) * s(0.021, 0.018, 0.021), solid(cap), [kind::LIT, 0.5, 0.0, 0.0]);
            return;
        }
        _ => {}
    }
    glass(dl, b.shape.mesh(), m, b.glass, if fill > 0.01 { 1 } else { 0 }, fill * 0.86, h, r);
    // the label (sitting clear of the glass's facets), and a band round it
    let lr = r * 1.04;
    dl.push(Mesh::Cyl, m * t(0.0, (l0 + l1) * 0.5, 0.0) * s(lr, l1 - l0, lr), solid(label), [kind::LIT, 0.0, 0.0, 0.0]);
    dl.push(Mesh::Cyl, m * t(0.0, l0 + (l1 - l0) * 0.22, 0.0) * s(lr * 1.003, (l1 - l0) * 0.12, lr * 1.003), solid(band), [kind::LIT, 0.0, 0.0, 0.0]);
    if nr > 0.0 {
        dl.push(Mesh::Cyl, m * t(0.0, ny, 0.0) * s(nr * 1.05, 0.016, nr * 1.05), solid(label), [kind::LIT, 0.0, 0.0, 0.0]);
    }
    if b.shape == Shape::Beugel {
        // the swing-top: a porcelain stopper with its red rubber, held down by a wire either side
        dl.push(Mesh::Hemi, m * t(0.0, h + 0.004, 0.0) * s(0.0175, 0.014, 0.0175), solid(cap), [kind::LIT, 0.35, 0.0, 0.0]);
        dl.solid(Mesh::Cyl, m * t(0.0, h + 0.002, 0.0) * s(0.0185, 0.004, 0.0185), hex(0xc0281e));
        for sd in [-1.0f32, 1.0] {
            dl.solid(Mesh::Cyl, m * t(sd * 0.021, h - 0.014, 0.0) * rz(sd * 0.12) * s(0.0012, 0.04, 0.0012), [0.55, 0.55, 0.55]);
        }
    } else {
        // the crown cap
        dl.push(Mesh::Cyl, m * t(0.0, h + 0.002, 0.0) * s(0.0158, 0.006, 0.0158), solid(cap), [kind::LIT, 0.3, 0.0, 0.0]);
    }
}
/// Where the hand holds a beer's bottle, up from its base.
pub fn beer_grip(beer: u8) -> f32 {
    BEERS[beer as usize % BEERS.len()].shape.dims().4
}
/// A half-litre of beer, full.
pub fn bottle(dl: &mut DrawList, m: Mat4, label: [f32; 3]) {
    bottle_fill(dl, m, label, 1.0);
}
/// A half-litre beer bottle, its base at the origin, `fill` of it left: amber glass, a paper label round the
/// body and one on the neck, a crown cap.
pub fn bottle_fill(dl: &mut DrawList, m: Mat4, label: [f32; 3], fill: f32) {
    // a full bottle is full up into the neck
    glass(dl, Mesh::Beer, m, AMBER, if fill > 0.01 { 1 } else { 0 }, fill * 0.86, BOTTLE_H, 0.0325);
    dl.push(Mesh::Cyl, m * t(0.0, 0.09, 0.0) * s(0.0338, 0.085, 0.0338), [label[0], label[1], label[2], 1.0], [kind::LIT, 0.0, 0.0, 0.0]);
    dl.push(Mesh::Cyl, m * t(0.0, 0.054, 0.0) * s(0.034, 0.007, 0.034), [0.86, 0.74, 0.36, 1.0], [kind::LIT, 0.0, 0.0, 0.0]);
    dl.push(Mesh::Cyl, m * t(0.0, 0.216, 0.0) * s(0.0153, 0.014, 0.0153), [label[0], label[1], label[2], 1.0], [kind::LIT, 0.0, 0.0, 0.0]);
    dl.push(Mesh::Cyl, m * t(0.0, 0.2455, 0.0) * s(0.0158, 0.006, 0.0158), [0.82, 0.74, 0.48, 1.0], [kind::LIT, 0.25, 0.0, 0.0]);
}

/// One of the park's plants or stones (`nature::MODELS`), standing at `at`, turned and sized; `tint` multiplies
/// its colours; `far`: drawn up to this far from the camera (0: always).
pub fn plant(dl: &mut DrawList, name: &str, at: Vec3, yaw: f32, size: f32, tint: [f32; 3], far: f32, shadow: bool, seed: f32) {
    let m = Mat4::from_translation(at) * ry(yaw) * su(size);
    dl.nature.push((crate::nature::id(name), inst(m, [tint[0], tint[1], tint[2], 1.0], [0.0, far, shadow as u8 as f32, seed])));
}
/// The kit's trees' heights, to size them by (`tools/nature.py` prints them).
const TREES: [(&str, f32); 5] = [("CommonTree_1", 7.26), ("CommonTree_2", 7.64), ("CommonTree_3", 9.43), ("CommonTree_4", 9.44), ("CommonTree_5", 7.01)];

/// A tree about `h` metres up to where its crown starts (the crown goes some way above that): one of the kit's
/// common trees, tinted a little towards `green`.
pub fn tree(dl: &mut DrawList, rng: &mut game::Rng, at: Vec3, h: f32, _trunk: f32, green: [f32; 3]) {
    let (name, mh) = TREES[(rng.f() * TREES.len() as f32) as usize % TREES.len()];
    let size = (h + 3.2) / mh * (0.9 + rng.f() * 0.2);
    let g = (green[0] + green[1] + green[2]).max(0.01) / 3.0;
    let tint = [0.85 + 0.15 * green[0] / g, 0.85 + 0.15 * green[1] / g, 0.85 + 0.15 * green[2] / g].map(|c| c * (0.9 + rng.f() * 0.15));
    plant(dl, name, at, rng.f() * PI * 2.0, size, tint, 0.0, true, rng.f() * 10.0);
}
/// A bush about `sc` metres across: the kit's, sometimes in flower.
pub fn bush(dl: &mut DrawList, rng: &mut game::Rng, at: Vec3, sc: f32, _green: [f32; 3]) {
    let name = if rng.f() < 0.35 { "Bush_Common_Flowers" } else { "Bush_Common" };
    let k = 0.9 + rng.f() * 0.2;
    plant(dl, name, at, rng.f() * PI * 2.0, sc * 1.05, [k, k, k * 0.95], 0.0, true, rng.f() * 10.0);
}

/// Everything that never moves: sky, lawn, trees, paths, pond, benches.
pub fn build_env() -> DrawList {
    let mut dl = DrawList::default();
    let mut rng = game::Rng::new(1234);
    dl.push(Mesh::Sphere, su(220.0), [1.0; 4], [kind::SKY, 0.0, 0.0, 0.0]);
    dl.push(Mesh::Plane, t(0.0, 0.0, 0.0) * s(260.0, 1.0, 260.0), [1.0; 4], [kind::GRASS, 0.0, 0.0, 0.0]);
    // (the long path is painted into the lawn itself, see the lawn shader)
    let path = hex(0xb9a27e);
    for i in 0..10 {
        let x = -8.0 + i as f32 * 7.0;
        dl.push(Mesh::Cube, t(x, 0.005, 19.0 + (x * 0.09).sin() * 1.5) * s(7.3, 0.01, 2.2), [path[0], path[1], path[2], 1.0], [kind::LIT, 0.0, 0.0, 0.0]);
    }
    // the pond
    dl.push(Mesh::Disc, t(20.0, 0.012, -22.0) * s(11.0, 1.0, 7.0), [0.10, 0.20, 0.22, 1.0], [kind::WATER, 0.0, 0.0, 0.0]);
    dl.push(Mesh::Disc, t(20.0, 0.008, -22.0) * s(11.6, 1.0, 7.6), [0.33, 0.29, 0.2, 1.0], [kind::LIT, 0.0, 0.0, 0.0]);
    // (the blades growing on the lawn are made up on the GPU round the camera, see `gfx`)
    // trees, kept clear of the pitch and the paths
    let greens = [hex(0x2c5419), hex(0x3a6220), hex(0x284c1c), hex(0x456e24), hex(0x557024)];
    let mut placed = 0;
    let mut tries = 0;
    while placed < 64 && tries < 1200 {
        tries += 1;
        let ang = rng.f() * PI * 2.0;
        let r = 13.0 + rng.f() * rng.f() * 58.0;
        let (x, z) = (ang.sin() * r, ang.cos() * r);
        let px = -11.5 + (z * 0.07).sin() * 3.0;
        if (x - px).abs() < 2.8 || ((z - 19.0).abs() < 2.2 && x > -12.0) || ((x - 20.0) / 12.5).powi(2) + ((z + 22.0) / 8.5).powi(2) < 1.0 {
            continue;
        }
        placed += 1;
        let h = 3.2 + rng.f() * 2.8;
        let tr = 0.17 + rng.f() * 0.12;
        let g = greens[(rng.f() * 5.0) as usize % 5];
        tree(&mut dl, &mut rng, vec3(x, 0.0, z), h, tr, g);
    }
    // a few old giants far out
    for k in 0..4 {
        let ang = 0.6 + k as f32 * 1.6 + rng.f() * 0.4;
        let r = 44.0 + rng.f() * 14.0;
        plant(&mut dl, if k % 2 == 0 { "TwistedTree_1" } else { "TwistedTree_3" }, vec3(ang.sin() * r, 0.0, ang.cos() * r), rng.f() * 6.3, 0.75 + rng.f() * 0.2, [1.0; 3], 0.0, true, rng.f() * 10.0);
    }
    // bushes along the edges
    for _ in 0..70 {
        let ang = rng.f() * PI * 2.0;
        let r = 12.5 + rng.f() * 38.0;
        let (x, z) = (ang.sin() * r, ang.cos() * r);
        if (x + 11.5 - (z * 0.07).sin() * 3.0).abs() < 2.6 {
            continue;
        }
        let sc = 0.6 + rng.f() * 0.7;
        let g = greens[(rng.f() * 5.0) as usize % 5];
        bush(&mut dl, &mut rng, vec3(x, 0.0, z), sc, g);
    }
    // the undergrowth: grass in clumps, ferns and mushrooms under the trees, flowers, clover and stones; not on
    // the pitch, the path or in the pond (the lawn's own blades grow everywhere, see `gfx`)
    let free = |x: f32, z: f32| {
        let px = -11.5 + (z * 0.07).sin() * 3.0;
        !((x.abs() < 9.5 && z.abs() < 12.5) || (x - px).abs() < 2.2 || ((z - 19.0).abs() < 1.9 && x > -12.0) || ((x - 20.0) / 11.8).powi(2) + ((z + 22.0) / 7.8).powi(2) < 1.0)
    };
    let grasses = ["Grass_Common_Short", "Grass_Common_Tall", "Grass_Wispy_Short", "Grass_Wispy_Tall"];
    let mut n = 0;
    while n < 1400 {
        let ang = rng.f() * PI * 2.0;
        let r = 9.0 + rng.f() * 52.0;
        let (x, z) = (ang.sin() * r, ang.cos() * r);
        if !free(x, z) {
            continue;
        }
        n += 1;
        let g = 0.85 + rng.f() * 0.25;
        plant(&mut dl, grasses[(rng.f() * 4.0) as usize % 4], vec3(x, 0.0, z), rng.f() * 6.3, 0.28 + rng.f() * 0.18, [g, g, g * 0.9], 32.0, false, rng.f() * 10.0);
    }
    for _ in 0..110 {
        let ang = rng.f() * PI * 2.0;
        let r = 10.5 + rng.f() * 26.0;
        let (x, z) = (ang.sin() * r, ang.cos() * r);
        if !free(x, z) {
            continue;
        }
        let what = ["Flower_3_Group", "Flower_4_Group", "Clover_1", "Clover_2", "Plant_1", "Plant_7"][(rng.f() * 6.0) as usize % 6];
        plant(&mut dl, what, vec3(x, 0.0, z), rng.f() * 6.3, 0.22 + rng.f() * 0.1, [1.0; 3], 30.0, false, rng.f() * 10.0);
    }
    for _ in 0..40 {
        let ang = rng.f() * PI * 2.0;
        let r = 12.0 + rng.f() * 34.0;
        let (x, z) = (ang.sin() * r, ang.cos() * r);
        if !free(x, z) {
            continue;
        }
        let what = ["Fern_1", "Fern_1", "Mushroom_Common"][(rng.f() * 3.0) as usize % 3];
        plant(&mut dl, what, vec3(x, 0.0, z), rng.f() * 6.3, if what == "Fern_1" { 0.5 + rng.f() * 0.3 } else { 0.35 + rng.f() * 0.2 }, [1.0; 3], 30.0, false, rng.f() * 10.0);
    }
    for _ in 0..30 {
        let ang = rng.f() * PI * 2.0;
        let r = 11.0 + rng.f() * 34.0;
        let (x, z) = (ang.sin() * r, ang.cos() * r);
        if !free(x, z) {
            continue;
        }
        let k = rng.f();
        let (what, size) = if k < 0.3 { (["Rock_Medium_1", "Rock_Medium_2", "Rock_Medium_3"][(rng.f() * 3.0) as usize % 3], 0.18 + rng.f() * 0.25) } else { (["Pebble_Round_1", "Pebble_Round_2", "Pebble_Round_3"][(rng.f() * 3.0) as usize % 3], 0.8 + rng.f() * 0.8) };
        plant(&mut dl, what, vec3(x, 0.0, z), rng.f() * 6.3, size, [1.0; 3], 40.0, k < 0.3, rng.f() * 10.0);
    }
    // stones along the path's edges
    for k in 0..60 {
        let z = -55.0 + k as f32 * 1.9 + rng.f();
        let side = if k % 2 == 0 { 1.0 } else { -1.0 };
        let x = -11.5 + (z * 0.07).sin() * 3.0 + side * (1.65 + rng.f() * 0.3);
        plant(&mut dl, ["Pebble_Round_1", "Pebble_Round_2", "Pebble_Round_3"][k % 3], vec3(x, 0.0, z), rng.f() * 6.3, 0.6 + rng.f() * 0.5, [1.0; 3], 30.0, false, 0.0);
    }
    // what people leave in a park: bikes against the trees, a blanket and a bag
    for k in 0..7 {
        let ang = 0.7 + k as f32 * 0.9;
        let r = 13.0 + (k as f32 * 1.7).sin().abs() * 9.0;
        let m = t(ang.sin() * r, 0.0, ang.cos() * r) * ry(ang * 2.3);
        let c = [hex(0x202226), hex(0x8a2020), hex(0x2a4a6a)][k % 3];
        for x in [-0.5f32, 0.5] {
            dl.solid(Mesh::Cyl, m * t(x, 0.33, 0.0) * rx(PI * 0.5) * s(0.33, 0.02, 0.33), hex(0x141416));
        }
        dl.solid(Mesh::Cube, m * t(0.0, 0.55, 0.0) * s(0.95, 0.03, 0.03), c);
        dl.solid(Mesh::Cube, m * t(-0.2, 0.42, 0.0) * rz(0.9) * s(0.5, 0.03, 0.03), c);
        dl.solid(Mesh::Cube, m * t(-0.25, 0.8, 0.0) * s(0.2, 0.05, 0.1), hex(0x1a1a1a));
        dl.solid(Mesh::Cube, m * t(0.45, 0.82, 0.0) * s(0.04, 0.03, 0.46), hex(0x8a8f94));
    }
    for (k, (x, z)) in [(14.0f32, 10.0f32), (-6.0, -18.5), (15.0, -9.0)].iter().enumerate() {
        let c = [hex(0xb8483a), hex(0x3a6ab8), hex(0xd8b04a)][k];
        dl.push(Mesh::Cube, t(*x, 0.01, *z) * ry(*x) * s(1.8, 0.012, 1.4), [c[0], c[1], c[2], 1.0], [kind::LIT, 0.0, 0.0, 0.0]);
        open_crate(&mut dl, t(*x + 0.5, 0.0, *z + 0.3) * ry(*x), hex(0xc0392b));
    }
    // benches and lamp posts by the path
    for (i, z) in [-14.0f32, 3.0, 26.0].iter().enumerate() {
        let x = -11.5 + (z * 0.07).sin() * 3.0 + 2.0;
        let m = t(x, 0.0, *z) * ry(PI * 0.5 + (z * 0.07).cos() * 0.2);
        let wood = hex(0x7a5636);
        dl.solid(Mesh::Cube, m * t(0.0, 0.45, 0.0) * s(1.6, 0.05, 0.42), wood);
        dl.solid(Mesh::Cube, m * t(0.0, 0.75, -0.2) * rx(-0.15) * s(1.6, 0.32, 0.05), wood);
        for sd in [-0.7f32, 0.7] {
            dl.solid(Mesh::Cube, m * t(sd, 0.22, 0.0) * s(0.06, 0.45, 0.4), hex(0x2b2d2c));
        }
        let lx = x + 1.3;
        let lz = z + 3.0 + i as f32;
        dl.solid(Mesh::Cyl, t(lx, 1.7, lz) * s(0.05, 3.4, 0.05), hex(0x263328));
        dl.push(Mesh::Sphere, t(lx, 3.45, lz) * su(0.16), [1.0, 0.92, 0.75, 1.0], [kind::LIT, 0.6, 1.0, 0.0]);
    }
    // each team's stash behind their line: crates and a cooler
    for sd in [1.0f32, -1.0] {
        let z = sd * (game::LINE + 2.3);
        open_crate(&mut dl, t(3.3, 0.0, z) * ry(0.3 * sd), hex(if sd > 0.0 { 0xd9a826 } else { 0x2a6fa8 }));
        open_crate(&mut dl, t(3.25, 0.3, z) * ry(0.1 * sd), hex(0xc0392b));
        dl.solid(Mesh::Cube, t(-3.4, 0.16, z) * s(0.5, 0.32, 0.34), hex(0xe8e2d0));
        dl.solid(Mesh::Cube, t(-3.4, 0.335, z) * s(0.52, 0.04, 0.36), hex(if sd > 0.0 { 0xd43c3c } else { 0x2f86b8 }));
    }
    dl
}

// ---------- camera ----------
#[derive(Clone, Copy)]
pub struct Cam {
    pub pos: Vec3,
    pub look: Vec3,
    pub fov: f32,
    pub aspect: f32,
    /// AR: the phone's own camera (`ar::Ar::camera`), which rolls and has the lens's own centre
    pub vp: Option<Mat4>,
}
impl Cam {
    pub fn view_proj(&self) -> Mat4 {
        if let Some(vp) = self.vp {
            return vp;
        }
        Mat4::perspective_infinite_reverse_rh(self.fov, self.aspect, 0.05) * Mat4::look_at_rh(self.pos, self.look, Vec3::Y)
    }
    /// The point `depth` metres from the camera under screen position (x, y) in 0..1.
    pub fn screen_to_world(&self, x: f32, y: f32, depth: f32) -> Vec3 {
        let inv = self.view_proj().inverse();
        let p = inv.project_point3(vec3(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.5));
        self.pos + (p - self.pos).normalize() * depth
    }
    pub fn world_to_screen(&self, p: Vec3) -> Option<(f32, f32)> {
        let c = self.view_proj() * p.extend(1.0);
        if c.w <= 0.0 {
            return None;
        }
        Some((c.x / c.w * 0.5 + 0.5, 0.5 - c.y / c.w * 0.5))
    }
}

/// AR: what the match stands on is your own floor: invisible but for the shadows that fall on it, and the
/// throwing lines chalked on it.
pub fn ar_ground(dl: &mut DrawList) {
    dl.blend.push((Mesh::Plane, crate::gfx::inst(t(0.0, 0.002, 0.0) * s(32.0, 1.0, 32.0), [0.0, 0.0, 0.0, 0.62], [kind::CATCHER, 0.0, 0.0, 0.0])));
    for z in [-game::LINE, game::LINE] {
        dl.push(Mesh::Plane, t(0.0, 0.006, z) * s(4.6, 1.0, 0.07), [0.92, 0.92, 0.88, 1.0], [kind::LIT, 0.0, 0.0, 0.0]);
    }
}

pub fn billboard(cam: Vec3, p: Vec3, size: f32) -> Mat4 {
    let f = (cam - p).normalize_or_zero();
    let r = Vec3::Y.cross(f).normalize_or(Vec3::X);
    let u = f.cross(r);
    Mat4::from_cols((r * size).extend(0.0), (u * size).extend(0.0), f.extend(0.0), p.extend(1.0))
}

pub struct SceneOpts {
    pub looks: [[Look; 3]; 2],
    pub drill: Option<game::Drill>,
    pub aim_ball: Option<Vec3>,
    pub aim_spin: f32,
    /// the spin on the ball being aimed (`app::Flick::spin`)
    pub curve_spin: f32,
    pub ring_r: Option<f32>,
    pub hide_thrower: bool,
    pub trail: bool,
    /// cinematic: no game markings in the world (the referee's gaze)
    pub clean: bool,
}

pub struct SceneOut {
    pub ref_mouth: Vec3,
    pub ref_tip: Vec3,
    pub heads: [[Vec3; 3]; 2],
}

const RING_C: [u32; 4] = [0, 0xff8a3d, 0xffd23f, 0x6fdc6f];

pub fn build(dl: &mut DrawList, model: &Model, g: &Game, cam: &Cam, o: &SceneOpts) -> SceneOut {
    let (ref_mouth, ref_tip, heads) = build_people(dl, model, g, cam, o);
    build_props(dl, g, cam, o);
    SceneOut { ref_mouth, ref_tip, heads }
}

fn build_people(dl: &mut DrawList, model: &Model, g: &Game, cam: &Cam, o: &SceneOpts) -> (Vec3, Vec3, [[Vec3; 3]; 2]) {
    // people
    let mut hand_of = [[Vec3::ZERO; 3]; 2];
    let mut mouth_of = [[Vec3::ZERO; 3]; 2];
    let mut ball_of = [[Vec3::ZERO; 3]; 2];
    let mut heads = [[Vec3::ZERO; 3]; 2];
    // a drill shows only what it needs: your player (the one throwing, each throw from the next spot; in
    // the running drill also one thrower)
    let keep = |ti: usize, i: usize| match o.drill {
        None => true,
        Some(game::Drill::Run) => i == 0,
        Some(game::Drill::Throw) => ti == 0 && i == g.thrown_by.map_or(g.teams[0].idx, |t| t.1),
        Some(_) => ti == 0 && i == 0,
    };
    for ti in 0..2 {
        let tm = &g.teams[ti];
        for i in 0..3 {
            let p = &tm.players[i];
            let near = vec3(cam.pos.x - p.pos.x, 0.0, cam.pos.z - p.pos.z).length() < 0.75;
            let hidden = near || (o.hide_thrower && g.turn == ti && tm.idx == i) || !keep(ti, i);
            let lk = o.looks[ti][i];
            let rig = person(dl, model, p, &lk, p.visible && !hidden);
            hand_of[ti][i] = rig.palm;
            mouth_of[ti][i] = rig.mouth;
            ball_of[ti][i] = rig.ball;
            heads[ti][i] = rig.head.transform_point3(body::CRANIUM + vec3(0.0, body::CRANIUM_R + 0.1, 0.0));
            if p.anim.emote > 0 && p.visible && !hidden {
                emote_prop(dl, p, &rig, cam, ti * 3 + i);
            }
        }
    }
    let show_ref = o.drill.is_none();
    let mut scratch = DrawList::default();
    let rr = person(if show_ref { &mut *dl } else { &mut scratch }, model, &g.referee, &ref_look(), true);
    let dl: &mut DrawList = if show_ref { dl } else { &mut scratch };
    // the referee's crate and cigarette
    // stood on a short end under his seat: the long side runs up, the opening faces where he faces
    let face = game::ref_face();
    let seat = game::REF_POS + vec3(face.sin(), 0.0, face.cos()) * crate::anim::SEAT_Z;
    open_crate(dl, t(seat.x, 0.0, seat.z) * ry(face) * t(0.0, 0.2, -0.15) * Mat4::from_mat3(glam::Mat3::from_cols(Vec3::Y, Vec3::Z, Vec3::X)), hex(0xe2b22a));
    let cig = rr.hand_r_m * t(0.0, -0.02, 0.04) * rx(PI * 0.5);
    let tip = cig.transform_point3(vec3(0.0, 0.037, 0.0));
    if let (true, Some((bt, _))) = (g.ref_hold, g.ref_bottle) {
        // the Strafbier, from the crate to the player: no cigarette in that hand now
        let (ti, i) = g.ref_bottle.unwrap_or((bt, 0));
        beer_bottle(dl, held_bottle(rr.palm, rr.mouth, g.referee.vis.yaw, o.looks[ti][i.min(2)].beer, 0.0), o.looks[ti][i.min(2)].beer, 1.0);
    } else {
        dl.solid(Mesh::Cyl, cig * s(0.0048, 0.07, 0.0048), hex(0xf4f1ea));
        let glow = if g.referee.anim.drag() { 0.95 } else { 0.45 } + (g.clock * 9.3).sin() * 0.08;
        dl.add.push((Mesh::Quad, inst(billboard(cam.pos, tip, if g.referee.anim.drag() { 0.085 } else { 0.055 }), [1.0, 0.45, 0.12, glow], [kind::SOFT, 0.0, 0.0, 0.0])));
        dl.push(Mesh::Sphere, t(tip.x, tip.y, tip.z) * su(0.006), [1.0, 0.35, 0.08, 1.0], [kind::UNLIT, 0.0, 0.0, 0.0]);
    }
    let _ = &hand_of;
    HANDS.with(|h| *h.borrow_mut() = (hand_of, mouth_of, ball_of));
    (rr.mouth, tip, heads)
}

thread_local! {
    /// per player: the palm, the mouth, a ball held (`Rig`)
    static HANDS: std::cell::RefCell<([[Vec3; 3]; 2], [[Vec3; 3]; 2], [[Vec3; 3]; 2])> = const { std::cell::RefCell::new(([[Vec3::ZERO; 3]; 2], [[Vec3::ZERO; 3]; 2], [[Vec3::ZERO; 3]; 2])) };
}

fn build_props(dl: &mut DrawList, g: &Game, cam: &Cam, o: &SceneOpts) {
    let (hand_of, mouth_of, ball_of) = HANDS.with(|h| *h.borrow());
    let drink_only = o.drill == Some(game::Drill::Drink);

    // bottle: a 1.5 L PET bottle with some water in it, tipping about its base edge
    let td = g.tip_dir;
    let axis = vec3(td.z, 0.0, -td.x).normalize_or(Vec3::X);
    let pivot = td * R;
    let bm = Mat4::from_translation(pivot) * Mat4::from_quat(Quat::from_axis_angle(axis, g.theta)) * Mat4::from_translation(-pivot);
    // clear plastic you can see the water through (it stays level as the bottle tips), a label, a blue cap
    glass(dl, Mesh::Pet, bm, [0.9, 0.96, 1.0, 0.14], 2, 0.3, H, R);
    dl.solid(Mesh::Cyl, bm * t(0.0, H - 0.003, 0.0) * s(0.016, 0.014, 0.016), hex(0x1f6fd1));
    dl.push(Mesh::Cyl, bm * t(0.0, 0.135, 0.0) * s(R * 1.035, 0.055, R * 1.035), [0.85, 0.2, 0.15, 1.0], [kind::LIT, 0.0, 1.0, 0.0]);

    // ball
    let mut ball = g.ball;
    // in the thrower's hand, also your own while the kick-off holds and you can't aim yet
    let kick = (g.kickoff > 0.0 && matches!(g.state, State::Aim | State::CpuAim)).then(|| (g.turn, g.teams[g.turn].idx));
    if let Some((ti, i)) = g.holder.or(kick) {
        if !g.ball_free {
            ball = ball_of[ti][i];
        }
    }
    // whose ball it is: who threw it, or who's about to
    let (bt, bi) = g.thrown_by.or(g.holder).unwrap_or((g.turn, g.teams[g.turn].idx));
    let style = o.looks[bt][bi].ball % BALLS.len() as u8;
    let mut rot = g.ball_rot;
    if let Some(b) = o.aim_ball {
        ball = b;
        rot = Quat::from_rotation_z(-o.aim_spin);
    }
    if !drink_only {
    let sp = o.curve_spin.abs();
    let em = if sp >= crate::app::SPIN_CURVE { 0.2 + 0.25 * sp } else if g.ball_curve != 0.0 && g.ball_free { 0.25 } else { 0.0 };
    dl.push(Mesh::Sphere, Mat4::from_translation(ball) * Mat4::from_quat(rot) * su(BR), [0.55, 0.35, 0.0, 1.0], [kind::BALL, em, 1.0, style as f32]);
    }

    // beers: at their feet, in hand while sipping, knocked over where the ball hit them
    for ti in 0..2 {
        let tm = &g.teams[ti];
        for i in 0..3 {
            if o.drill.is_some() && !(drink_only && ti == 0 && i == 0) {
                continue;
            }
            let p = &tm.players[i];
            let v = tm.beers[i];
            // a finished beer leaves the pitch: it only stays in the hand for the last swallow
            let finishing = v <= 0.0 && p.visible && p.vis.w_sip > 0.02;
            if v <= 0.0 && !finishing {
                continue;
            }
            let mut n = ((v - 1e-6).ceil().max(1.0) as usize).min(4);
            // the Strafbier the referee hasn't brought yet
            if g.ref_bottle == Some((ti, i)) && n > 1 {
                n -= 1;
            }
            let sip = p.anim.sip && p.visible;
            let beer = o.looks[ti][i].beer;
            // what's left in the one being drunk (the first); the others are full
            let left = if v <= 0.0 { 0.0 } else { let f = v - (v - 1e-6).floor(); if f <= 1e-6 { 1.0 } else { f.min(1.0) } };
            for k in 0..n {
                let fill = if k == 0 { left } else { 1.0 };
                if let Some((_, d)) = g.knocked.iter().find(|(key, _)| *key == (ti, i, k)) {
                    let cp = tm.can_pos(i, k);
                    let dir = vec3(d[0], 0.0, d[1]).normalize_or(Vec3::X);
                    let q = Quat::from_rotation_arc(Vec3::Y, dir);
                    // knocked over: most of it has run out on the grass
                    let (bh, br, ..) = BEERS[beer as usize % BEERS.len()].shape.dims();
                    beer_bottle(dl, t(cp[0] + d[0] * bh * 0.5, br, cp[1] + d[1] * bh * 0.5) * Mat4::from_quat(q) * t(0.0, -bh * 0.5, 0.0), beer, fill * 0.25);
                    continue;
                }
                // the first bottle is in the hand while the team drinks (or sneaks a sip), and goes up to the lips
                // close to the grab it slides from the ground into the hand, whatever exact spot the hand is at
                let grab = ((p.vis.carry_t - (crate::anim::CAN_GRAB - 0.06)) / 0.08).clamp(0.0, 1.0);
                let in_hand = k == 0 && p.visible && (finishing || (v > 0.0 && grab > 0.0));
                if in_hand && !(o.hide_thrower && g.turn == ti && tm.idx == i) {
                    let held = held_bottle(hand_of[ti][i], mouth_of[ti][i], p.vis.yaw, beer, p.vis.sip_k());
                    let cp = tm.can_pos(i, k);
                    // close to the grab it slides from the ground into the hand
                    let m = if finishing {
                        held
                    } else {
                        let e = grab * grab * (3.0 - 2.0 * grab);
                        let (s0, r0, t0) = t(cp[0], 0.0, cp[1]).to_scale_rotation_translation();
                        let (s1, r1, t1) = held.to_scale_rotation_translation();
                        Mat4::from_scale_rotation_translation(s0.lerp(s1, e), r0.slerp(r1, e), t0.lerp(t1, e))
                    };
                    beer_bottle(dl, m, beer, fill);
                    continue;
                }
                let cp = tm.can_pos(i, k);
                let m = t(cp[0], 0.0, cp[1]) * ry(k as f32 * 0.9 + i as f32);
                beer_bottle(dl, m, beer, fill);
            }
        }
    }

    // the referee's gaze on the lawn
    if g.gaze_op > 0.01 && o.drill.is_none() && !o.clean {
        let m = t(g.referee.pos.x, 0.035, g.referee.pos.z) * ry(g.ref_head_yaw());
        dl.add.push((Mesh::Fan, inst(m, [g.gaze_col[0], g.gaze_col[1], g.gaze_col[2], g.gaze_op], [kind::GAZE, 0.0, 0.0, 0.0])));
    }
    // aim rings round the bottle
    if let Some(r) = o.ring_r {
        dl.blend.push((Mesh::RingThin, inst(t(0.0, 0.03, 0.0), [1.0, 1.0, 1.0, 0.7], [kind::UNLIT, 0.0, 0.0, 0.0])));
        let c = hex(RING_C[game::ring_idx(r) as usize]);
        dl.blend.push((Mesh::RingThick, inst(t(0.0, 0.031, 0.0) * s(r, 1.0, r), [c[0], c[1], c[2], 0.85], [kind::UNLIT, 0.0, 0.0, 0.0])));
    }
    // smoke
    for p in g.smoke.iter().filter(|_| o.drill.is_none()) {
        let k = 1.0 - p.life / p.max;
        // a breath spreads fast as it mixes into the air, then hardly more; the thread from the tip widens steadily
        let grow = if p.tip { k } else { 1.0 - (1.0 - k).powf(3.0) };
        let size = p.s0 + (p.s1 - p.s0) * grow;
        let a = p.o * (1.0 - k).powf(1.4) * (k * 14.0).min(1.0);
        // smoke from the tip is bluish (fine particles scatter blue), breathed out it's grey-white
        let c = if p.tip { [0.74, 0.79, 0.9] } else { [0.86, 0.86, 0.84] };
        dl.blend.push((Mesh::Quad, inst(billboard(cam.pos, p.pos, size * 2.0), [c[0], c[1], c[2], a], [kind::PUFF, p.seed, k, 1.0])));
    }
    // beer splashes
    for sp in &g.splash {
        dl.push(Mesh::Sphere, t(sp.pos.x, sp.pos.y, sp.pos.z) * su(0.012 + sp.life * 0.01), [0.95, 0.75, 0.25, 1.0], [kind::LIT, 0.3, 0.0, 0.0]);
    }
    // the ball's speed streaks
    if o.trail && g.state == State::Flight {
        ball_fx(dl, g, cam);
    }
}

/// The speed streaks behind the ball (`ball_fx`): each sits round its path at an angle (rad) and a distance
/// (ball radii) and runs back a share of the streaks' reach, this wide.
const STREAKS: [(f32, f32, f32, f32); 12] = [
    (0.2, 0.95, 1.0, 1.0),
    (0.7, 0.6, 0.45, 0.3),
    (1.2, 0.9, 0.8, 0.6),
    (1.7, 0.75, 0.3, 0.25),
    (2.3, 0.95, 0.65, 0.85),
    (2.8, 0.5, 0.9, 0.35),
    (3.3, 0.9, 0.4, 0.5),
    (3.9, 0.95, 0.95, 0.9),
    (4.5, 0.7, 0.55, 0.3),
    (5.0, 0.9, 0.25, 0.45),
    (5.5, 0.8, 0.75, 0.7),
    (6.0, 0.65, 0.5, 0.25),
];

/// The flying ball's speed streaks, like a comic's: white lines of different lengths in a tube round its
/// path, coming out from behind the ball and running to a point (`m_trail`), longer the faster it goes. A
/// curveball spins round the way it flies (`Game::spin_seen`), and its lines twist with it, where its
/// surface was as it went.
fn ball_fx(dl: &mut DrawList, g: &Game, cam: &Cam) {
    let speed = g.ball_vel.length();
    let fade = ((speed - 0.4) / 2.0).clamp(0.0, 1.0);
    if fade <= 0.0 {
        return;
    }
    // how much they show: none for a ball that's only rolling or dropping, all of them for a hard throw
    let sp = ((speed - 2.0) / 9.0).clamp(0.0, 1.0);
    if sp <= 0.0 {
        return;
    }
    let c = g.ball_curve.abs();
    let curve = ((c - 0.15) / (game::CURVE_MIN - 0.15)).clamp(0.0, 1.0);
    // the path so far, smoothed (Catmull-Rom, three pieces between points), ending at the ball
    let mut pts: Vec<Vec3> = g.trail.clone();
    if pts.last().map_or(true, |p| p.distance(g.ball) > 0.01) {
        pts.push(g.ball);
    }
    if pts.len() < 2 {
        return;
    }
    let n = pts.len();
    let at = |i: isize| pts[i.clamp(0, n as isize - 1) as usize];
    let mut path = Vec::with_capacity(n * 3);
    for i in 0..n - 1 {
        let (p0, p1, p2, p3) = (at(i as isize - 1), at(i as isize), at(i as isize + 1), at(i as isize + 2));
        for k in 0..3 {
            let t = k as f32 / 3.0;
            let (t2, t3) = (t * t, t * t * t);
            path.push(0.5 * (2.0 * p1 + (p2 - p0) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2 + (3.0 * p1 - p0 - 3.0 * p2 + p3) * t3));
        }
    }
    path.push(pts[n - 1]);
    let mut along = vec![0.0f32; path.len()];
    for i in 1..path.len() {
        along[i] = along[i - 1] + path[i].distance(path[i - 1]);
    }
    let total = along[path.len() - 1];
    // a point on the path this far back from the ball
    let back = |b: f32| {
        let a = (total - b).clamp(0.0, total);
        let i = along.partition_point(|&x| x < a).clamp(1, path.len() - 1);
        let (a0, a1) = (along[i - 1], along[i]);
        path[i - 1].lerp(path[i], ((a - a0) / (a1 - a0).max(1e-5)).clamp(0.0, 1.0))
    };
    let reach = 1.0 + 4.5 * sp;
    // tied to the ball's own spin round the way it flies (`Game::spin_seen`): a line this far back left
    // the ball when it had turned that much less, so they twist at its rate over its speed
    let twist = game::SPIN_SEEN * g.ball_curve / speed.max(1.0);
    const N: usize = 16;
    for (k, &(ang, rad, len, wid)) in STREAKS.iter().enumerate() {
        // from inside the ball (it hides where they start) back to their point
        let b0 = BR * 0.3;
        let b1 = (b0 + reach * len).min(total);
        if b1 < b0 + 0.05 {
            continue;
        }
        let mut prev: Option<(Vec3, Vec3, f32)> = None;
        for j in 0..=N {
            let s = j as f32 / N as f32;
            let b = b0 + (b1 - b0) * s;
            let ahead = (back(b - 0.05) - back(b + 0.05)).normalize_or(Vec3::X);
            let n1 = ahead.cross(Vec3::Y).try_normalize().unwrap_or(Vec3::X);
            // turning by +th round `ahead`, as the ball does
            let n2 = ahead.cross(n1);
            let th = ang + g.spin_a - twist * b;
            let p = back(b) + (n1 * th.cos() + n2 * th.sin()) * rad * BR * (1.0 + 0.3 * s);
            let side = ahead.cross((cam.pos - p).normalize_or(Vec3::Y)).try_normalize().unwrap_or(n1);
            // thick by the ball, to a point; from far off still a pixel and a half or so, or they break up
            let w = (BR * 0.1 * wid).max(p.distance(cam.pos) * (0.0008 + 0.0008 * wid)) * (1.0 - s).powf(0.8);
            let u = 1.0 - s;
            if let Some((q, qs, qu)) = prev {
                let m = Mat4::from_cols((p - side * w).extend(u), (q - qs).extend(qu), (q + qs).extend(qu), (p + side * w).extend(u));
                dl.add.push((Mesh::Quad, inst(m, [curve, sp, 0.0, fade], [kind::TRAIL, b1 - b0, k as f32, 0.0])));
            }
            prev = Some((p, side * w, u));
        }
    }
}

/// The clubhouse: your player standing in the shed.
pub fn build_hub_player(dl: &mut DrawList, model: &Model, p: &Person, lk: &Look) {
    person(dl, model, p, lk, true);
}

#[cfg(test)]
mod hat_dump {
    use super::*;
    /// Writes every hat as a PLY with vertex colours (Blender's axes: Z up, -Y forward) for the shop's
    /// pictures: `FLUNKI_HATS=dir cargo test --release --lib dump_hats -- --ignored`, see tools/icons_blender.py.
    #[test]
    #[ignore]
    fn dump_hats() {
        let dir = std::env::var("FLUNKI_HATS").expect("FLUNKI_HATS=dir");
        for h in 1..HAT_NAMES.len() as u8 {
            let mut dl = DrawList::default();
            hat(&mut dl, Mat4::IDENTITY, h, [0.0; 3]);
            let (mut vs, mut fs) = (Vec::new(), Vec::new());
            for (mesh, i) in dl.opaque.iter().chain(dl.blend.iter()) {
                let m = Mat4::from_cols_array_2d(&i.m);
                let (p, n, t) = crate::gfx::mesh_geometry(*mesh);
                let base = vs.len();
                let srgb = |c: f32| (c.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8;
                for (p, n) in p.iter().zip(n.iter()) {
                    let w = m.transform_point3(*p);
                    let nn = m.inverse().transpose().transform_vector3(*n).normalize_or(Vec3::Y);
                    vs.push(format!("{} {} {} {} {} {} {} {} {}", w.x, -w.z, w.y, nn.x, -nn.z, nn.y, srgb(i.color[0]), srgb(i.color[1]), srgb(i.color[2])));
                }
                for t in t.chunks(3) {
                    fs.push(format!("3 {} {} {}", t[0] as usize + base, t[1] as usize + base, t[2] as usize + base));
                }
            }
            let head = format!("ply\nformat ascii 1.0\nelement vertex {}\nproperty float x\nproperty float y\nproperty float z\nproperty float nx\nproperty float ny\nproperty float nz\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nelement face {}\nproperty list uchar int vertex_indices\nend_header\n", vs.len(), fs.len());
            std::fs::write(format!("{dir}/hat_{h}.ply"), head + &vs.join("\n") + "\n" + &fs.join("\n") + "\n").unwrap();
        }
    }
}

#[cfg(test)]
mod pose_tests {
    use super::*;
    use crate::game::{AMode, Person};
    fn rig_after(p: &mut Person, secs: f32, speed: f32) -> Rig {
        let m = crate::model::tests::load();
        p.vis.treadmill = speed;
        for _ in 0..(secs * 60.0) as usize {
            if p.anim.throw_t >= 0.0 {
                p.anim.throw_t += 1.0 / 60.0;
            }
            crate::anim::animate(p, 1.0 / 60.0, None, 0.3);
        }
        let mut dl = DrawList::default();
        person(&mut dl, &m, p, &ref_look(), true)
    }
    #[test]
    fn poses_touch_the_world() {
        // standing: both feet on the floor (the foot bones are at the ankles)
        let ankle = crate::model::tests::load().rigs[ref_look().wear.rig()].legs.ankle;
        let mut p = Person::new(Vec3::ZERO, 0.0);
        let r = rig_after(&mut p, 1.0, 0.0);
        println!("idle feet {:?}", r.feet);
        for f in r.feet {
            assert!((f.y - ankle).abs() < 0.05, "idle foot off the floor {f:?}");
        }
        // drinking: the hand comes to the mouth
        let mut p = Person::new(Vec3::ZERO, 0.0);
        p.anim.carry = true;
        p.anim.sip = true;
        let r = rig_after(&mut p, 2.0, 0.0);
        // drinking: the palm holds the bottle with its neck at the lips, out in front of the face
        let want = { let (h, ..) = BEERS[0].shape.dims(); h - beer_grip(0) };
        let d = r.palm.distance(r.mouth);
        println!("sip palm {:?} mouth {:?} dist {d} (want {want})", r.palm, r.mouth);
        assert!((d - want).abs() < 0.06, "the palm is {d} from the mouth, not {want}");
        assert!(r.palm.y > r.mouth.y && r.palm.z > r.mouth.z, "the palm is in front of the face and above the mouth");
        // squat: feet stay down
        let mut p = Person::new(Vec3::ZERO, 0.0);
        p.anim.mode = AMode::Bend;
        let r = rig_after(&mut p, 1.0, 0.0);
        println!("bend feet {:?} hand {:?}", r.feet, r.hand_r);
        // sitting on the referee's crate
        let mut p = Person::new(Vec3::ZERO, 0.0);
        p.anim.mode = AMode::Sit;
        let r = rig_after(&mut p, 2.0, 0.0);
        println!("sit feet {:?}", r.feet);
        assert!(r.feet.iter().all(|f| f.y < ankle + 0.09), "seated feet stay on the ground: {:?}", r.feet);
        // the seat of his shorts rests exactly on the top of the crate
        let m = crate::model::tests::load();
        let mut dl = DrawList::default();
        person(&mut dl, &m, &p, &ref_look(), true);
        let bones = &dl.skinned[0].bones;
        use glam::Vec4;
        let mut low = f32::INFINITY;
        for v in &m.verts {
            let at = Vec3::from_array(v.pos).extend(1.0);
            let mut w = Vec4::ZERO;
            for k in 0..4 {
                w += bones[v.joints[k] as usize] * at * v.weights[k];
            }
            // only what is over the crate
            if w.x.abs() < 0.15 && (w.z - crate::anim::SEAT_Z).abs() < 0.15 {
                low = low.min(w.y);
            }
        }
        println!("lowest point over the crate: {low}");
        assert!((low - 0.4).abs() < 0.01, "sits at {low}, the crate's top is at 0.4");
        // bending down for the can: the hand gets near the can in front of the feet
        let mut p = Person::new(Vec3::ZERO, 0.0);
        p.anim.carry = true;
        rig_after(&mut p, crate::anim::CAN_GRAB * 0.95, 0.0);
        let r = rig_after(&mut p, 0.0, 0.0);
        let d = r.hand_r.distance(vec3(0.0, 0.1, 0.42));
        println!("reach hand {:?}, {d} from the can", r.hand_r);
        assert!(d < 0.28, "hand {:?} is {d} from the can", r.hand_r);
        // walking: one foot is always on the floor
        let mut p = Person::new(Vec3::ZERO, 0.0);
        for k in 0..6 {
            let r = rig_after(&mut p, if k == 0 { 1.0 } else { 0.12 }, 1.4);
            println!("walk feet {:?} hip {:?}", r.feet, p.vis.pose.hip);
        }
        let mut p = Person::new(Vec3::ZERO, 0.0);
        for k in 0..6 {
            let r = rig_after(&mut p, if k == 0 { 1.0 } else { 0.06 }, 4.8);
            println!("run feet {:?} hip {:?}", r.feet, p.vis.pose.hip);
        }
        for tt in [0.24f32, 0.38, 0.56] {
            let mut p = Person::new(Vec3::ZERO, 0.0);
            p.anim.throw_t = 0.0;
            let r = rig_after(&mut p, tt, 0.0);
            println!("throw t={tt} hand {:?}", r.hand_r);
        }
    }
}

#[cfg(test)]
mod perf_tests {
    use super::*;
    use crate::game::Sfx;
    #[test]
    fn frame_cost_around_a_hit() {
        let m = crate::model::tests::load();
        let mut g = Game::new(7);
        g.start_match(game::Mode::Demo, 1);
        let looks = [[player_look([0.9, 0.7, 0.1], 0, 3), player_look([0.9, 0.7, 0.1], 1, 3), player_look([0.9, 0.7, 0.1], 2, 3)], [player_look([0.2, 0.6, 0.9], 0, 3), player_look([0.2, 0.6, 0.9], 1, 3), player_look([0.2, 0.6, 0.9], 2, 3)]];
        let cam = Cam { pos: vec3(0.0, 3.0, 8.0), look: Vec3::ZERO, fov: 1.0, aspect: 0.5, vp: None };
        let mut worst: Vec<(f64, usize, String)> = Vec::new();
        let mut hits = Vec::new();
        let (mut mouth, mut tip) = (Vec3::new(0.0, 1.5, 0.0), Vec3::new(0.0, 1.0, 0.0));
        for f in 0..60 * 120 {
            let t0 = std::time::Instant::now();
            g.tick(1.0 / 60.0, mouth, tip);
            let t1 = t0.elapsed().as_secs_f64() * 1000.0;
            for ti in 0..2 {
                for i in 0..3 {
                    crate::anim::animate(&mut g.teams[ti].players[i], 1.0 / 60.0, Some(g.ball), 0.3);
                }
            }
            crate::anim::animate(&mut g.referee, 1.0 / 60.0, None, 2.9);
            let t2 = t0.elapsed().as_secs_f64() * 1000.0;
            let mut dl = DrawList::default();
            let o = SceneOpts { looks: looks.clone(), drill: None, aim_ball: None, aim_spin: 0.0, curve_spin: 0.0, ring_r: None, hide_thrower: false, trail: true, clean: false };
            let out = build(&mut dl, &m, &g, &cam, &o);
            mouth = out.ref_mouth;
            let _ = &mut tip;
            let t3 = t0.elapsed().as_secs_f64() * 1000.0;
            if g.sfx.iter().any(|s| matches!(s, Sfx::Hit)) {
                hits.push(f);
            }
            g.sfx.clear();
            worst.push((t3, f, format!("tick {t1:.2} anim {:.2} build {:.2} n={} state={:?}", t2 - t1, t3 - t2, dl.opaque.len() + dl.blend.len(), g.state)));
        }
        worst.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
        println!("hits at frames {hits:?}");
        for w in worst.iter().take(12) {
            println!("{:.2} ms frame {} {}", w.0, w.1, w.2);
        }
        let avg: f64 = worst.iter().map(|w| w.0).sum::<f64>() / worst.len() as f64;
        println!("avg {avg:.3} ms");
    }
}
