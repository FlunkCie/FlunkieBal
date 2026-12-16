//! Dust kicked up by running feet, a burst at every footstep, the way each place has it: on the moon fine
//! grey regolith thrown back in clean arcs (no air holds it up, so it falls as fast as it flew and lands at
//! once), on the park's pitch billowing clouds of dry dirt that roll low and drift, with clods and grit
//! thrown out of them, on the parking lot a faint scuff. Hard and
//! indoor floors throw nothing. Only on screens: nothing in the match depends on it.

use crate::arenas::ArenaKey;
use crate::game::{Game, G};
use crate::gfx::{inst, kind, DrawList, Mesh};
use crate::scene::{billboard, hex};
use glam::{vec3, Mat4, Vec3};

/// How a place's ground throws dust. Every footstep of a runner throws a burst: clouds of fine dust that
/// billow, roll low and drift off (`kind::PUFF`), and grains (clods, grit, regolith) thrown back in arcs.
struct Kind {
    /// clouds per footstep at a sprint, their colour, opacity, size at the start and the end, life
    clouds: f32,
    cloud_rgb: [f32; 3],
    cloud_alpha: f32,
    cloud_size: (f32, f32),
    cloud_life: f32,
    /// grains per footstep at a sprint, their colour and size (metres across)
    grains: f32,
    grain_rgb: [f32; 3],
    grain_size: f32,
    grain_life: f32,
    /// thrown back (against the run) and up, m/s
    back: f32,
    up: f32,
}

fn kind_of(a: ArenaKey) -> Option<Kind> {
    match a {
        // no air: nothing billows, every grain flies its arc and lands where it falls
        ArenaKey::Moon => Some(Kind { clouds: 0.0, cloud_rgb: [0.0; 3], cloud_alpha: 0.0, cloud_size: (0.0, 0.0), cloud_life: 1.0, grains: 16.0, grain_rgb: hex(0x8c8984), grain_size: 0.022, grain_life: 1.6, back: 1.6, up: 2.0 }),
        ArenaKey::Vondel | ArenaKey::Evening => Some(Kind { clouds: 3.0, cloud_rgb: hex(0xa89272), cloud_alpha: 0.6, cloud_size: (0.18, 0.85), cloud_life: 2.0, grains: 7.0, grain_rgb: hex(0x4a3b28), grain_size: 0.028, grain_life: 0.9, back: 0.9, up: 1.6 }),
        ArenaKey::Krakau => Some(Kind { clouds: 1.5, cloud_rgb: hex(0x86868a), cloud_alpha: 0.35, cloud_size: (0.12, 0.55), cloud_life: 1.4, grains: 3.0, grain_rgb: hex(0x3c3c40), grain_size: 0.014, grain_life: 0.6, back: 0.6, up: 0.9 }),
        _ => None,
    }
}

struct Grain {
    pos: Vec3,
    vel: Vec3,
    age: f32,
    life: f32,
    /// a little variety: size, shade, and the billows' look
    k: f32,
    cloud: bool,
}

#[derive(Default)]
pub struct Dust {
    grains: Vec<Grain>,
    /// where each player was last frame, how far they've run since their last footstep, which foot is next
    prev: [[Option<Vec3>; 3]; 2],
    stride: [[f32; 3]; 2],
    foot: [[bool; 3]; 2],
    seed: u32,
}

const MAX: usize = 700;

impl Dust {
    fn rnd(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.seed >> 8) as f32 / (1u32 << 24) as f32
    }
    /// A whole number about `n` on average.
    fn count(&mut self, n: f32) -> usize {
        (n + self.rnd()).floor() as usize
    }

    /// Move it on, throw new dust from running feet, and draw it.
    pub fn frame(&mut self, game: &Game, arena: ArenaKey, dt: f32, cam: Vec3, dl: &mut DrawList) {
        let Some(k) = kind_of(arena) else {
            self.grains.clear();
            self.prev = Default::default();
            return;
        };
        // how fast they run over the real frame time; the motion of what's thrown, in steps short enough
        let (frame, dt) = (dt, dt.min(0.05));
        for t in 0..2 {
            for i in 0..3 {
                let p = &game.teams[t].players[i];
                let now = p.pos;
                let was = self.prev[t][i].replace(now);
                let Some(was) = was.filter(|_| p.visible && frame > 0.0) else { continue };
                let step = now - was;
                let speed = step.length() / frame;
                // walking scuffs nothing; a jog a little, a sprint a lot; a jump (a reset) is no run
                if !(1.6..12.0).contains(&speed) {
                    self.stride[t][i] = 0.0;
                    continue;
                }
                // a footstep every so far: longer strides the faster they go
                self.stride[t][i] += step.length();
                let stride = 0.5 + 0.11 * speed;
                if self.stride[t][i] < stride {
                    continue;
                }
                self.stride[t][i] = 0.0;
                self.foot[t][i] = !self.foot[t][i];
                let dir = step / step.length();
                let hard = ((speed - 1.6) / 3.0).min(1.0);
                let side = vec3(-dir.z, 0.0, dir.x) * if self.foot[t][i] { -0.11 } else { 0.11 };
                let at = now - dir * 0.15 + side;
                let n = self.count(k.clouds * hard);
                for _ in 0..n {
                    if self.grains.len() >= MAX {
                        break;
                    }
                    // pushed back off the foot, rolling low along the ground, slowly rising a little
                    let spread = vec3(self.rnd() - 0.5, 0.0, self.rnd() - 0.5) * 0.5;
                    let vel = -dir * k.back * (0.3 + 0.5 * self.rnd()) + spread + Vec3::Y * (0.15 + 0.25 * self.rnd()) + dir * speed * 0.12;
                    let off = vec3(self.rnd() - 0.5, 0.0, self.rnd() - 0.5) * 0.12;
                    let life = k.cloud_life * (0.7 + 0.6 * self.rnd());
                    let kk = self.rnd();
                    self.grains.push(Grain { pos: vec3(at.x + off.x, 0.05, at.z + off.z), vel, age: 0.0, life, k: kk, cloud: true });
                }
                let n = self.count(k.grains * hard);
                for _ in 0..n {
                    if self.grains.len() >= MAX {
                        break;
                    }
                    // kicked off the toe: back and up in a fan
                    let spread = vec3(self.rnd() - 0.5, 0.0, self.rnd() - 0.5) * k.back * 0.9;
                    let vel = -dir * k.back * (0.4 + self.rnd()) + spread + Vec3::Y * k.up * (0.3 + 0.8 * self.rnd()) + dir * speed * 0.2;
                    let life = k.grain_life * (0.6 + 0.6 * self.rnd());
                    let kk = self.rnd();
                    self.grains.push(Grain { pos: vec3(at.x, 0.03, at.z), vel, age: 0.0, life, k: kk, cloud: false });
                }
            }
        }
        for g in self.grains.iter_mut() {
            g.age += dt;
            if g.cloud {
                // air holds it up and slows it down fast: it settles into a drifting haze
                g.vel *= (1.0 - 2.6 * dt).max(0.0);
                g.vel.y += 0.04 * dt;
            } else {
                g.vel.y -= G * dt;
                g.vel *= (1.0 - 0.3 * dt).max(0.0);
            }
            g.pos += g.vel * dt;
            if g.pos.y < 0.01 {
                // landed: a grain lies where it fell and is gone soon after
                g.pos.y = 0.01;
                g.vel = Vec3::ZERO;
                if !g.cloud {
                    g.age = g.age.max(g.life - 0.12);
                }
            }
        }
        self.grains.retain(|g| g.age < g.life);
        for g in &self.grains {
            let f = g.age / g.life;
            if g.cloud {
                let size = (k.cloud_size.0 + (k.cloud_size.1 - k.cloud_size.0) * (1.0 - (1.0 - f).powi(3))) * (0.75 + 0.5 * g.k);
                let a = k.cloud_alpha * (1.0 - f).powf(1.3) * (f / 0.05).min(1.0);
                // sitting on the ground, not cut through by it
                let at = vec3(g.pos.x, g.pos.y.max(size * 0.45 + 0.08), g.pos.z);
                let shade = 0.9 + 0.2 * g.k;
                let c = k.cloud_rgb;
                dl.blend.push((Mesh::Quad, inst(billboard(cam, at, size), [c[0] * shade, c[1] * shade, c[2] * shade, a], [kind::PUFF, g.k, f, 1.0])));
            } else {
                let size = k.grain_size * (0.6 + 0.8 * g.k);
                let a = (1.0 - ((f - 0.85) / 0.15).max(0.0)) * 0.95;
                let shade = 0.75 + 0.5 * g.k;
                let c = k.grain_rgb;
                dl.blend.push((Mesh::Quad, inst(streak(cam, g.pos, g.vel, size), [c[0] * shade, c[1] * shade, c[2] * shade, a], [kind::SOFT, 0.0, 0.0, 1.0])));
            }
        }
    }
}

/// A grain as the eye sees it in a frame: drawn out along the way it flies (a touch of motion blur).
fn streak(cam: Vec3, p: Vec3, vel: Vec3, size: f32) -> Mat4 {
    let f = (cam - p).normalize_or_zero();
    let flat = vel - f * vel.dot(f);
    let Some(r) = flat.try_normalize() else { return billboard(cam, p, size) };
    let u = f.cross(r);
    let len = size + flat.length() / 60.0;
    Mat4::from_cols((r * len).extend(0.0), (u * size).extend(0.0), f.extend(0.0), p.extend(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A runner on the moon throws dust; the same runner indoors throws none.
    #[test]
    fn running_throws_dust_where_the_ground_has_it() {
        for (arena, want) in [(ArenaKey::Moon, true), (ArenaKey::Cafe, false)] {
            let mut g = Game::new(3);
            let mut d = Dust::default();
            let mut dl = DrawList::default();
            for k in 0..30 {
                g.teams[0].players[0].pos = vec3(0.0, 0.0, 5.0 - k as f32 * 0.1);
                g.teams[0].players[0].visible = true;
                dl.blend.clear();
                d.frame(&g, arena, 1.0 / 60.0, vec3(0.0, 2.0, 10.0), &mut dl);
            }
            assert_eq!(!dl.blend.is_empty(), want, "{arena:?}: {} grains", dl.blend.len());
        }
    }
    /// A slow frame rate is still a run, not a jump: the same 6 m/s at 5 frames a second kicks up dust.
    #[test]
    fn slow_frames_still_throw_dust() {
        let mut g = Game::new(3);
        let mut d = Dust::default();
        let mut dl = DrawList::default();
        for k in 0..8 {
            g.teams[0].players[0].pos = vec3(0.0, 0.0, 5.0 - k as f32 * 1.2);
            g.teams[0].players[0].visible = true;
            dl.blend.clear();
            d.frame(&g, ArenaKey::Vondel, 0.2, vec3(0.0, 2.0, 10.0), &mut dl);
        }
        assert!(!dl.blend.is_empty());
    }
}
