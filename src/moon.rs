//! The moon's ground (`ArenaKey::Moon`): one height field, made up here and shared by the terrain mesh
//! (`gfx::Mesh::Terrain`) and what stands on it. Flat where the match is played (the ball and the players
//! live on y = 0), then rolling regolith pocked with craters, and mountains round the horizon.
//! The rocks (`Mesh::Rock`) are angular lumps, made up here too.

use glam::{vec2, vec3, Vec2, Vec3};

/// Where the sun is on the moon (`arenas::look`): it never moves, so the hills' shadows are worked out
/// once, with the terrain.
pub const SUN: Vec3 = vec3(0.58, 0.3, -0.42);
/// How far the terrain reaches (half its width), and the grid's size in vertices along each side.
pub const EXTENT: f32 = 320.0;
const GRID: usize = 200;

fn hash(p: Vec2) -> f32 {
    let q = vec2((p.x * 127.1 + p.y * 311.7).sin(), (p.x * 269.5 + p.y * 183.3).sin()) * 43758.547;
    (q.x + q.y).fract().abs()
}
fn noise(p: Vec2) -> f32 {
    let i = p.floor();
    let f = p - i;
    let u = f * f * (Vec2::splat(3.0) - 2.0 * f);
    let (x, y) = (i.x as i32, i.y as i32);
    let (a, b, c, d) = (ihash(x, y, 1), ihash(x + 1, y, 1), ihash(x, y + 1, 1), ihash(x + 1, y + 1, 1));
    a + (b - a) * u.x + (c - a) * u.y + (a - b - c + d) * u.x * u.y
}
fn fbm(mut p: Vec2, oct: u32) -> f32 {
    let (mut s, mut a, mut tot) = (0.0, 0.5, 0.0);
    for k in 0..oct {
        s += noise(p + vec2(k as f32 * 17.3, k as f32 * 5.1)) * a;
        tot += a;
        p *= 2.03;
        a *= 0.5;
    }
    s / tot
}
/// Sharp crests, as old worn mountains have.
fn ridged(mut p: Vec2, oct: u32) -> f32 {
    let (mut s, mut a, mut tot) = (0.0, 0.5, 0.0);
    for k in 0..oct {
        let n = 1.0 - (noise(p + vec2(k as f32 * 7.7, 3.3)) * 2.0 - 1.0).abs();
        s += n * n * a;
        tot += a;
        p *= 2.1;
        a *= 0.5;
    }
    s / tot
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A crater: centre, radius. Real ones are a bowl about a fifth as deep as it's wide, with a raised
/// rim that dies away outside.
struct Crater(Vec2, f32);
fn crater_h(c: &Crater, p: Vec2) -> f32 {
    let r = p.distance(c.0) / c.1;
    let depth = 0.38 * c.1;
    let rim = 0.09 * c.1;
    if r < 1.0 {
        // the bowl, with a flat-ish floor in the big ones
        let b = (r * r).powf(0.8);
        -depth * (1.0 - b) + rim * smooth(0.6, 1.0, r)
    } else {
        rim / (1.0 + (r - 1.0) * 6.0).powi(3)
    }
}

/// Where the craters are: a few big ones out in the hills, many small ones nearer (none on the pitch).
fn craters() -> Vec<Crater> {
    let mut out = vec![Crater(vec2(70.0, 42.0), 30.0), Crater(vec2(-95.0, -60.0), 22.0), Crater(vec2(-40.0, 95.0), 16.0)];
    let mut seed = 1.0f32;
    let mut rnd = || {
        seed += 1.0;
        hash(vec2(seed * 0.731, seed * 1.37))
    };
    for _ in 0..70 {
        let a = rnd() * std::f32::consts::TAU;
        let d = 34.0 + rnd() * 170.0;
        // sizes as the moon has them: many small, few large
        let r = 1.5 + 14.0 * rnd().powi(3);
        out.push(Crater(vec2(a.cos() * d, a.sin() * d), r));
    }
    out
}

/// How far a point is from the playing area (the pitch and the base round it, which stay flat).
fn off_pitch(p: Vec2) -> f32 {
    let q = (p.abs() - vec2(12.0, 16.0)).max(Vec2::ZERO);
    q.length()
}

/// The ground's height here.
pub fn height(p: Vec2) -> f32 {
    height_with(p, &craters())
}
fn height_with(p: Vec2, cs: &[Crater]) -> f32 {
    let d = off_pitch(p);
    let w = smooth(8.0, 40.0, d);
    if w <= 0.0 {
        return 0.0;
    }
    let r = p.length();
    // rolling ground, a few metres up and down
    let mut h = (fbm(p * 0.018, 4) - 0.5) * 7.0 + (fbm(p * 0.07 + vec2(9.0, 2.0), 3) - 0.5) * 1.6;
    for c in cs {
        if p.distance(c.0) < c.1 * 2.2 {
            h += crater_h(c, p);
        }
    }
    // mountains round the horizon: rising with distance, worn crests
    let m = smooth(90.0, 230.0, r);
    if m > 0.0 {
        h += m * (ridged(p * 0.009 + vec2(3.0, 7.0), 4) * 48.0 + fbm(p * 0.03, 3) * 10.0);
    }
    h * w
}

/// The terrain mesh: a grid that's fine round the pitch and coarse far away, with normals from its own
/// neighbours. `uv.x` is how much of the sun reaches each vertex past the hills and crater rims (the
/// shadow map only covers the pitch): a walk towards the sun over the grid's own heights.
pub fn terrain() -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<u32>) {
    let cs = craters();
    let n = GRID + 1;
    // fine near the middle, wider steps out to the edge
    let at = |i: usize| {
        let u = i as f32 / GRID as f32 * 2.0 - 1.0;
        EXTENT * (0.22 * u + 0.78 * u * u * u)
    };
    let mut pos = Vec::with_capacity(n * n);
    for j in 0..n {
        for i in 0..n {
            let p = vec2(at(i), at(j));
            pos.push(vec3(p.x, height_with(p, &cs), p.y));
        }
    }
    let mut nrm = Vec::with_capacity(n * n);
    for j in 0..n {
        for i in 0..n {
            let g = |i: usize, j: usize| pos[j * n + i];
            let (l, r) = (g(i.saturating_sub(1), j), g((i + 1).min(n - 1), j));
            let (d, u) = (g(i, j.saturating_sub(1)), g(i, (j + 1).min(n - 1)));
            nrm.push((u - d).cross(r - l).normalize_or(Vec3::Y).to_array());
        }
    }
    // the grid's height anywhere: undo the spacing (a cubic, a few Newton steps), then bilinear
    let cell = |x: f32| {
        let t = (x / EXTENT).clamp(-1.0, 1.0);
        let mut u = t;
        for _ in 0..3 {
            u -= (0.22 * u + 0.78 * u * u * u - t) / (0.22 + 2.34 * u * u);
        }
        ((u + 1.0) * 0.5 * GRID as f32).clamp(0.0, GRID as f32 - 0.001)
    };
    let h_at = |x: f32, z: f32| {
        let (fx, fz) = (cell(x), cell(z));
        let (i, j) = (fx as usize, fz as usize);
        let (tx, tz) = (fx - i as f32, fz - j as f32);
        let g = |i: usize, j: usize| pos[j * n + i].y;
        let a = g(i, j) + (g(i + 1, j) - g(i, j)) * tx;
        let b = g(i, j + 1) + (g(i + 1, j + 1) - g(i, j + 1)) * tx;
        a + (b - a) * tz
    };
    let sun = SUN.normalize();
    let flat = vec2(sun.x, sun.z).normalize();
    let rise = sun.y / vec2(sun.x, sun.z).length();
    let top = pos.iter().map(|p| p.y).fold(f32::MIN, f32::max);
    let uv: Vec<[f32; 2]> = pos
        .iter()
        .zip(&nrm)
        .map(|(p, nr)| {
            if p.x.abs().max(p.z.abs()) > EXTENT - 1.0 {
                return [1.0, 0.0];
            }
            // facing away from the sun it's dark anyway
            if Vec3::from(*nr).dot(sun) < -0.05 {
                return [0.0, 0.0];
            }
            // soft: the sun is half a degree across, and the grid coarse
            let (mut vis, mut d, mut step) = (1.0f32, 0.4f32, 0.4f32);
            // until the ray is over the highest hill
            while p.y + d * rise < top {
                let q = vec2(p.x, p.z) + flat * d;
                if q.x.abs() > EXTENT || q.y.abs() > EXTENT {
                    break;
                }
                let above = h_at(q.x, q.y) - (p.y + 0.05 + d * rise);
                vis = vis.min((1.0 - above / (0.03 * d + 0.15)).clamp(0.0, 1.0));
                if vis <= 0.0 {
                    break;
                }
                d += step;
                step = (step * 1.15).min(8.0);
            }
            [vis, 0.0]
        })
        .collect();
    // how open the sky is over each vertex (ambient occlusion): how far the ground round it rises above it,
    // near and further off, in eight directions
    let uv: Vec<[f32; 2]> = pos
        .iter()
        .zip(uv)
        .map(|(p, [vis, _])| {
            let mut occ = 0.0;
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::FRAC_PI_4;
                let dir = vec2(a.cos(), a.sin());
                for d in [3.0f32, 10.0, 28.0] {
                    let q = vec2(p.x, p.z) + dir * d;
                    occ += ((h_at(q.x.clamp(-EXTENT, EXTENT), q.y.clamp(-EXTENT, EXTENT)) - p.y) / d).max(0.0).min(1.0);
                }
            }
            [vis, 1.0 - (occ / 24.0 * 2.2).min(0.65)]
        })
        .collect();
    let mut idx = Vec::with_capacity(GRID * GRID * 6);
    for j in 0..GRID {
        for i in 0..GRID {
            let a = (j * n + i) as u32;
            let (b, c, d) = (a + 1, a + 1 + n as u32, a + n as u32);
            idx.extend([a, c, b, a, d, c]);
        }
    }
    (pos.into_iter().map(|p| p.to_array()).collect(), nrm, uv, idx)
}

/// An angular rock about a unit across: a sphere of flat faces, pushed in and out, its bottom flattened
/// (it sits in the dust). Faceted: each face has its own normal.
pub fn rock() -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<u32>) {
    // an icosahedron, split twice
    let t = (1.0 + 5f32.sqrt()) / 2.0;
    let mut v: Vec<Vec3> = [(-1.0, t, 0.0), (1.0, t, 0.0), (-1.0, -t, 0.0), (1.0, -t, 0.0), (0.0, -1.0, t), (0.0, 1.0, t), (0.0, -1.0, -t), (0.0, 1.0, -t), (t, 0.0, -1.0), (t, 0.0, 1.0), (-t, 0.0, -1.0), (-t, 0.0, 1.0)].iter().map(|&(x, y, z)| vec3(x, y, z).normalize()).collect();
    let mut f: Vec<[usize; 3]> = vec![[0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11], [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8], [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9], [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1]];
    for _ in 0..2 {
        let mut mid = std::collections::HashMap::new();
        let mut half = |a: usize, b: usize, v: &mut Vec<Vec3>| *mid.entry((a.min(b), a.max(b))).or_insert_with(|| {
            v.push(((v[a] + v[b]) * 0.5).normalize());
            v.len() - 1
        });
        let mut nf = Vec::new();
        for [a, b, c] in f {
            let (ab, bc, ca) = (half(a, b, &mut v), half(b, c, &mut v), half(c, a, &mut v));
            nf.extend([[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
        }
        f = nf;
    }
    // lumpy: big flat-ish facets from a few planes cutting it, plus some noise
    let cuts: Vec<(Vec3, f32)> = (0..9).map(|k| {
        let a = hash(vec2(k as f32, 1.0)) * std::f32::consts::TAU;
        let b = hash(vec2(k as f32, 2.0)) * 2.0 - 1.0;
        let dir = vec3((1.0 - b * b).sqrt() * a.cos(), b, (1.0 - b * b).sqrt() * a.sin());
        (dir, 0.72 + hash(vec2(k as f32, 3.0)) * 0.2)
    }).collect();
    for p in v.iter_mut() {
        let mut r = 1.0 + (noise(vec2(p.x * 2.6 + p.y * 1.3, p.z * 2.6 - p.y)) - 0.5) * 0.25;
        for (dir, d) in &cuts {
            let along = p.dot(*dir);
            if along * r > *d {
                r = d / along;
            }
        }
        *p *= r;
        if p.y < -0.35 {
            p.y = -0.35 + (p.y + 0.35) * 0.2;
        }
    }
    let (mut pos, mut nrm, mut idx) = (Vec::new(), Vec::new(), Vec::new());
    for [a, b, c] in f {
        let n = (v[b] - v[a]).cross(v[c] - v[a]).normalize_or(Vec3::Y);
        for k in [a, b, c] {
            idx.push(pos.len() as u32);
            pos.push(v[k].to_array());
            nrm.push(n.to_array());
        }
    }
    (pos, nrm, idx)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flat_where_the_match_is() {
        for (x, z) in [(0.0, 0.0), (8.0, 12.0), (-11.0, -15.0), (19.0, 9.0), (-17.0, -12.0)] {
            assert_eq!(height(vec2(x, z)), 0.0, "{x} {z}");
        }
        // and real hills further out
        let far = (0..64).map(|k| {
            let a = k as f32 / 64.0 * std::f32::consts::TAU;
            height(vec2(a.cos(), a.sin()) * 200.0)
        });
        assert!(far.fold(0.0f32, f32::max) > 15.0);
    }
    /// Quick enough for startup; the pitch in the sun and open to the sky, some of the hills in their own shadow.
    #[test]
    fn terrain_is_quick_and_casts_shadows() {
        let t0 = std::time::Instant::now();
        let (p, _, uv, _) = terrain();
        let ms = t0.elapsed().as_millis();
        let shade = uv.iter().filter(|v| v[0] < 0.5).count() as f32 / uv.len() as f32;
        eprintln!("terrain: {ms} ms, {:.1}% in shadow", shade * 100.0);
        let pitch = p.iter().zip(&uv).filter(|(p, _)| p[0].abs() < 12.0 && p[2].abs() < 16.0);
        assert!(pitch.clone().count() > 100 && pitch.clone().all(|(_, v)| v[0] > 0.99 && v[1] > 0.97));
        assert!(ms < 400 && shade > 0.02 && shade < 0.5);
    }
    #[test]
    fn rock_faces_point_out() {
        let (p, n, _) = rock();
        for (p, n) in p.iter().zip(n.iter()).step_by(3) {
            assert!(Vec3::from(*p).dot(Vec3::from(*n)) > -0.05);
        }
    }
}

// ---------- the surface texture ----------
/// The moon's surface, one tile: `TEX` × `TEX` texels, tiling, the same at every size (the moon's craters
/// are: many small, few big, each as deep for its size), so the shader lays it over the ground at several
/// scales at once. Each texel: slope along x and y (R, G: `slope / 4 + 0.5`), height (B: `h / SURF_H / 2 +
/// 0.5`, in texels), and how bright the dust is (A: 0.5 is the average).
pub const TEX: usize = 512;
/// Heights in the texture run from −`SURF_H` to `SURF_H` texels (`shader.wgsl`'s `SURF_H` is this / `TEX`).
pub const SURF_H: f32 = 40.0;

/// A quick integer hash to [0, 1).
fn ihash(x: i32, y: i32, salt: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ salt.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    (h >> 8) as f32 / (1u32 << 24) as f32
}
/// Noise that tiles every `per` lattice cells (a power of two).
fn noise_per(p: Vec2, per: i32) -> f32 {
    let i = p.floor();
    let f = p - i;
    let u = f * f * (Vec2::splat(3.0) - 2.0 * f);
    let (ix, iy, m) = (i.x as i32, i.y as i32, per - 1);
    let w = |x: i32, y: i32| ihash(x & m, y & m, per as u32);
    let (a, b, c, d) = (w(ix, iy), w(ix + 1, iy), w(ix, iy + 1), w(ix + 1, iy + 1));
    a + (b - a) * u.x + (c - a) * u.y + (a - b - c + d) * u.x * u.y
}

/// A simple random stream.
struct Rand(u64);
impl Rand {
    fn f(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// The terrain mesh and the texture, made once: on desktop and Android a thread starts on them at startup
/// (`prepare`, while the people's models load); in the browser the renderer makes the terrain when it
/// starts and the first frame that shows the moon makes the texture (about a tenth of a second there).
static SURFACE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
type Mesh = (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<u32>);
static TERRAIN: std::sync::OnceLock<Mesh> = std::sync::OnceLock::new();
pub fn prepare() {
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::spawn(|| {
        TERRAIN.get_or_init(terrain);
        SURFACE.get_or_init(surface);
    });
}
pub fn terrain_mesh() -> &'static Mesh {
    TERRAIN.get_or_init(terrain)
}
pub fn surface_tex() -> &'static [u8] {
    SURFACE.get_or_init(surface)
}
pub fn surface() -> Vec<u8> {
    let n = TEX;
    let nf = n as f32;
    let mut h = vec![0f32; n * n];
    let mut alb = vec![0f32; n * n];
    // rolling ground on every scale, a little rougher the finer
    for y in 0..n {
        for x in 0..n {
            let p = vec2(x as f32, y as f32);
            let (mut s, mut a) = (0.0, 0.0);
            for (k, per) in [4, 8, 16, 32, 64, 128, 256].into_iter().enumerate() {
                let wl = nf / per as f32;
                s += (noise_per(p / wl + vec2(k as f32 * 3.7, 1.3), per) - 0.5) * wl * 0.09;
                if k < 4 {
                    a += (noise_per(p / wl + vec2(5.1, k as f32), per) - 0.5) * 0.12;
                }
            }
            h[y * n + x] = s;
            alb[y * n + x] = a;
        }
    }
    let wrap = |v: i32| v.rem_euclid(n as i32) as usize;
    let mut rnd = Rand(0x9e3779b97f4a7c15);
    // craters, oldest first; a young one cuts cleanly through what was there
    const RMIN: f32 = 1.6;
    const RMAX: f32 = 90.0;
    let count = 4200;
    let mut blocks: Vec<(Vec2, f32)> = Vec::new();
    for k in 0..count {
        let r = (RMIN / rnd.f().max(1e-4).sqrt()).min(RMAX * (0.6 + 0.4 * rnd.f()));
        let c = vec2(rnd.f() * nf, rnd.f() * nf);
        // the later, the younger: sharper, deeper, brighter
        let age = 1.0 - k as f32 / count as f32;
        let fresh = (1.0 - age).powf(3.0) * (0.4 + 0.6 * rnd.f());
        let depth = r * (0.22 + 0.2 * fresh) * (0.5 + 0.5 * (1.0 - age * 0.6));
        let rim = r * (0.05 + 0.07 * fresh);
        let floor = h[wrap(c.y as i32) * n + wrap(c.x as i32)];
        // an old one's rim has long since worn into the ground round it
        let reach = if fresh > 0.05 { 2.6 } else { 1.8 };
        let ext = (r * reach).ceil() as i32;
        let rays = 5 + (rnd.f() * 9.0) as i32;
        let ray_off = rnd.f() * 6.28;
        for dy in -ext..=ext {
            for dx in -ext..=ext {
                let rho = vec2(dx as f32, dy as f32).length() / r;
                if rho > reach {
                    continue;
                }
                let i = wrap(c.y as i32 + dy) * n + wrap(c.x as i32 + dx);
                if rho < 1.0 {
                    // the bowl: steeper walls the fresher, a sharp crest, a flat floor in the big ones
                    let e = 2.0 + fresh * 1.5;
                    let bowl = floor - depth * (1.0 - rho.powf(e)).max(0.0) + rim * smooth(0.7, 1.0, rho).powf(1.0 + fresh * 2.0);
                    let wgt = smooth(1.0, 0.86 - 0.1 * fresh, rho);
                    h[i] += (bowl - h[i]) * wgt;
                    alb[i] += fresh * 0.18 * (1.0 - rho) - (1.0 - fresh) * 0.04;
                } else {
                    // the rim falling away, the blanket of what it threw out
                    let fall = rim / (1.0 + (rho - 1.0) * (5.0 - 2.0 * fresh)).powi(3);
                    h[i] += fall * smooth(reach, 1.0, rho);
                    if fresh > 0.05 {
                        let ang = (dy as f32).atan2(dx as f32);
                        let ray = (ang * rays as f32 + ray_off).sin() * 0.5 + 0.5;
                        alb[i] += fresh * (0.3 * (1.0 - (rho - 1.0) / 1.6).max(0.0) * (0.45 + 0.55 * ray * ray * ray));
                    }
                }
            }
        }
        // a big fresh one leaves blocks round its rim
        if fresh > 0.15 && r > 6.0 {
            let nb = (r * fresh * 1.2) as usize;
            for _ in 0..nb {
                let a = rnd.f() * 6.283;
                let d = r * (0.85 + rnd.f() * rnd.f() * 1.4);
                blocks.push((c + vec2(a.cos(), a.sin()) * d, 0.5 + rnd.f() * r * 0.07));
            }
        }
    }
    // pebbles everywhere, and the blocks: sharp-edged lumps sitting up out of the dust
    for _ in 0..3000 {
        blocks.push((vec2(rnd.f() * nf, rnd.f() * nf), 0.5 + 2.2 * rnd.f().powi(4)));
    }
    for (c, r) in blocks {
        let tone = (rnd.f() - 0.4) * 0.35;
        let tall = 0.55 + rnd.f() * 0.45;
        let ext = (r + 1.5).ceil() as i32;
        // a lump with a few flat faces: a squashed dome cut by planes
        let (ca, cb) = (rnd.f() * 6.28, rnd.f() * 6.28);
        for dy in -ext..=ext {
            for dx in -ext..=ext {
                let d = vec2(dx as f32 + 0.5 - c.x.fract(), dy as f32 + 0.5 - c.y.fract());
                let rho = d.length() / r;
                if rho >= 1.0 {
                    continue;
                }
                let facet = 1.0 - 0.25 * ((d.x * ca.cos() + d.y * ca.sin()) / r).abs().max(((d.x * cb.cos() + d.y * cb.sin()) / r).abs());
                let top = (1.0 - rho * rho).sqrt() * r * tall * facet;
                let i = wrap(c.y as i32 + dy) * n + wrap(c.x as i32 + dx);
                let base = h[wrap(c.y as i32) * n + wrap(c.x as i32)];
                if base + top > h[i] {
                    h[i] = base + top;
                    alb[i] += tone * smooth(1.0, 0.7, rho);
                }
            }
        }
    }
    // grain: the dust's own speckle
    for (i, a) in alb.iter_mut().enumerate() {
        let g = ihash((i % n) as i32, (i / n) as i32, 7);
        *a += (g - 0.5) * 0.1;
        h[i] += (g - 0.5) * 0.25;
    }
    // centred on its average, then packed
    let mean = h.iter().sum::<f32>() / h.len() as f32;
    let mut out = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let at = |dx: i32, dy: i32| h[wrap(y as i32 + dy) * n + wrap(x as i32 + dx)];
            let sx = (at(1, 0) - at(-1, 0)) * 0.5;
            let sy = (at(0, 1) - at(0, -1)) * 0.5;
            let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            let o = (y * n + x) * 4;
            out[o] = q(sx / 4.0 + 0.5);
            out[o + 1] = q(sy / 4.0 + 0.5);
            out[o + 2] = q((h[y * n + x] - mean) / SURF_H / 2.0 + 0.5);
            out[o + 3] = q(0.5 + alb[y * n + x]);
        }
    }
    out
}

#[cfg(test)]
mod surface_tests {
    use super::*;
    /// Quick enough for a phone's startup, using the whole range without clipping much.
    #[test]
    fn surface_is_quick_and_in_range() {
        let t0 = std::time::Instant::now();
        let s = surface();
        let ms = t0.elapsed().as_millis();
        let n = (s.len() / 4) as f32;
        let clipped = s.chunks(4).filter(|p| p[2] == 0 || p[2] == 255).count() as f32 / n;
        let alb = s.chunks(4).map(|p| p[3] as f32).sum::<f32>() / n;
        eprintln!("surface: {ms} ms, clipped {:.3}, albedo {alb:.0}", clipped);
        assert!(ms < 1500 && clipped < 0.01 && (100.0..160.0).contains(&alb));
    }
}
