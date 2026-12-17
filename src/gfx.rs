//! wgpu renderer. Draws the 3D scene offscreen (sun shadow map, 4× MSAA) inside egui's
//! paint callback, then copies it to the screen under the egui UI.

use bytemuck::{Pod, Zeroable};
use egui_wgpu::wgpu;
use glam::{Mat4, Vec3};
use std::sync::Arc;
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub nrm: [f32; 3],
    pub uv: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Inst {
    pub m: [[f32; 4]; 4],
    pub color: [f32; 4],
    pub params: [f32; 4], // kind, emissive, casts shadow, extra
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
pub struct Globals {
    pub view_proj: [[f32; 4]; 4],
    pub light_vp: [[f32; 4]; 4],
    pub cam_pos: [f32; 4],
    pub sun_dir: [f32; 4],
    pub sun_col: [f32; 4],
    pub sky_top: [f32; 4],
    pub sky_hor: [f32; 4],
    pub ground_col: [f32; 4],
    pub fog: [f32; 4],
    pub misc: [f32; 4],
    pub grade: [f32; 4],
    /// Up to six lamps: position + range, colour (w unused).
    pub lp: [[f32; 4]; NLIGHTS],
    pub lc: [[f32; 4]; NLIGHTS],
    /// Up to two rooms (min, max corners; max.w = 1 when used) for corner darkening.
    pub rooms: [[f32; 4]; 4],
}
pub const NLIGHTS: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[repr(u8)]
pub enum Mesh {
    Cube,
    Sphere,
    Hemi,
    Cyl,
    Cone,
    Plane,
    Quad,
    Fan,
    RingThin,
    RingThick,
    Disc,
    Trunk,
    Leaves,
    /// the same clump with fewer, bigger leaves, for trees further off (picked in `render`)
    LeavesFar,
    /// the moon's ground (`moon::terrain`)
    Terrain,
    /// an angular rock about a unit across (`moon::rock`)
    Rock,
    /// a half-litre beer bottle, real size, its base at the origin (`scene::bottle`): punt, body, shoulder,
    /// long neck and the lip under the cap
    Beer,
    /// a 1.5 L water bottle, real size (`game::R`, `game::H`), its base at the origin: petal feet, ribs,
    /// shoulder, neck and its ring; the cap is separate
    Pet,
    /// a 33 cl can, its base at the origin: the domed foot, the body, the neck in to the lid's rim
    Can,
    /// the Dutch 30 cl "pijpje": slim, a long sloping shoulder and neck (`scene::BEERS`)
    Pijpje,
    /// the 30 cl "steinie": squat, a short round shoulder and a short neck
    Steinie,
    /// the 45 cl swing-top "beugel": a fat body and a thick lip for the stopper's wire
    Beugel,
}
const MESH_COUNT: usize = 22;

pub mod kind {
    pub const LIT: f32 = 0.0;
    pub const UNLIT: f32 = 1.0;
    pub const SOFT: f32 = 2.0;
    pub const GRASS: f32 = 3.0;
    pub const GAZE: f32 = 4.0;
    pub const SKY: f32 = 5.0;
    pub const WATER: f32 = 6.0;
    pub const BALL: f32 = 7.0;
    pub const BARK: f32 = 13.0;
    pub const LEAF: f32 = 14.0;
    pub const BLADE: f32 = 15.0;
    pub const PLASTER: f32 = 16.0;
    pub const ASPHALT: f32 = 17.0;
    pub const BEAM: f32 = 18.0;
    pub const REGOLITH: f32 = 19.0;
    /// glass (or clear plastic) and what's in it: drawn in the blend list, see `scene::glass`
    pub const GLASS: f32 = 20.0;
    /// a puff of smoke or dust (`m_puff`): blend list, a `Quad` billboard
    pub const PUFF: f32 = 21.0;
    /// a piece of one of the ball's speed streaks (`m_trail`, `scene::ball_fx`): add list, a `Quad` whose matrix holds its four corners
    pub const TRAIL: f32 = 22.0;
    /// AR: the real floor under the match, invisible but for the shadows on it (blend list, a `Plane`)
    pub const CATCHER: f32 = 23.0;
}

/// An RGBA picture at half the size (a box filter, in sRGB: close enough for mipmaps).
fn half(px: &[u8], w: usize, h: usize) -> Vec<u8> {
    let (w2, h2) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = vec![0u8; w2 * h2 * 4];
    for y in 0..h2 {
        for x in 0..w2 {
            for c in 0..4 {
                let at = |xx: usize, yy: usize| px[((yy.min(h - 1)) * w + xx.min(w - 1)) * 4 + c] as u32;
                out[(y * w2 + x) * 4 + c] = ((at(x * 2, y * 2) + at(x * 2 + 1, y * 2) + at(x * 2, y * 2 + 1) + at(x * 2 + 1, y * 2 + 1) + 2) / 4) as u8;
            }
        }
    }
    out
}

/// One skinned person: joint matrices (world), the colours vertices can take (0 shirt, 1 skin, 5 hair, see
/// `model::SkinVertex`), referee stripes, and the index ranges (first, count) of their meshes in
/// `Model::indices`.
#[derive(Clone)]
pub struct SkinDraw {
    pub bones: Vec<Mat4>,
    pub colors: [[f32; 4]; 8],
    pub stripe: f32,
    pub parts: Vec<(u32, u32)>,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SkinUniform {
    bones: [[[f32; 4]; 4]; MAX_BONES],
    colors: [[f32; 4]; 8],
    misc: [f32; 4],
}
pub const MAX_BONES: usize = 32;
const SKIN_STRIDE: u64 = 2304; // SkinUniform (2192 bytes) rounded up to 256
const MAX_SKINS: usize = 24;

#[derive(Default, Clone)]
pub struct DrawList {
    pub opaque: Vec<(Mesh, Inst)>,
    pub blend: Vec<(Mesh, Inst)>,
    pub add: Vec<(Mesh, Inst)>,
    pub skinned: Vec<SkinDraw>,
    /// the park's plants and stones, by their number in `nature::MODELS`. params: y = drawn up to this far
    /// from the camera (0: always), z = casts a shadow (like the others)
    pub nature: Vec<(u16, Inst)>,
}
impl DrawList {
    pub fn clear(&mut self) {
        self.nature.clear();
        self.opaque.clear();
        self.blend.clear();
        self.add.clear();
        self.skinned.clear();
    }
    /// A lit, shadow-casting part.
    pub fn solid(&mut self, mesh: Mesh, m: Mat4, rgb: [f32; 3]) {
        self.opaque.push((mesh, inst(m, [rgb[0], rgb[1], rgb[2], 1.0], [kind::LIT, 0.0, 1.0, 0.0])));
    }
    pub fn push(&mut self, mesh: Mesh, m: Mat4, color: [f32; 4], params: [f32; 4]) {
        self.opaque.push((mesh, inst(m, color, params)));
    }
}
pub fn inst(m: Mat4, color: [f32; 4], params: [f32; 4]) -> Inst {
    Inst { m: m.to_cols_array_2d(), color, params }
}

/// AR: the camera's picture, drawn behind the match (`ar`): how the screen's uv maps onto the picture's,
/// `[ax, ay, a0, _, bx, by, b0, _]`.
#[derive(Clone)]
pub struct ArBg {
    pub img: Arc<crate::ar::CamImage>,
    pub map: [f32; 8],
}

pub struct FrameData {
    pub globals: Globals,
    pub list: DrawList,
    pub clear: [f32; 3],
    /// Fraction of the normal render resolution (drops on slow phones to keep the frame rate).
    pub scale: f32,
    /// How dense the grass grows (0: no grass blades here).
    pub grass: f32,
    /// Leaf clumps further than this from the camera are drawn as `LeavesFar`.
    pub leaves_far: f32,
    /// Off: no shadow map (nothing is drawn into it, the shader doesn't read it), no bloom.
    pub shadows: bool,
    pub bloom: bool,
    /// the arena's `Look.lens`
    pub lens: f32,
    /// keep this frame's picture (before the arena behind the main menu changes) for `wipe`
    pub capture: bool,
    /// a transition from the kept picture to this one, across a slanted seam: where the seam is at
    /// mid-height (0…1 across), and how far it leans (across, over the height); left of it is new
    pub wipe: Option<(f32, f32)>,
    /// AR: the camera's picture behind the match, where nothing of it covers the screen (clear to black)
    pub ar: Option<ArBg>,
}

// ---------- meshes ----------
struct MeshBuf {
    v: Vec<Vertex>,
    i: Vec<u32>,
    ranges: [(u32, u32, i32); MESH_COUNT], // first index, count, base vertex
    /// a sphere round each mesh (centre, radius), for culling
    bounds: [(Vec3, f32); MESH_COUNT],
}
impl MeshBuf {
    fn add(&mut self, id: Mesh, v: Vec<Vertex>, i: Vec<u32>) {
        let (mn, mx) = v.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), x| (a.min(Vec3::from(x.pos)), b.max(Vec3::from(x.pos))));
        let c = (mn + mx) * 0.5;
        self.bounds[id as usize] = (c, v.iter().map(|x| Vec3::from(x.pos).distance(c)).fold(0.0, f32::max));
        let base = self.v.len() as i32;
        let first = self.i.len() as u32;
        // indices are made global here: WebGL2 has no base-vertex draws
        self.ranges[id as usize] = (first, i.len() as u32, 0);
        self.v.extend(v);
        self.i.extend(i.into_iter().map(|x| x + base as u32));
    }
}
fn vx(p: Vec3, n: Vec3, u: f32, v: f32) -> Vertex {
    Vertex { pos: p.to_array(), nrm: n.to_array(), uv: [u, v] }
}
fn sphere(seg: u32, rings: u32, top_only: bool) -> (Vec<Vertex>, Vec<u32>) {
    let (mut v, mut ix) = (Vec::new(), Vec::new());
    let rmax = if top_only { rings / 2 } else { rings };
    for r in 0..=rmax {
        let th = r as f32 / rings as f32 * std::f32::consts::PI;
        for s in 0..=seg {
            let ph = s as f32 / seg as f32 * std::f32::consts::TAU;
            let n = Vec3::new(th.sin() * ph.sin(), th.cos(), th.sin() * ph.cos());
            v.push(vx(n, n, s as f32 / seg as f32, r as f32 / rings as f32));
        }
    }
    for r in 0..rmax {
        for s in 0..seg {
            let a = r * (seg + 1) + s;
            let b = a + seg + 1;
            ix.extend([a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    if top_only {
        // close the bottom
        let c = v.len() as u32;
        v.push(vx(Vec3::ZERO, Vec3::NEG_Y, 0.5, 0.5));
        let start = rmax * (seg + 1);
        for s in 0..seg {
            ix.extend([c, start + s + 1, start + s]);
        }
    }
    (v, ix)
}
/// Unit cylinder or cone: radius 1 (bottom) → `top` (top), height 1, centred on the origin.
fn cylinder(seg: u32, top: f32) -> (Vec<Vertex>, Vec<u32>) {
    let (mut v, mut ix) = (Vec::new(), Vec::new());
    let slope = 1.0 - top;
    for s in 0..=seg {
        let ph = s as f32 / seg as f32 * std::f32::consts::TAU;
        let (sx, cz) = (ph.sin(), ph.cos());
        let n = Vec3::new(sx, slope, cz).normalize();
        v.push(vx(Vec3::new(sx, -0.5, cz), n, s as f32 / seg as f32, 0.0));
        v.push(vx(Vec3::new(sx * top, 0.5, cz * top), n, s as f32 / seg as f32, 1.0));
    }
    for s in 0..seg {
        let a = s * 2;
        ix.extend([a, a + 2, a + 1, a + 1, a + 2, a + 3]);
    }
    for (y, r, n) in [(-0.5f32, 1.0f32, Vec3::NEG_Y), (0.5, top, Vec3::Y)] {
        if r <= 0.0 {
            continue;
        }
        let c = v.len() as u32;
        v.push(vx(Vec3::new(0.0, y, 0.0), n, 0.5, 0.5));
        for s in 0..=seg {
            let ph = s as f32 / seg as f32 * std::f32::consts::TAU;
            v.push(vx(Vec3::new(ph.sin() * r, y, ph.cos() * r), n, 0.5 + ph.sin() * 0.5, 0.5 + ph.cos() * 0.5));
        }
        for s in 0..seg {
            if y < 0.0 {
                ix.extend([c, c + 2 + s, c + 1 + s]);
            } else {
                ix.extend([c, c + 1 + s, c + 2 + s]);
            }
        }
    }
    (v, ix)
}
fn cube() -> (Vec<Vertex>, Vec<u32>) {
    let (mut v, mut ix) = (Vec::new(), Vec::new());
    let faces = [(Vec3::X, Vec3::Y), (Vec3::NEG_X, Vec3::Y), (Vec3::Y, Vec3::Z), (Vec3::NEG_Y, Vec3::Z), (Vec3::Z, Vec3::Y), (Vec3::NEG_Z, Vec3::Y)];
    for (n, up) in faces {
        let r = up.cross(n);
        let c = v.len() as u32;
        for (a, b) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            v.push(vx((n + r * a + up * b) * 0.5, n, a * 0.5 + 0.5, b * 0.5 + 0.5));
        }
        ix.extend([c, c + 1, c + 2, c, c + 2, c + 3]);
    }
    (v, ix)
}
fn ring(inner: f32, outer: f32, seg: u32) -> (Vec<Vertex>, Vec<u32>) {
    let (mut v, mut ix) = (Vec::new(), Vec::new());
    for s in 0..=seg {
        let ph = s as f32 / seg as f32 * std::f32::consts::TAU;
        let (x, z) = (ph.sin(), ph.cos());
        v.push(vx(Vec3::new(x * inner, 0.0, z * inner), Vec3::Y, s as f32 / seg as f32, 0.0));
        v.push(vx(Vec3::new(x * outer, 0.0, z * outer), Vec3::Y, s as f32 / seg as f32, 1.0));
    }
    for s in 0..seg {
        let a = s * 2;
        ix.extend([a, a + 1, a + 2, a + 2, a + 1, a + 3]);
    }
    (v, ix)
}
/// The referee's gaze fan: u across the angle, v outward.
fn fan() -> (Vec<Vertex>, Vec<u32>) {
    let (n, m) = (28u32, 10u32);
    let (half, r0, r1) = (crate::game::GAZE_HALF, 0.35f32, 8.8f32);
    let (mut v, mut ix) = (Vec::new(), Vec::new());
    for i in 0..=n {
        let u = i as f32 / n as f32;
        let ang = -half + 2.0 * half * u;
        for j in 0..=m {
            let t = j as f32 / m as f32;
            let r = r0 + (r1 - r0) * t;
            v.push(vx(Vec3::new(ang.sin() * r, 0.0, ang.cos() * r), Vec3::Y, u, t));
        }
    }
    for i in 0..n {
        for j in 0..m {
            let k = i * (m + 1) + j;
            ix.extend([k, k + m + 1, k + 1, k + 1, k + m + 1, k + m + 2]);
        }
    }
    (v, ix)
}
/// Tiny deterministic random numbers for baking meshes.
struct Bake(u32);
impl Bake {
    fn f(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
    fn dir(&mut self) -> Vec3 {
        loop {
            let v = Vec3::new(self.f() * 2.0 - 1.0, self.f() * 2.0 - 1.0, self.f() * 2.0 - 1.0);
            let l = v.length_squared();
            if l > 0.01 && l <= 1.0 {
                return v / l.sqrt();
            }
        }
    }
}
/// A clump of leaves filling a unit sphere: each leaf is a card the shader cuts into a leaf shape.
/// uv.x = leaf number + across (the fraction), uv.y = along the leaf. Normals point out of the
/// clump, so the canopy shades like a soft volume rather than a pile of flat cards.
/// `grow` makes the leaves bigger (fewer leaves, the same cover): the first leaves are the same either way.
fn leaf_cluster(n: u32, grow: f32) -> (Vec<Vertex>, Vec<u32>) {
    let mut r = Bake(0x9e3779b9);
    let (mut v, mut ix) = (Vec::new(), Vec::new());
    for k in 0..n {
        let d = r.dir();
        let c = d * (0.3 + 0.7 * r.f().sqrt());
        let face = (d * 0.9 + r.dir() * 0.7).normalize();
        let side = face.cross(r.dir()).normalize();
        let up = side.cross(face);
        let (w, l) = ((0.07 + r.f() * 0.04) * grow, (0.16 + r.f() * 0.08) * grow);
        let nrm = (d * 0.75 + face * 0.25).normalize();
        let base = v.len() as u32;
        let kf = k as f32;
        for (a, b) in [(-1.0f32, 0.0f32), (1.0, 0.0), (1.0, 1.0), (-1.0, 1.0)] {
            let p = c + side * (a * w) + up * ((b - 0.35) * l);
            v.push(vx(p, nrm, kf + (a * 0.5 + 0.5) * 0.999, b));
        }
        ix.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (v, ix)
}
/// Indices for grass blades, which the vertex shader makes up from their numbers (7 points each, see
/// `vs_grass`): every blade in full (5 triangles), without its lower joint (3), and as one triangle.
fn grass_indices() -> Vec<u32> {
    let shapes: [&[u32]; 3] = [&[0, 1, 3, 0, 3, 2, 2, 3, 5, 2, 5, 4, 4, 5, 6], &[0, 1, 5, 0, 5, 4, 4, 5, 6], &[0, 1, 6]];
    let mut ix = Vec::new();
    for sh in shapes {
        for b in 0..GRASS_NB {
            ix.extend(sh.iter().map(|k| b * 7 + k));
        }
    }
    ix
}
/// Grass tiles (see the top of `vs_grass`, which has the same numbers): size, blades in one up close,
/// how far the full density reaches, how far blades grow at all.
const GRASS_TILE: f32 = 1.0;
const GRASS_NB: u32 = 768;
const GRASS_D0: f32 = 5.0;
const GRASS_FAR: f32 = 30.0;
/// Where each blade shape starts in the grass index buffer, and its indices per blade.
const GRASS_SHAPES: [(u32, u32); 3] = [(0, 15), (GRASS_NB * 15, 9), (GRASS_NB * 24, 3)];

/// One of the meshes on its own: positions, normals, triangles (for tools: `scene::dump_hats`).
#[cfg(test)]
pub(crate) fn mesh_geometry(m: Mesh) -> (Vec<Vec3>, Vec<Vec3>, Vec<u32>) {
    let b = build_meshes();
    let (first, count, _) = b.ranges[m as usize];
    let idx = &b.i[first as usize..(first + count) as usize];
    let lo = *idx.iter().min().unwrap_or(&0);
    let hi = *idx.iter().max().unwrap_or(&0);
    let v = &b.v[lo as usize..=hi as usize];
    (v.iter().map(|x| Vec3::from(x.pos)).collect(), v.iter().map(|x| Vec3::from(x.nrm)).collect(), idx.iter().map(|i| i - lo).collect())
}
/// Turn a profile (radius, height), from the middle of the bottom up to the middle of the top, round the
/// y axis: smooth normals along it, uv = (round, height / top).
fn lathe(prof: &[(f32, f32)], seg: u32) -> (Vec<Vertex>, Vec<u32>) {
    let (mut v, mut ix) = (Vec::new(), Vec::new());
    let top = prof.iter().map(|p| p.1).fold(0.0, f32::max).max(1e-6);
    let n = prof.len();
    for (k, &(r, y)) in prof.iter().enumerate() {
        // the normal, square to the profile there (outwards)
        let (a, b) = (prof[k.saturating_sub(1)], prof[(k + 1).min(n - 1)]);
        let (dr, dy) = (b.0 - a.0, b.1 - a.1);
        let nn = glam::Vec2::new(dy, -dr).normalize_or(glam::Vec2::Y);
        for sg in 0..=seg {
            let ph = sg as f32 / seg as f32 * std::f32::consts::TAU;
            let (sx, cz) = (ph.sin(), ph.cos());
            v.push(vx(Vec3::new(sx * r, y, cz * r), Vec3::new(sx * nn.x, nn.y, cz * nn.x), sg as f32 / seg as f32, y / top));
        }
    }
    for k in 0..n as u32 - 1 {
        for sg in 0..seg {
            let a = k * (seg + 1) + sg;
            let b = a + seg + 1;
            // wound like the other meshes (the glass tells its near wall from its far one by this)
            ix.extend([a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    (v, ix)
}
/// The beer bottle's profile (metres): 6.5 cm across, 25 cm to the top of the lip.
const BEER_PROFILE: &[(f32, f32)] = &[
    (0.0, 0.006), (0.012, 0.0045), (0.022, 0.0), (0.0295, 0.0015), (0.0322, 0.007), (0.0325, 0.02), (0.0325, 0.148),
    (0.0318, 0.158), (0.0295, 0.169), (0.0255, 0.18), (0.0205, 0.19), (0.0163, 0.2), (0.0142, 0.21), (0.0136, 0.222),
    (0.0136, 0.233), (0.0152, 0.2345), (0.0156, 0.239), (0.0152, 0.243), (0.0138, 0.2445), (0.0, 0.2445),
];
fn pet_profile() -> Vec<(f32, f32)> {
    let (r, h) = (crate::game::R, crate::game::H);
    let mut p = vec![(0.0, 0.007), (0.018, 0.001), (0.03, 0.0), (0.04, 0.003), (r - 0.002, 0.012), (r, 0.024)];
    // the ribs round the body
    for y0 in [0.06f32, 0.09, 0.2] {
        p.extend([(r, y0 - 0.006), (r - 0.0028, y0), (r, y0 + 0.006)]);
    }
    p.extend([
        (r, 0.222), (r - 0.003, 0.238), (r - 0.011, 0.256), (r - 0.021, 0.272), (0.0175, 0.285), (0.0142, 0.293),
        (0.0142, h - 0.022), (0.0185, h - 0.021), (0.0185, h - 0.018), (0.0142, h - 0.017), (0.0142, h - 0.01), (0.0, h - 0.01),
    ]);
    p
}
/// The pijpje's profile (metres): 5.8 cm across, 22 cm high.
const PIJPJE_PROFILE: &[(f32, f32)] = &[
    (0.0, 0.006), (0.011, 0.0045), (0.02, 0.0), (0.0265, 0.0015), (0.0288, 0.007), (0.029, 0.02), (0.029, 0.118),
    (0.0284, 0.128), (0.0262, 0.142), (0.0225, 0.156), (0.0182, 0.168), (0.0148, 0.178), (0.0134, 0.188),
    (0.0132, 0.209), (0.0148, 0.2105), (0.0152, 0.215), (0.0148, 0.2185), (0.0132, 0.22), (0.0, 0.22),
];
/// The steinie's profile (metres): 6.4 cm across, 18.5 cm high.
const STEINIE_PROFILE: &[(f32, f32)] = &[
    (0.0, 0.006), (0.013, 0.0045), (0.023, 0.0), (0.0295, 0.0015), (0.0318, 0.007), (0.032, 0.02), (0.032, 0.1),
    (0.0312, 0.11), (0.0285, 0.12), (0.0235, 0.13), (0.0185, 0.138), (0.0158, 0.146), (0.015, 0.156),
    (0.015, 0.174), (0.0166, 0.1755), (0.017, 0.18), (0.0166, 0.1835), (0.015, 0.185), (0.0, 0.185),
];
/// The beugel's profile (metres): 7 cm across, 25 cm to the top of the lip (the stopper sits on it).
const BEUGEL_PROFILE: &[(f32, f32)] = &[
    (0.0, 0.007), (0.015, 0.005), (0.026, 0.0), (0.033, 0.002), (0.0352, 0.009), (0.0355, 0.022), (0.0355, 0.148),
    (0.0348, 0.16), (0.032, 0.175), (0.027, 0.19), (0.0215, 0.204), (0.0182, 0.216), (0.0172, 0.226),
    (0.0172, 0.236), (0.0198, 0.238), (0.0205, 0.244), (0.0198, 0.25), (0.016, 0.252), (0.0, 0.252),
];
/// The can's profile (metres): 6.6 cm across, 11.5 cm high.
const CAN_PROFILE: &[(f32, f32)] = &[
    (0.0, 0.006), (0.02, 0.0045), (0.025, 0.0), (0.03, 0.0015), (0.033, 0.009), (0.033, 0.1), (0.0305, 0.108),
    (0.0272, 0.1125), (0.0272, 0.115), (0.0262, 0.115), (0.0255, 0.111), (0.0, 0.111),
];
fn build_meshes() -> MeshBuf {
    let mut b = MeshBuf { v: Vec::new(), i: Vec::new(), ranges: [(0, 0, 0); MESH_COUNT], bounds: [(Vec3::ZERO, 0.0); MESH_COUNT] };
    let (v, i) = cube();
    b.add(Mesh::Cube, v, i);
    let (v, i) = sphere(14, 10, false);
    b.add(Mesh::Sphere, v, i);
    let (v, i) = sphere(14, 10, true);
    b.add(Mesh::Hemi, v, i);
    let (v, i) = cylinder(14, 1.0);
    b.add(Mesh::Cyl, v, i);
    let (v, i) = cylinder(12, 0.0);
    b.add(Mesh::Cone, v, i);
    let pl = vec![vx(Vec3::new(-0.5, 0.0, -0.5), Vec3::Y, 0.0, 0.0), vx(Vec3::new(0.5, 0.0, -0.5), Vec3::Y, 1.0, 0.0), vx(Vec3::new(0.5, 0.0, 0.5), Vec3::Y, 1.0, 1.0), vx(Vec3::new(-0.5, 0.0, 0.5), Vec3::Y, 0.0, 1.0)];
    b.add(Mesh::Plane, pl, vec![0, 2, 1, 0, 3, 2]);
    let q = vec![vx(Vec3::new(-0.5, -0.5, 0.0), Vec3::Z, 0.0, 1.0), vx(Vec3::new(0.5, -0.5, 0.0), Vec3::Z, 1.0, 1.0), vx(Vec3::new(0.5, 0.5, 0.0), Vec3::Z, 1.0, 0.0), vx(Vec3::new(-0.5, 0.5, 0.0), Vec3::Z, 0.0, 0.0)];
    b.add(Mesh::Quad, q, vec![0, 1, 2, 0, 2, 3]);
    let (v, i) = fan();
    b.add(Mesh::Fan, v, i);
    let (v, i) = ring(0.97, 1.02, 64);
    b.add(Mesh::RingThin, v, i);
    let (v, i) = ring(0.9, 1.0, 64);
    b.add(Mesh::RingThick, v, i);
    let (v, i) = ring(0.0, 1.0, 32);
    b.add(Mesh::Disc, v, i);
    let (v, i) = cylinder(10, 0.6);
    b.add(Mesh::Trunk, v, i);
    let (v, i) = leaf_cluster(150, 1.0);
    b.add(Mesh::Leaves, v, i);
    let (v, i) = leaf_cluster(60, 1.55);
    b.add(Mesh::LeavesFar, v, i);
    let (p, n, uv, i) = crate::moon::terrain_mesh();
    b.add(Mesh::Terrain, p.iter().zip(n).zip(uv).map(|((p, n), uv)| Vertex { pos: *p, nrm: *n, uv: *uv }).collect(), i.clone());
    let (p, n, i) = crate::moon::rock();
    b.add(Mesh::Rock, p.into_iter().zip(n).map(|(p, n)| Vertex { pos: p, nrm: n, uv: [0.0; 2] }).collect(), i);
    let (v, i) = lathe(BEER_PROFILE, 20);
    b.add(Mesh::Beer, v, i);
    let (v, i) = lathe(&pet_profile(), 24);
    b.add(Mesh::Pet, v, i);
    let (v, i) = lathe(CAN_PROFILE, 20);
    b.add(Mesh::Can, v, i);
    let (v, i) = lathe(PIJPJE_PROFILE, 20);
    b.add(Mesh::Pijpje, v, i);
    let (v, i) = lathe(STEINIE_PROFILE, 20);
    b.add(Mesh::Steinie, v, i);
    let (v, i) = lathe(BEUGEL_PROFILE, 22);
    b.add(Mesh::Beugel, v, i);
    b
}

// ---------- GPU state ----------
const MSAA_WANTED: u32 = 4;
const SHADOW: u32 = 2048;
/// What the scene's alpha holds is how much of what's behind it still shows (AR: the camera's picture;
/// cleared to 1): everything opaque sets it to 0, blended things take their share off it, added light leaves it.
const SOLID: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent::REPLACE,
    alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::Zero, operation: wgpu::BlendOperation::Add },
};
const BLENDED: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendState::ALPHA_BLENDING.color,
    alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
};
const COLOR_FMT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// What the scene is really rendered into, where the device can: light brighter than white survives.
const HDR_FMT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const BLOOM_LEVELS: usize = 5;
const DEPTH_FMT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

pub struct Gfx {
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    ranges: [(u32, u32, i32); MESH_COUNT],
    bounds: [(Vec3, f32); MESH_COUNT],
    inst_buf: wgpu::Buffer,
    inst_cap: usize,
    globals_buf: wgpu::Buffer,
    shadow_globals_buf: wgpu::Buffer,
    scene_bg: wgpu::BindGroup,
    shadow_bg: wgpu::BindGroup,
    shadow_view: wgpu::TextureView,
    p_opaque: wgpu::RenderPipeline,
    /// opaque materials with their own, smaller shader: lit, lawn, sky, leaves (see `pipe_of`)
    p_mat: [wgpu::RenderPipeline; 5],
    /// the moon's surface texture (`moon::surface`), filled the first time the moon is drawn
    moon_tex: wgpu::Texture,
    moon_bg: wgpu::BindGroup,
    moon_ready: bool,
    p_blend: wgpu::RenderPipeline,
    p_add: wgpu::RenderPipeline,
    /// `fs_fx` for the blend and the add pass
    p_fx: [wgpu::RenderPipeline; 2],
    p_shadow: wgpu::RenderPipeline,
    p_blit: wgpu::RenderPipeline,
    p_bright: wgpu::RenderPipeline,
    p_down: wgpu::RenderPipeline,
    p_up: wgpu::RenderPipeline,
    p_copy: wgpu::RenderPipeline,
    bloom_bgl: wgpu::BindGroupLayout,
    hdr: bool,
    color_fmt: wgpu::TextureFormat,
    encode: f32,
    blit_bgl: wgpu::BindGroupLayout,
    blit_smp: wgpu::Sampler,
    blit_cfg: wgpu::Buffer,
    msaa: u32,
    targets: Option<Targets>,
    skin_v: wgpu::Buffer,
    skin_i: wgpu::Buffer,
    skin_buf: wgpu::Buffer,
    skin_bg: wgpu::BindGroup,
    p_skin: wgpu::RenderPipeline,
    nat_v: wgpu::Buffer,
    nat_i: wgpu::Buffer,
    nat_ranges: Vec<(u32, u32)>,
    nat_bounds: Vec<(Vec3, f32)>,
    nat_bg: wgpu::BindGroup,
    p_nature: wgpu::RenderPipeline,
    p_nature_shadow: wgpu::RenderPipeline,
    p_skin_shadow: wgpu::RenderPipeline,
    p_grass: wgpu::RenderPipeline,
    grass_ibuf: wgpu::Buffer,
    timer: Option<GpuTimer>,
    /// AR: the camera's picture, its Y, U and V planes
    cam: CamTex,
    /// new camera textures: the blit's bind group has to be made again
    cam_stale: bool,
}
struct CamTex {
    size: [u32; 2],
    id: u64,
    texs: [wgpu::Texture; 3],
    views: [wgpu::TextureView; 3],
}
impl CamTex {
    fn new(device: &wgpu::Device, size: [u32; 2]) -> Self {
        let mk = |w: u32, h: u32| device.create_texture(&wgpu::TextureDescriptor { label: Some("camera"), size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::R8Unorm, usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST, view_formats: &[] });
        let texs = [mk(size[0], size[1]), mk(size[0] / 2, size[1] / 2), mk(size[0] / 2, size[1] / 2)];
        let views = [0, 1, 2].map(|i| texs[i].create_view(&Default::default()));
        CamTex { size, id: u64::MAX, texs, views }
    }
}
/// GPU time of the shadow and scene passes, where the device has timestamps (`FLUNKI_GPU_TIME` on the desktop).
struct GpuTimer {
    qs: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    /// read-back buffers, each free (0), written this frame (1), being mapped (2) or ready (3)
    bufs: Vec<(wgpu::Buffer, Arc<std::sync::atomic::AtomicU8>)>,
    using: Option<usize>,
    period: f32,
    sum: [f64; 2],
    n: u32,
}
impl GpuTimer {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let qs = device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("timer"), ty: wgpu::QueryType::Timestamp, count: 4 });
        let resolve = device.create_buffer(&wgpu::BufferDescriptor { label: Some("timer resolve"), size: 32, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let bufs = (0..4).map(|_| (device.create_buffer(&wgpu::BufferDescriptor { label: Some("timer read"), size: 32, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }), Arc::new(std::sync::atomic::AtomicU8::new(0)))).collect();
        Some(GpuTimer { qs, resolve, bufs, using: None, period: queue.get_timestamp_period(), sum: [0.0; 2], n: 0 })
    }
    /// Collect finished readings and pick a buffer for this frame (none free: this frame goes untimed).
    fn begin(&mut self, device: &wgpu::Device) {
        use std::sync::atomic::Ordering::SeqCst;
        let _ = device.poll(wgpu::PollType::Poll);
        for (b, st) in &self.bufs {
            match st.load(SeqCst) {
                3 => {
                    let t: Vec<u64> = match b.slice(..).get_mapped_range() {
                        Ok(v) => bytemuck::cast_slice(&v).to_vec(),
                        Err(_) => vec![0; 4],
                    };
                    b.unmap();
                    st.store(0, SeqCst);
                    let ms = |a: u64, z: u64| z.saturating_sub(a) as f64 * self.period as f64 / 1e6;
                    self.sum[0] += ms(t[0], t[1]);
                    self.sum[1] += ms(t[2], t[3]);
                    self.n += 1;
                    if self.n == 120 {
                        crate::app::log_str(&format!("gpu: shadow {:.3} ms, scene {:.3} ms", self.sum[0] / 120.0, self.sum[1] / 120.0));
                        (self.sum, self.n) = ([0.0; 2], 0);
                    }
                }
                1 => {
                    st.store(2, SeqCst);
                    let st = st.clone();
                    b.map_async(wgpu::MapMode::Read, .., move |r| st.store(if r.is_ok() { 3 } else { 0 }, SeqCst));
                }
                _ => {}
            }
        }
        self.using = self.bufs.iter().position(|(_, st)| st.load(SeqCst) == 0);
    }
    fn writes(&self, first: u32) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        self.using.map(|_| wgpu::RenderPassTimestampWrites { query_set: &self.qs, beginning_of_pass_write_index: Some(first), end_of_pass_write_index: Some(first + 1) })
    }
    fn end(&mut self, enc: &mut wgpu::CommandEncoder) {
        if let Some(k) = self.using.take() {
            enc.resolve_query_set(&self.qs, 0..4, &self.resolve, 0);
            enc.copy_buffer_to_buffer(&self.resolve, 0, &self.bufs[k].0, 0, 32);
            self.bufs[k].1.store(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
}
struct Targets {
    size: [u32; 2],
    color_ms: Option<wgpu::TextureView>,
    resolved: wgpu::TextureView,
    depth: wgpu::TextureView,
    blit_bg: wgpu::BindGroup,
    /// the chain, biggest first: its view, and the bind group to read it
    bloom: Vec<(wgpu::TextureView, wgpu::BindGroup)>,
    resolved_bg: Option<wgpu::BindGroup>,
    /// the kept picture for a transition (`FrameData::capture`), and reading the scene to copy it there
    prev: wgpu::TextureView,
    copy_bg: wgpu::BindGroup,
    /// every texture above, to free at once when the size changes (a browser would wait for its
    /// garbage collector, and a few resizes in a row run the GPU out of memory)
    texs: Vec<wgpu::Texture>,
}

fn vertex_layouts() -> [wgpu::VertexBufferLayout<'static>; 2] {
    const VA: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2];
    const IA: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4];
    [
        wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &VA },
        wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Inst>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &IA },
    ]
}

impl Gfx {
    pub fn new(rs: &egui_wgpu::RenderState, model: &crate::model::Model, nature: &crate::nature::Nature) -> Self {
        let device = &rs.device;
        let hf = rs.adapter.get_texture_format_features(HDR_FMT);
        let hdr = hf.allowed_usages.contains(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING) && hf.flags.contains(wgpu::TextureFormatFeatureFlags::FILTERABLE) && hf.flags.contains(wgpu::TextureFormatFeatureFlags::BLENDABLE);
        let color_fmt = if hdr { HDR_FMT } else { COLOR_FMT };
        let fmt_ok = rs.adapter.get_texture_format_features(color_fmt).flags.sample_count_supported(MSAA_WANTED);
        let msaa = if fmt_ok { MSAA_WANTED } else { 1 };
        // phones without Vulkan: the emulator's GLES draws nothing at all with multisampled targets, and such phones can't spare the time anyway
        let msaa = if rs.adapter.get_info().backend == wgpu::Backend::Gl && cfg!(target_os = "android") { 1 } else { msaa };
        let mb = build_meshes();
        let vbuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("verts"), contents: bytemuck::cast_slice(&mb.v), usage: wgpu::BufferUsages::VERTEX });
        let ibuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("idx"), contents: bytemuck::cast_slice(&mb.i), usage: wgpu::BufferUsages::INDEX });
        let inst_cap = 4096;
        let inst_buf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("inst"), size: (inst_cap * std::mem::size_of::<Inst>()) as u64, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let gsize = std::mem::size_of::<Globals>() as u64;
        let globals_buf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("globals"), size: gsize, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let shadow_globals_buf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("sglobals"), size: gsize, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });

        let shadow_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shadow"),
            size: wgpu::Extent3d { width: SHADOW, height: SHADOW, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FMT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_view = shadow_tex.create_view(&Default::default());
        let shadow_smp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow smp"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let uni = |b: u32, vis| wgpu::BindGroupLayoutEntry { binding: b, visibility: vis, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None };
        let vf = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let scene_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene bgl"),
            entries: &[
                uni(0, vf),
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison), count: None },
            ],
        });
        let shadow_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("shadow bgl"), entries: &[uni(0, vf)] });
        let scene_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene bg"),
            layout: &scene_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: globals_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&shadow_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&shadow_smp) },
            ],
        });
        let shadow_bg = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("shadow bg"), layout: &shadow_bgl, entries: &[wgpu::BindGroupEntry { binding: 0, resource: shadow_globals_buf.as_entire_binding() }] });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("scene"), source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()) });
        let blit_sh = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("blit"), source: wgpu::ShaderSource::Wgsl(include_str!("blit.wgsl").into()) });
        let scene_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("scene pl"), bind_group_layouts: &[Some(&scene_bgl)], immediate_size: 0 });
        let shadow_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("shadow pl"), bind_group_layouts: &[Some(&shadow_bgl)], immediate_size: 0 });
        let layouts = vertex_layouts();
        let bufs = [Some(layouts[0].clone()), Some(layouts[1].clone())];
        let prim = wgpu::PrimitiveState { cull_mode: None, ..Default::default() };
        let mk = |label: &str, blend: Option<wgpu::BlendState>, write: bool, fs: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&scene_pl),
                vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &bufs },
                primitive: prim,
                depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH_FMT, depth_write_enabled: Some(write), depth_compare: Some(wgpu::CompareFunction::GreaterEqual), stencil: Default::default(), bias: Default::default() }),
                multisample: wgpu::MultisampleState { count: msaa, ..Default::default() },
                fragment: Some(wgpu::FragmentState { module: &shader, entry_point: Some(fs), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: color_fmt, blend: Some(blend.unwrap_or(SOLID)), write_mask: wgpu::ColorWrites::ALL })] }),
                multiview_mask: None,
                cache: None,
            })
        };
        let p_opaque = mk("opaque", None, true, "fs_main");
        // the moon's ground has a texture of its own (group 1), so a pipeline layout of its own
        let moon_n = crate::moon::TEX as u32;
        let moon_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("moon"),
            size: wgpu::Extent3d { width: moon_n, height: moon_n, depth_or_array_layers: 1 },
            mip_level_count: moon_n.ilog2() + 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let moon_view = moon_tex.create_view(&Default::default());
        let moon_smp = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("moon smp"), address_mode_u: wgpu::AddressMode::Repeat, address_mode_v: wgpu::AddressMode::Repeat, mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, mipmap_filter: wgpu::MipmapFilterMode::Linear, anisotropy_clamp: 8, ..Default::default() });
        let moon_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("moon bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let moon_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("moon bg"),
            layout: &moon_bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&moon_view) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&moon_smp) }],
        });
        let moon_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("moon pl"), bind_group_layouts: &[Some(&scene_bgl), Some(&moon_bgl)], immediate_size: 0 });
        let p_regolith = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fs_regolith"),
            layout: Some(&moon_pl),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &bufs },
            primitive: prim,
            depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH_FMT, depth_write_enabled: Some(true), depth_compare: Some(wgpu::CompareFunction::GreaterEqual), stencil: Default::default(), bias: Default::default() }),
            multisample: wgpu::MultisampleState { count: msaa, ..Default::default() },
            fragment: Some(wgpu::FragmentState { module: &shader, entry_point: Some("fs_regolith"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: color_fmt, blend: Some(SOLID), write_mask: wgpu::ColorWrites::ALL })] }),
            multiview_mask: None,
            cache: None,
        });
        let [a, b, c, d] = ["fs_lit", "fs_lawn", "fs_sky", "fs_leaf"].map(|fs| mk(fs, None, true, fs));
        let p_mat = [a, b, c, d, p_regolith];
        let p_blend = mk("blend", Some(BLENDED), false, "fs_main");
        let additive = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
        };
        let p_add = mk("add", Some(additive), false, "fs_main");
        let p_fx = [mk("fx blend", Some(BLENDED), false, "fs_fx"), mk("fx add", Some(additive), false, "fs_fx")];
        let p_shadow = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("shadow"),
            layout: Some(&shadow_pl),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_shadow"), compilation_options: Default::default(), buffers: &bufs },
            primitive: prim,
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FMT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: wgpu::DepthBiasState { constant: 2, slope_scale: 2.0, clamp: 0.0 },
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState { module: &shader, entry_point: Some("fs_shadow"), compilation_options: Default::default(), targets: &[] }),
            multiview_mask: None,
            cache: None,
        });
        let p_grass = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("grass"),
            layout: Some(&scene_pl),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_grass"), compilation_options: Default::default(), buffers: &[Some(layouts[1].clone())] },
            primitive: prim,
            depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH_FMT, depth_write_enabled: Some(true), depth_compare: Some(wgpu::CompareFunction::GreaterEqual), stencil: Default::default(), bias: Default::default() }),
            multisample: wgpu::MultisampleState { count: msaa, ..Default::default() },
            fragment: Some(wgpu::FragmentState { module: &shader, entry_point: Some("fs_grass"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: color_fmt, blend: Some(SOLID), write_mask: wgpu::ColorWrites::ALL })] }),
            multiview_mask: None,
            cache: None,
        });
        let grass_ibuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("grass idx"), contents: bytemuck::cast_slice(&grass_indices()), usage: wgpu::BufferUsages::INDEX });
        // ---- skinned people ----
        let skin_v = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("skin v"), contents: bytemuck::cast_slice(&model.verts), usage: wgpu::BufferUsages::VERTEX });
        let skin_i = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("skin i"), contents: bytemuck::cast_slice(&model.indices), usage: wgpu::BufferUsages::INDEX });
        let skin_buf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("skin u"), size: SKIN_STRIDE * MAX_SKINS as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        // their clothes, skin and hair: one texture, mipmapped here
        let (aw, ah) = (model.atlas.0, model.atlas.1);
        let mips = aw.min(ah).ilog2() + 1;
        let atlas = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("people"),
            size: wgpu::Extent3d { width: aw, height: ah, depth_or_array_layers: 1 },
            mip_level_count: mips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut level = model.atlas.2.clone();
        let (mut w, mut h) = (aw, ah);
        for mip in 0..mips {
            rs.queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &atlas, mip_level: mip, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                &level,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            if mip + 1 < mips {
                level = half(&level, w as usize, h as usize);
                w /= 2;
                h /= 2;
            }
        }
        let atlas_view = atlas.create_view(&Default::default());
        let atlas_smp = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("people smp"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, mipmap_filter: wgpu::MipmapFilterMode::Linear, anisotropy_clamp: 4, ..Default::default() });
        let skin_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("skin bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::VERTEX, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<SkinUniform>() as u64) }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let skin_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("skin bg"),
            layout: &skin_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &skin_buf, offset: 0, size: wgpu::BufferSize::new(std::mem::size_of::<SkinUniform>() as u64) }) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&atlas_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&atlas_smp) },
            ],
        });
        const SA: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32x4, 4 => Float32x2, 5 => Float32];
        let skin_layout = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<crate::model::SkinVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &SA })];
        let skin_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("skin pl"), bind_group_layouts: &[Some(&scene_bgl), Some(&skin_bgl)], immediate_size: 0 });
        let skin_shadow_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("skin shadow pl"), bind_group_layouts: &[Some(&shadow_bgl), Some(&skin_bgl)], immediate_size: 0 });
        let p_skin = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("skin"),
            layout: Some(&skin_pl),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_skin"), compilation_options: Default::default(), buffers: &skin_layout },
            // its own fragment entry: people are shaded a little differently (see `fs_person`)
            primitive: prim,
            depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH_FMT, depth_write_enabled: Some(true), depth_compare: Some(wgpu::CompareFunction::GreaterEqual), stencil: Default::default(), bias: Default::default() }),
            multisample: wgpu::MultisampleState { count: msaa, ..Default::default() },
            fragment: Some(wgpu::FragmentState { module: &shader, entry_point: Some("fs_person"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: color_fmt, blend: Some(SOLID), write_mask: wgpu::ColorWrites::ALL })] }),
            multiview_mask: None,
            cache: None,
        });
        let p_skin_shadow = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("skin shadow"),
            layout: Some(&skin_shadow_pl),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_skin_shadow"), compilation_options: Default::default(), buffers: &skin_layout },
            primitive: prim,
            depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH_FMT, depth_write_enabled: Some(true), depth_compare: Some(wgpu::CompareFunction::LessEqual), stencil: Default::default(), bias: wgpu::DepthBiasState { constant: 2, slope_scale: 2.0, clamp: 0.0 } }),
            multisample: Default::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        });
        // ---- the park's plants and stones (`nature`): their own vertices, a texture layer each ----
        let nat_v = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("nature v"), contents: bytemuck::cast_slice(&nature.verts), usage: wgpu::BufferUsages::VERTEX });
        let nat_i = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("nature i"), contents: bytemuck::cast_slice(&nature.indices), usage: wgpu::BufferUsages::INDEX });
        let (ns, nl) = (nature.tex.0, nature.tex.1);
        let nmips = ns.ilog2() + 1;
        let nat_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nature"),
            size: wgpu::Extent3d { width: ns, height: ns, depth_or_array_layers: nl },
            mip_level_count: nmips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let layer_bytes = (ns * ns * 4) as usize;
        for l in 0..nl {
            let mut level = nature.tex.2[l as usize * layer_bytes..(l as usize + 1) * layer_bytes].to_vec();
            let mut w = ns;
            for mip in 0..nmips {
                rs.queue.write_texture(
                    wgpu::TexelCopyTextureInfo { texture: &nat_tex, mip_level: mip, origin: wgpu::Origin3d { x: 0, y: 0, z: l }, aspect: wgpu::TextureAspect::All },
                    &level,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(w) },
                    wgpu::Extent3d { width: w, height: w, depth_or_array_layers: 1 },
                );
                if mip + 1 < nmips {
                    level = half(&level, w as usize, w as usize);
                    w /= 2;
                }
            }
        }
        let nat_view = nat_tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let nat_smp = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("nature smp"), address_mode_u: wgpu::AddressMode::Repeat, address_mode_v: wgpu::AddressMode::Repeat, mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, mipmap_filter: wgpu::MipmapFilterMode::Linear, anisotropy_clamp: 4, ..Default::default() });
        let nat_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nature bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let nat_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nature bg"),
            layout: &nat_bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&nat_view) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&nat_smp) }],
        });
        const NA: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 9 => Float32x3, 10 => Float32x2];
        let nat_layout = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<crate::nature::NVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &NA }), Some(layouts[1].clone())];
        let nat_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("nature pl"), bind_group_layouts: &[Some(&scene_bgl), Some(&nat_bgl)], immediate_size: 0 });
        let nat_shadow_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("nature shadow pl"), bind_group_layouts: &[Some(&shadow_bgl), Some(&nat_bgl)], immediate_size: 0 });
        let p_nature = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nature"),
            layout: Some(&nat_pl),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_nature"), compilation_options: Default::default(), buffers: &nat_layout },
            primitive: prim,
            depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH_FMT, depth_write_enabled: Some(true), depth_compare: Some(wgpu::CompareFunction::GreaterEqual), stencil: Default::default(), bias: Default::default() }),
            multisample: wgpu::MultisampleState { count: msaa, ..Default::default() },
            fragment: Some(wgpu::FragmentState { module: &shader, entry_point: Some("fs_nature"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: color_fmt, blend: Some(SOLID), write_mask: wgpu::ColorWrites::ALL })] }),
            multiview_mask: None,
            cache: None,
        });
        let p_nature_shadow = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nature shadow"),
            layout: Some(&nat_shadow_pl),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_nature_shadow"), compilation_options: Default::default(), buffers: &nat_layout },
            primitive: prim,
            depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH_FMT, depth_write_enabled: Some(true), depth_compare: Some(wgpu::CompareFunction::LessEqual), stencil: Default::default(), bias: wgpu::DepthBiasState { constant: 2, slope_scale: 2.0, clamp: 0.0 } }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState { module: &shader, entry_point: Some("fs_nature_shadow"), compilation_options: Default::default(), targets: &[] }),
            multiview_mask: None,
            cache: None,
        });
        let blit_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blit bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 3, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                uni(2, wgpu::ShaderStages::FRAGMENT),
                wgpu::BindGroupLayoutEntry { binding: 4, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 5, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 6, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 7, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
            ],
        });
        let bloom_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bloom bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let bloom_sh = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("bloom"), source: wgpu::ShaderSource::Wgsl(include_str!("bloom.wgsl").into()) });
        let bloom_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("bloom pl"), bind_group_layouts: &[Some(&bloom_bgl)], immediate_size: 0 });
        let bloom_p = |entry: &str, blend: Option<wgpu::BlendState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("bloom"),
                layout: Some(&bloom_pl),
                vertex: wgpu::VertexState { module: &bloom_sh, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState { module: &bloom_sh, entry_point: Some(entry), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: if hdr { HDR_FMT } else { COLOR_FMT }, blend, write_mask: wgpu::ColorWrites::ALL })] }),
                multiview_mask: None,
                cache: None,
            })
        };
        let add = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let (p_bright, p_down, p_up) = (bloom_p("fs_bright", None), bloom_p("fs_down", None), bloom_p("fs_up", Some(wgpu::BlendState { color: add, alpha: add })));
        let p_copy = bloom_p("fs_copy", None);
        let blit_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("blit pl"), bind_group_layouts: &[Some(&blit_bgl)], immediate_size: 0 });
        let p_blit = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("blit"),
            layout: Some(&blit_pl),
            vertex: wgpu::VertexState { module: &blit_sh, entry_point: Some("vs_blit"), compilation_options: Default::default(), buffers: &[] },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState { module: &blit_sh, entry_point: Some("fs_blit"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: rs.target_format, blend: None, write_mask: wgpu::ColorWrites::ALL })] }),
            multiview_mask: None,
            cache: None,
        });
        let blit_smp = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("blit smp"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let encode = if rs.target_format.is_srgb() { 0.0f32 } else { 1.0 };
        let blit_cfg = device.create_buffer(&wgpu::BufferDescriptor { label: Some("blit cfg"), size: 80, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let cam = CamTex::new(device, [2, 2]);
        log::info!("renderer ready: {:?}, msaa {msaa}, hdr {hdr}, target {:?}", rs.adapter.get_info().backend, rs.target_format);
        Gfx { vbuf, ibuf, ranges: mb.ranges, bounds: mb.bounds, inst_buf, inst_cap, globals_buf, shadow_globals_buf, scene_bg, shadow_bg, shadow_view, p_opaque, p_mat, moon_tex, moon_bg, moon_ready: false, p_blend, p_add, p_fx, p_shadow, p_blit, p_bright, p_down, p_up, p_copy, bloom_bgl, hdr, color_fmt, encode, blit_bgl, blit_smp, blit_cfg, msaa, targets: None, skin_v, skin_i, skin_buf, skin_bg, p_skin, p_skin_shadow, nat_v, nat_i, nat_ranges: nature.ranges.clone(), nat_bounds: nature.bounds.clone(), nat_bg, p_nature, p_nature_shadow, p_grass, grass_ibuf, timer: GpuTimer::new(device, &rs.queue), cam, cam_stale: false }
    }

    fn ensure_targets(&mut self, device: &wgpu::Device, size: [u32; 2]) {
        let size = [size[0].max(1), size[1].max(1)];
        if self.targets.as_ref().map_or(false, |t| t.size == size) && !self.cam_stale {
            return;
        }
        self.cam_stale = false;
        if let Some(old) = self.targets.take() {
            for t in old.texs {
                t.destroy();
            }
        }
        let ext = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
        let texs = std::cell::RefCell::new(Vec::new());
        let tex = |label, fmt, samples, usage| {
            let t = device.create_texture(&wgpu::TextureDescriptor { label: Some(label), size: ext, mip_level_count: 1, sample_count: samples, dimension: wgpu::TextureDimension::D2, format: fmt, usage, view_formats: &[] });
            let v = t.create_view(&Default::default());
            texs.borrow_mut().push(t);
            v
        };
        let color_ms = (self.msaa > 1).then(|| tex("color ms", self.color_fmt, self.msaa, wgpu::TextureUsages::RENDER_ATTACHMENT));
        let resolved = tex("resolved", self.color_fmt, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING);
        let depth = tex("depth", DEPTH_FMT, self.msaa, wgpu::TextureUsages::RENDER_ATTACHMENT);
        // the bloom chain starts at half size and halves from there
        let read = |v: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bloom bg"),
                layout: &self.bloom_bgl,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(v) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.blit_smp) }],
            })
        };
        let mut bloom = Vec::new();
        if self.hdr {
            let (mut w, mut h) = (size[0], size[1]);
            for _ in 0..BLOOM_LEVELS {
                w = (w / 2).max(1);
                h = (h / 2).max(1);
                let t = device.create_texture(&wgpu::TextureDescriptor { label: Some("bloom"), size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: HDR_FMT, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[] });
                let v = t.create_view(&Default::default());
                texs.borrow_mut().push(t);
                let bg = read(&v);
                bloom.push((v, bg));
            }
        }
        let resolved_bg = self.hdr.then(|| read(&resolved));
        let copy_bg = read(&resolved);
        let prev = tex("prev", self.color_fmt, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING);
        let bloom_view = bloom.first().map_or(&resolved, |b| &b.0);
        let blit_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("blit bg"),
            layout: &self.blit_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&resolved) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.blit_smp) },
                wgpu::BindGroupEntry { binding: 2, resource: self.blit_cfg.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(bloom_view) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&prev) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&self.cam.views[0]) },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(&self.cam.views[1]) },
                wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(&self.cam.views[2]) },
            ],
        });
        let texs = texs.into_inner();
        self.targets = Some(Targets { size, color_ms, resolved, depth, blit_bg, bloom, resolved_bg, prev, copy_bg, texs });
    }

    /// The park's plants and stones of one pass (0 shadow, 1 scene); bind group 0 is set already.
    fn draw_nature(&self, rp: &mut wgpu::RenderPass<'_>, runs: &[(u8, u16, u32, u32)], pass: u8) {
        if !runs.iter().any(|r| r.0 == pass) {
            return;
        }
        rp.set_pipeline(if pass == 0 { &self.p_nature_shadow } else { &self.p_nature });
        rp.set_bind_group(1, &self.nat_bg, &[]);
        rp.set_vertex_buffer(0, self.nat_v.slice(..));
        rp.set_vertex_buffer(1, self.inst_buf.slice(..));
        rp.set_index_buffer(self.nat_i.slice(..), wgpu::IndexFormat::Uint32);
        for &(_, id, first, n) in runs.iter().filter(|r| r.0 == pass) {
            let (i0, count) = self.nat_ranges[id as usize];
            rp.draw_indexed(i0..i0 + count, 0, first..first + n);
        }
    }

    /// AR: the newest camera picture into its textures.
    fn upload_cam(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, img: &crate::ar::CamImage) {
        if self.cam.id == img.id {
            return;
        }
        if self.cam.size != [img.w, img.h] {
            for t in &self.cam.texs {
                t.destroy();
            }
            self.cam = CamTex::new(device, [img.w, img.h]);
            self.cam_stale = true;
        }
        self.cam.id = img.id;
        let (w, h) = (img.w as usize, img.h as usize);
        let q = (w / 2) * (h / 2);
        let planes = [(0, w, h), (w * h, w / 2, h / 2), (w * h + q, w / 2, h / 2)];
        for (k, &(at, pw, ph)) in planes.iter().enumerate() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &self.cam.texs[k], mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                &img.yuv[at..at + pw * ph],
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(pw as u32), rows_per_image: Some(ph as u32) },
                wgpu::Extent3d { width: pw as u32, height: ph as u32, depth_or_array_layers: 1 },
            );
        }
    }

    fn render(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, size: [u32; 2], f: &FrameData) {
        if let Some(bg) = &f.ar {
            self.upload_cam(device, queue, &bg.img);
        }
        self.ensure_targets(device, size);
        if let Some(tm) = self.timer.as_mut() {
            tm.begin(device);
        }
        // only what each pass can see: the camera's frustum for the scene, the light's for the shadow map
        let cam_fr = Frustum::new(Mat4::from_cols_array_2d(&f.globals.view_proj), false);
        let light_fr = Frustum::new(Mat4::from_cols_array_2d(&f.globals.light_vp), true);
        let bounds = &self.bounds;
        let sphere = |m: Mesh, i: &Inst| {
            let (c, r) = bounds[m as usize];
            let mm = Mat4::from_cols_array_2d(&i.m);
            let k = mm.x_axis.truncate().length().max(mm.y_axis.truncate().length()).max(mm.z_axis.truncate().length());
            // leaves sway in the wind
            let sway = if i.params[0] == kind::LEAF { 0.05 } else { 0.0 };
            // a trail piece's matrix is its corners: round the last one, a piece is far shorter than a metre
            if i.params[0] == kind::TRAIL {
                return (mm.w_axis.truncate(), 1.0);
            }
            (mm.transform_point3(c), r * k + sway)
        };
        let mut casters: Vec<(Mesh, &Inst)> = Vec::new();
        let mut opaque: Vec<(u8, u8, Mesh, &Inst)> = Vec::new();
        let cam = Vec3::from_slice(&f.globals.cam_pos[..3]);
        for (m, i) in &f.list.opaque {
            let (c, r) = sphere(*m, i);
            let m = &if *m == Mesh::Leaves && c.distance(cam) > f.leaves_far + r { Mesh::LeavesFar } else { *m };
            if f.shadows && i.params[2] >= 0.5 && light_fr.sees(c, r) {
                casters.push((*m, i));
            }
            if cam_fr.sees(c, r) {
                // the lawn and the sky go last: whatever stands in front of them hides their pixels before they're shaded
                let rank = if i.params[0] == kind::SKY { 2 } else if i.params[0] == kind::GRASS { 1 } else { 0 };
                opaque.push((rank, pipe_of(i.params[0]), *m, i));
            }
        }
        // glass with something in it casts a shadow too (a puff's params.z is its age: it never casts, or
        // its whole card would, a big square shadow)
        for (m, i) in &f.list.blend {
            if f.shadows && i.params[2] >= 0.5 && i.params[0] != kind::PUFF {
                let (c, r) = sphere(*m, i);
                if light_fr.sees(c, r) {
                    casters.push((*m, i));
                }
            }
        }
        casters.sort_by_key(|(m, _)| *m);
        opaque.sort_by_key(|(rank, pipe, m, _)| (*rank, *pipe, *m));
        let mut blend: Vec<(f32, Mesh, &Inst)> = f.list.blend.iter().filter(|(m, i)| { let (c, r) = sphere(*m, i); cam_fr.sees(c, r) }).map(|(m, i)| (Vec3::new(i.m[3][0], i.m[3][1], i.m[3][2]).distance_squared(cam), *m, i)).collect();
        blend.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut all: Vec<Inst> = Vec::with_capacity(casters.len() + opaque.len() + blend.len() + f.list.add.len());
        // pass (0 shadow, 1 opaque, 4 opaque behind the grass, 2 blend, 3 add), pipeline (see `pipe_of`), mesh, start, count
        let mut runs: Vec<(u8, u8, Mesh, u32, u32)> = Vec::new();
        let mut push = |pass: u8, pipe: u8, m: Mesh, i: &Inst, all: &mut Vec<Inst>, runs: &mut Vec<(u8, u8, Mesh, u32, u32)>| {
            let idx = all.len() as u32;
            all.push(*i);
            if let Some(last) = runs.last_mut() {
                if last.0 == pass && last.1 == pipe && last.2 == m && last.3 + last.4 == idx {
                    last.4 += 1;
                    return;
                }
            }
            runs.push((pass, pipe, m, idx, 1));
        };
        for (m, i) in casters {
            push(0, 0, m, i, &mut all, &mut runs);
        }
        for (rank, pipe, m, i) in opaque {
            push(if rank == 0 { 1 } else { 4 }, pipe, m, i, &mut all, &mut runs);
        }
        for (_, m, i) in blend {
            push(2, pipe_of_fx(i.params[0]), m, i, &mut all, &mut runs);
        }
        for (m, i) in &f.list.add {
            let (c, r) = sphere(*m, i);
            if cam_fr.sees(c, r) {
                push(3, pipe_of_fx(i.params[0]), *m, i, &mut all, &mut runs);
            }
        }
        // the park's plants and stones: what's in view and not too far, sorted by model
        let mut ncast: Vec<(u16, &Inst)> = Vec::new();
        let mut nview: Vec<(u16, &Inst)> = Vec::new();
        for (id, i) in &f.list.nature {
            let Some(&(c, r)) = self.nat_bounds.get(*id as usize) else { continue };
            let mm = Mat4::from_cols_array_2d(&i.m);
            let k = mm.x_axis.truncate().length().max(mm.y_axis.truncate().length()).max(mm.z_axis.truncate().length());
            // what the wind moves goes a little outside its mesh
            let (c, r) = (mm.transform_point3(c), r * k * 1.05 + 0.1);
            if i.params[1] > 0.0 && c.distance(cam) - r > i.params[1] {
                continue;
            }
            if f.shadows && i.params[2] >= 0.5 && light_fr.sees(c, r) {
                ncast.push((*id, i));
            }
            if cam_fr.sees(c, r) {
                nview.push((*id, i));
            }
        }
        ncast.sort_by_key(|x| x.0);
        nview.sort_by_key(|x| x.0);
        // pass (0 shadow, 1 scene), model, first instance, instances
        let mut nruns: Vec<(u8, u16, u32, u32)> = Vec::new();
        for (pass, list) in [(0u8, &ncast), (1, &nview)] {
            for (id, i) in list.iter() {
                let idx = all.len() as u32;
                all.push(**i);
                match nruns.last_mut() {
                    Some(last) if last.0 == pass && last.1 == *id && last.2 + last.3 == idx => last.3 += 1,
                    _ => nruns.push((pass, *id, idx, 1)),
                }
            }
        }
        // grass: the tiles round the camera that it can see, nearest first, so blades hide those behind
        // them before they're shaded. Further tiles get fewer blades and simpler ones
        let mut grass_runs: Vec<(u32, u32, u32, u32)> = Vec::new(); // first index, indices, first instance, instances
        if f.grass > 0.0 {
            let mut tiles: Vec<(usize, u32, i32, i32)> = Vec::new();
            let (lo, hi) = (((cam - Vec3::splat(GRASS_FAR)) / GRASS_TILE).floor(), ((cam + Vec3::splat(GRASS_FAR)) / GRASS_TILE).floor());
            for iz in lo.z as i32..=hi.z as i32 {
                for ix in lo.x as i32..=hi.x as i32 {
                    let (x0, z0) = (ix as f32 * GRASS_TILE, iz as f32 * GRASS_TILE);
                    let near = Vec3::new(cam.x.clamp(x0, x0 + GRASS_TILE), 0.0, cam.z.clamp(z0, z0 + GRASS_TILE));
                    let d = near.distance(cam);
                    if d > GRASS_FAR || !cam_fr.sees(Vec3::new(x0 + GRASS_TILE * 0.5, 0.1, z0 + GRASS_TILE * 0.5), GRASS_TILE * 0.75) {
                        continue;
                    }
                    let n = GRASS_NB as f32 * f.grass * (GRASS_D0 / d.max(0.01)).powf(1.5).min(1.0);
                    let count = ((n / 64.0).ceil() as u32 * 64).clamp(64, GRASS_NB);
                    let shape = if d < 6.0 { 0 } else if d < 14.0 { 1 } else { 2 };
                    tiles.push((shape, count, ix, iz));
                }
            }
            tiles.sort_by_key(|&(shape, count, _, _)| (shape, std::cmp::Reverse(count)));
            for (shape, count, ix, iz) in tiles {
                let idx = all.len() as u32;
                let mut m = [[0.0f32; 4]; 4];
                m[3] = [ix as f32, 0.0, iz as f32, 1.0];
                all.push(Inst { m, color: [f.grass, 0.0, 0.0, 0.0], params: [kind::BLADE, 0.0, 0.0, 0.0] });
                let (first, per) = GRASS_SHAPES[shape];
                if let Some(last) = grass_runs.last_mut() {
                    if last.0 == first && last.1 == count * per && last.2 + last.3 == idx {
                        last.3 += 1;
                        continue;
                    }
                }
                grass_runs.push((first, count * per, idx, 1));
            }
        }
        if all.len() > self.inst_cap {
            self.inst_cap = all.len().next_power_of_two();
            self.inst_buf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("inst"), size: (self.inst_cap * std::mem::size_of::<Inst>()) as u64, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        }
        if !all.is_empty() {
            queue.write_buffer(&self.inst_buf, 0, bytemuck::cast_slice(&all));
        }
        // cam_pos.w tells the scene shader whether the film curve comes later, in the final copy
        let mut gl = f.globals;
        gl.cam_pos[3] = if self.hdr { 2.0 } else { 1.0 };
        // misc.y is the shadow map's texel size: 0 tells the shader there is no shadow map this frame
        if !f.shadows {
            gl.misc[1] = 0.0;
        }
        queue.write_buffer(&self.globals_buf, 0, bytemuck::bytes_of(&gl));
        let b = gl.misc[2];
        let lens = if f.bloom { f.lens } else { 0.0 };
        let aspect = size[0] as f32 / size[1].max(1) as f32;
        queue.write_buffer(&self.blit_cfg, 0, bytemuck::cast_slice(&[self.encode, if self.hdr { 1.0 } else { 0.0 }, if f.bloom { 0.05 * (1.0 + 1.6 * lens) } else { 0.0 }, lens, b, gl.grade[0], gl.grade[1], gl.grade[2], aspect, if f.wipe.is_some() { 1.0 } else { 0.0 }, f.wipe.map_or(0.0, |w| w.0), f.wipe.map_or(0.0, |w| w.1)]));
        // AR: where the camera's picture is behind each pixel of the screen (row x's w: AR on)
        let mut m = f.ar.as_ref().map_or([0.0; 8], |bg| bg.map);
        m[3] = if f.ar.is_some() { 1.0 } else { 0.0 };
        queue.write_buffer(&self.blit_cfg, 48, bytemuck::cast_slice(&m));
        let nskin = f.list.skinned.len().min(MAX_SKINS);

        for (k, sd) in f.list.skinned.iter().take(nskin).enumerate() {
            let mut u = SkinUniform { bones: [[[0.0; 4]; 4]; MAX_BONES], colors: sd.colors, misc: [sd.stripe, 0.0, 0.0, 0.0] };
            for (b, m) in sd.bones.iter().take(MAX_BONES).enumerate() {
                u.bones[b] = m.to_cols_array_2d();
            }
            queue.write_buffer(&self.skin_buf, k as u64 * SKIN_STRIDE, bytemuck::bytes_of(&u));
        }
        queue.write_buffer(&self.shadow_globals_buf, 0, bytemuck::bytes_of(&f.globals));

        // the moon's texture, the first time the moon is drawn: with its mipmaps (averaged slopes and heights
        // are what a smaller copy should hold)
        if !self.moon_ready && runs.iter().any(|r| r.1 == 5) {
            let mut level = crate::moon::surface_tex().to_vec();
            let mut w = crate::moon::TEX as u32;
            for mip in 0..self.moon_tex.mip_level_count() {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo { texture: &self.moon_tex, mip_level: mip, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    &level,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(w) },
                    wgpu::Extent3d { width: w, height: w, depth_or_array_layers: 1 },
                );
                if w > 1 {
                    level = half(&level, w as usize, w as usize);
                    w /= 2;
                }
            }
            self.moon_ready = true;
        }
        let moon_bg = &self.moon_bg;
        // `pipes`: switch to each run's own pipeline (the opaque passes); without, the one already set is used
        let draw = |rp: &mut wgpu::RenderPass<'_>, ranges: &[(u32, u32, i32); MESH_COUNT], pass: u8, pipes: Option<(&wgpu::RenderPipeline, &[wgpu::RenderPipeline])>| {
            let mut cur = u8::MAX;
            for r in runs.iter().filter(|r| r.0 == pass) {
                if let Some((generic, mat)) = pipes {
                    if r.1 != cur {
                        cur = r.1;
                        rp.set_pipeline(if cur == 0 { generic } else { &mat[cur as usize - 1] });
                        if cur == 5 && mat.len() == 5 {
                            rp.set_bind_group(1, moon_bg, &[]);
                        }
                    }
                }
                let (first, count, base) = ranges[r.2 as usize];
                rp.draw_indexed(first..first + count, base, r.3..r.3 + r.4);
            }
        };
        // 1) sun shadow map
        if f.shadows {
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &self.shadow_view, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }), stencil_ops: None }),
                timestamp_writes: self.timer.as_ref().and_then(|tm| tm.writes(0)),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rp.set_pipeline(&self.p_shadow);
            rp.set_bind_group(0, &self.shadow_bg, &[]);
            rp.set_vertex_buffer(0, self.vbuf.slice(..));
            rp.set_vertex_buffer(1, self.inst_buf.slice(..));
            rp.set_index_buffer(self.ibuf.slice(..), wgpu::IndexFormat::Uint32);
            draw(&mut rp, &self.ranges, 0, None);
            rp.set_pipeline(&self.p_skin_shadow);
            rp.set_vertex_buffer(0, self.skin_v.slice(..));
            rp.set_index_buffer(self.skin_i.slice(..), wgpu::IndexFormat::Uint32);
            for (k, sd) in f.list.skinned.iter().take(nskin).enumerate() {
                rp.set_bind_group(1, &self.skin_bg, &[(k as u64 * SKIN_STRIDE) as u32]);
                for &(first, n) in sd.parts.iter().filter(|p| p.1 > 0) {
                    rp.draw_indexed(first..first + n, 0, 0..1);
                }
            }
            self.draw_nature(&mut rp, &nruns, 0);
        }
        // 2) the scene
        let t = self.targets.as_ref().unwrap();
        let (view, resolve) = match &t.color_ms {
            Some(ms) => (ms, Some(&t.resolved)),
            None => (&t.resolved, None),
        };
        let c = f.clear;
        let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: resolve,
                // with MSAA only the resolved picture is kept: on a phone's tiled GPU the samples then never leave the chip
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: c[0] as f64, g: c[1] as f64, b: c[2] as f64, a: 1.0 }), store: if resolve.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store } },
            })],
            // reversed-Z: 1 is near, 0 is infinitely far; with a float depth buffer that keeps small gaps apart at any distance
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &t.depth, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Discard }), stencil_ops: None }),
            timestamp_writes: self.timer.as_ref().and_then(|tm| tm.writes(2)),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rp.set_bind_group(0, &self.scene_bg, &[]);
        rp.set_vertex_buffer(0, self.vbuf.slice(..));
        rp.set_vertex_buffer(1, self.inst_buf.slice(..));
        rp.set_index_buffer(self.ibuf.slice(..), wgpu::IndexFormat::Uint32);
        draw(&mut rp, &self.ranges, 1, Some((&self.p_opaque, &self.p_mat)));
        if nruns.iter().any(|r| r.0 == 1) {
            rp.set_bind_group(0, &self.scene_bg, &[]);
            self.draw_nature(&mut rp, &nruns, 1);
            rp.set_vertex_buffer(0, self.vbuf.slice(..));
            rp.set_vertex_buffer(1, self.inst_buf.slice(..));
            rp.set_index_buffer(self.ibuf.slice(..), wgpu::IndexFormat::Uint32);
        }
        if !grass_runs.is_empty() {
            rp.set_pipeline(&self.p_grass);
            rp.set_vertex_buffer(0, self.inst_buf.slice(..));
            rp.set_index_buffer(self.grass_ibuf.slice(..), wgpu::IndexFormat::Uint32);
            for &(first, n, i0, ni) in &grass_runs {
                rp.draw_indexed(first..first + n, 0, i0..i0 + ni);
            }
            rp.set_vertex_buffer(0, self.vbuf.slice(..));
            rp.set_vertex_buffer(1, self.inst_buf.slice(..));
            rp.set_index_buffer(self.ibuf.slice(..), wgpu::IndexFormat::Uint32);
        }
        draw(&mut rp, &self.ranges, 4, Some((&self.p_opaque, &self.p_mat)));
        rp.set_pipeline(&self.p_skin);
        rp.set_vertex_buffer(0, self.skin_v.slice(..));
        rp.set_index_buffer(self.skin_i.slice(..), wgpu::IndexFormat::Uint32);
        for (k, sd) in f.list.skinned.iter().take(nskin).enumerate() {
            rp.set_bind_group(1, &self.skin_bg, &[(k as u64 * SKIN_STRIDE) as u32]);
            for &(first, n) in sd.parts.iter().filter(|p| p.1 > 0) {
                rp.draw_indexed(first..first + n, 0, 0..1);
            }
        }
        rp.set_vertex_buffer(0, self.vbuf.slice(..));
        rp.set_vertex_buffer(1, self.inst_buf.slice(..));
        rp.set_index_buffer(self.ibuf.slice(..), wgpu::IndexFormat::Uint32);
        draw(&mut rp, &self.ranges, 2, Some((&self.p_blend, std::slice::from_ref(&self.p_fx[0]))));
        draw(&mut rp, &self.ranges, 3, Some((&self.p_add, std::slice::from_ref(&self.p_fx[1]))));
        drop(rp);
        if let Some(tm) = self.timer.as_mut() {
            tm.end(enc);
        }
        // 3) bloom: down the chain, keeping what's bright, then back up adding it together
        if let (true, true, Some(first)) = (self.hdr, f.bloom, t.resolved_bg.as_ref()) {
            let pass = |enc: &mut wgpu::CommandEncoder, p: &wgpu::RenderPipeline, from: &wgpu::BindGroup, to: &wgpu::TextureView, keep: bool| {
                let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("bloom"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: to,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: if keep { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color::BLACK) }, store: wgpu::StoreOp::Store },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                rp.set_pipeline(p);
                rp.set_bind_group(0, from, &[]);
                rp.draw(0..3, 0..1);
            };
            pass(enc, &self.p_bright, first, &t.bloom[0].0, false);
            for i in 1..t.bloom.len() {
                pass(enc, &self.p_down, &t.bloom[i - 1].1, &t.bloom[i].0, false);
            }
            for i in (0..t.bloom.len() - 1).rev() {
                pass(enc, &self.p_up, &t.bloom[i + 1].1, &t.bloom[i].0, true);
            }
        }
        // 4) keep this picture for a transition to the next one
        if f.capture {
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("keep"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &t.prev, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rp.set_pipeline(&self.p_copy);
            rp.set_bind_group(0, &t.copy_bg, &[]);
            rp.draw(0..3, 0..1);
        }
    }
}

/// Which opaque pipeline draws a material: 0 the shader with every material, 1.. one of `Gfx::p_mat`.
/// The effects (puffs, the ball's streaks) have their own fragment entry point, `fs_fx`, in the blend and add passes.
fn pipe_of_fx(k: f32) -> u8 {
    (k >= kind::PUFF && k <= kind::TRAIL) as u8
}

fn pipe_of(k: f32) -> u8 {
    match k as u32 {
        0 => 1,
        3 => 2,
        5 => 3,
        14 => 4,
        19 => 5,
        _ => 0,
    }
}

/// The planes round what a camera (or the light) sees, pointing inwards, for culling.
struct Frustum([glam::Vec4; 6]);
impl Frustum {
    /// `far`: the projection has a far plane (the light's); the camera's reversed-Z one goes on forever.
    fn new(vp: Mat4, far: bool) -> Self {
        let (r0, r1, r2, r3) = (vp.row(0), vp.row(1), vp.row(2), vp.row(3));
        let n = |p: glam::Vec4| p / p.truncate().length().max(1e-6);
        // depth runs 0..1: the camera's near plane is at z = w (reversed), the light's at z = 0
        let (near, back) = if far { (n(r2), n(r3 - r2)) } else { (n(r3 - r2), glam::Vec4::new(0.0, 0.0, 0.0, 1.0)) };
        Frustum([n(r3 + r0), n(r3 - r0), n(r3 + r1), n(r3 - r1), near, back])
    }
    fn sees(&self, c: Vec3, r: f32) -> bool {
        self.0.iter().all(|p| p.truncate().dot(c) + p.w >= -r)
    }
}

/// One frame's 3D scene, handed to egui as a paint callback.
pub struct SceneCallback(pub Arc<FrameData>);

impl egui_wgpu::CallbackTrait for SceneCallback {
    fn prepare(&self, device: &wgpu::Device, queue: &wgpu::Queue, sd: &egui_wgpu::ScreenDescriptor, enc: &mut wgpu::CommandEncoder, res: &mut egui_wgpu::CallbackResources) -> Vec<wgpu::CommandBuffer> {
        if let Some(gfx) = res.get_mut::<Gfx>() {
            // phones with a very sharp screen render the 3D a little below native resolution
            let k = (1.75 / sd.pixels_per_point).min(1.0) * self.0.scale.clamp(0.4, 1.0);
            let size = [(sd.size_in_pixels[0] as f32 * k) as u32, (sd.size_in_pixels[1] as f32 * k) as u32];
            gfx.render(device, queue, enc, size, &self.0);
        }
        Vec::new()
    }
    fn paint(&self, _info: egui::PaintCallbackInfo, rp: &mut wgpu::RenderPass<'static>, res: &egui_wgpu::CallbackResources) {
        let Some(gfx) = res.get::<Gfx>() else { return };
        let Some(t) = gfx.targets.as_ref() else { return };
        rp.set_pipeline(&gfx.p_blit);
        rp.set_bind_group(0, &t.blit_bg, &[]);
        rp.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod shader_tests {
    /// The scene shader must validate and translate to GLSL ES 3.0 (what WebGL2 runs).
    #[test]
    fn shaders_validate_and_translate() {
        for (name, src) in [("scene", include_str!("shader.wgsl")), ("blit", include_str!("blit.wgsl")), ("bloom", include_str!("bloom.wgsl"))] {
            let module = naga::front::wgsl::parse_str(src).unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(src)));
            let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
                .validate(&module)
                .unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(src)));
            for ep in &module.entry_points {
                let mut out = String::new();
                let opts = naga::back::glsl::Options { version: naga::back::glsl::Version::Embedded { version: 300, is_webgl: true }, ..Default::default() };
                let pipe = naga::back::glsl::PipelineOptions { shader_stage: ep.stage, entry_point: ep.name.clone(), multiview: None };
                let mut w = naga::back::glsl::Writer::new(&mut out, &module, &info, &opts, &pipe, naga::proc::BoundsCheckPolicies::default()).unwrap_or_else(|e| panic!("{name}/{}: {e:?}", ep.name));
                w.write().unwrap_or_else(|e| panic!("{name}/{}: {e:?}", ep.name));
            }
            mixed_bitwise(name, src);
        }
    }
    /// Chrome's WebGPU (Tint) turns down `a * b ^ c`: a bitwise operator (`^`, `|`, `&`) next to any other
    /// one without brackets round it. naga takes it, so it's checked here, a line at a time.
    fn mixed_bitwise(name: &str, src: &str) {
        for (n, line) in src.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            let b = code.as_bytes();
            // the operators at each bracket depth
            let mut stack: Vec<(bool, bool)> = vec![(false, false)];
            let mut bad = false;
            let mut i = 0;
            let mut prev_operand = false;
            while i < b.len() {
                let c = b[i] as char;
                let two = if i + 1 < b.len() { &code[i..i + 2] } else { "" };
                if two == "&&" || two == "||" || two == "<<" || two == ">>" || two == "==" || two == "!=" || two == "<=" || two == ">=" || two == "->" {
                    if two == "<<" || two == ">>" {
                        stack.last_mut().unwrap().1 = true;
                    }
                    i += 2;
                    prev_operand = false;
                    continue;
                }
                match c {
                    '(' | '[' => stack.push((false, false)),
                    ')' | ']' => {
                        let g = stack.pop().unwrap_or_default();
                        bad |= g.0 && g.1;
                        if stack.is_empty() {
                            stack.push((false, false));
                        }
                    }
                    '^' | '|' | '&' => stack.last_mut().unwrap().0 = true,
                    '*' | '/' | '%' | '+' => stack.last_mut().unwrap().1 = true,
                    '-' if prev_operand => stack.last_mut().unwrap().1 = true,
                    _ => {}
                }
                if !c.is_whitespace() {
                    prev_operand = c.is_alphanumeric() || c == '_' || c == ')' || c == ']' || c == '.';
                }
                i += 1;
            }
            let g = stack[0];
            bad |= g.0 && g.1;
            assert!(!bad, "{name}.wgsl line {}: put brackets round the bitwise part (Chrome's WebGPU won't take it): {}", n + 1, line.trim());
        }
    }
}
