//! RoboMaster 2027 LED dot-matrix armor module (Spec V1.1.0, Section 3.6 & Appendix 3).
//!
//! Geometry follows Fig. 3-16 ("装甲模块示意图"):
//! - Outer body: 141 mm wide across side grip ears (135 mm body), 125 mm along the 15° tilted face,
//!   136 mm overall height including top M4 mounting tabs.
//! - Recessed display bezel: 2.5 mm front lip overhang (Section A-A) opening onto a dark smoked
//!   acrylic octagonal panel (116 mm × 104 mm flat aperture).
//! - Effective hit-detection region `[1]`: 111 mm × 96 mm chamfered octagon (101 mm × 86 mm
//!   straight edges, 5 mm 45° corner chamfers).
//! - Dot-matrix LEDs (Appendix 3, Figs. 3–14): 64 octagonal border LEDs (16 top, 16 bottom,
//!   14 left, 14 right, 4 corner chamfer LEDs) + 16 × 14 interior dot-matrix at 6.45 mm pitch.

use crate::robomaster::prelude::{ArmorLabel, Team};
use avian3d::prelude::Collider;
use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::pbr::StandardMaterial;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use std::collections::HashMap;

// Physical dimensions in meters (RoboMaster 2027 Robot Construction Specification V1.1.0, Fig. 3-16).
pub const OUTER_BODY_HALF_W: f32 = 0.0675; // 135 mm body width
pub const OUTER_EAR_HALF_W: f32 = 0.0705; // 141 mm width across side grip ears
pub const OUTER_BODY_HALF_H: f32 = 0.0625; // 125 mm height along the 15° tilted face
pub const OUTER_CORNER_CHAMFER: f32 = 0.0110;
const EAR_FLAT_HALF_H: f32 = 0.0300;
const EAR_TAPER_HALF_H: f32 = 0.0340;

pub const BEZEL_RECESS_DEPTH: f32 = 0.0025; // 2.5 mm Section A-A front overhang
pub const HOUSING_BACK_Z: f32 = -0.0155; // 18 mm total housing thickness (+2.5 mm .. -15.5 mm)

const BEZEL_LIP_HALF_W: f32 = 0.0605; // 121 mm outer bevel lip
const BEZEL_LIP_HALF_H: f32 = 0.0545; // 109 mm outer bevel lip
const BEZEL_LIP_CHAMFER: f32 = 0.0090;

pub const SCREEN_HALF_W: f32 = 0.0580; // 116 mm recessed LED panel width
pub const SCREEN_HALF_H: f32 = 0.0520; // 104 mm recessed LED panel height
const SCREEN_CHAMFER: f32 = 0.0080;

// Effective detection area [1] in Fig. 3-16: 111 mm × 96 mm octagon, 101 mm × 86 mm straight edges.
pub const DETECT_HALF_W: f32 = 0.0555;
pub const DETECT_HALF_H: f32 = 0.0480;
pub const DETECT_CHAMFER: f32 = 0.0050;
const DETECT_COLLIDER_FRONT_Z: f32 = 0.0005;
const DETECT_COLLIDER_BACK_Z: f32 = -0.0035;

// Top M4 mounting tabs (overall vertical height 136 mm).
const TAB_CENTER_X: f32 = 0.0415;
const TAB_HALF_W: f32 = 0.0085;
const TAB_HEIGHT: f32 = 0.0085;
const TAB_FRONT_Z: f32 = -0.0025;
const TAB_BACK_Z: f32 = -0.0145;
const SCREW_RADIUS: f32 = 0.0035;
const SCREW_HEIGHT: f32 = 0.0035;

// LED dot-matrix grid geometry (Appendix 3, Figs. 3–14).
pub const LED_PITCH_M: f32 = 0.00645; // 6.45 mm pitch (17*p = 109.65 mm, 15*p = 96.75 mm)
pub const GLYPH_COLS: usize = 16;
pub const GLYPH_ROWS: usize = 14;

const SCREEN_TEX_SIZE: u32 = 512;
const EMISSIVE_PEAK_SCALE: f32 = 1.75;

/// Shared procedural meshes and cached `(Team, ArmorLabel)` LED screen materials for RM2027 armor.
#[derive(Resource, Default)]
pub struct Rm2027ArmorAssets {
    housing_mesh: Option<Handle<Mesh>>,
    housing_material: Option<Handle<StandardMaterial>>,
    screen_mesh: Option<Handle<Mesh>>,
    screen_materials: HashMap<(Team, ArmorLabel), Handle<StandardMaterial>>,
}

impl Rm2027ArmorAssets {
    pub fn housing_mesh(&mut self, meshes: &mut Assets<Mesh>) -> Handle<Mesh> {
        self.housing_mesh
            .get_or_insert_with(|| meshes.add(build_rm2027_housing_mesh()))
            .clone()
    }

    pub fn housing_material(
        &mut self,
        materials: &mut Assets<StandardMaterial>,
    ) -> Handle<StandardMaterial> {
        self.housing_material
            .get_or_insert_with(|| {
                materials.add(StandardMaterial {
                    base_color: Color::srgb(0.095, 0.10, 0.108),
                    metallic: 0.15,
                    perceptual_roughness: 0.65,
                    reflectance: 0.42,
                    ..default()
                })
            })
            .clone()
    }

    pub fn screen_mesh(&mut self, meshes: &mut Assets<Mesh>) -> Handle<Mesh> {
        self.screen_mesh
            .get_or_insert_with(|| meshes.add(build_rm2027_screen_mesh()))
            .clone()
    }

    pub fn screen_material(
        &mut self,
        team: Team,
        label: ArmorLabel,
        images: &mut Assets<Image>,
        materials: &mut Assets<StandardMaterial>,
    ) -> Handle<StandardMaterial> {
        self.screen_materials
            .entry((team, label))
            .or_insert_with(|| {
                let image = images.add(build_rm2027_screen_image(team, label));
                materials.add(StandardMaterial {
                    base_color: Color::srgb(0.015, 0.017, 0.020),
                    metallic: 0.05,
                    perceptual_roughness: 0.34,
                    reflectance: 0.38,
                    emissive: LinearRgba::rgb(
                        EMISSIVE_PEAK_SCALE,
                        EMISSIVE_PEAK_SCALE,
                        EMISSIVE_PEAK_SCALE,
                    ),
                    emissive_texture: Some(image),
                    ..default()
                })
            })
            .clone()
    }
}

/// Official RoboMaster 2027 V1.1.0 Appendix 3 (Figs. 3–14) 16×14 interior LED dot-matrix bitmaps.
///
/// Legacy `Two` and `Five` labels are given matching 12-row bold glyphs so `Shift+C` debug cycling
/// displays a clean numeral for every `ArmorLabel` variant.
pub const fn glyph_bitmap(label: ArmorLabel) -> &'static [&'static str; GLYPH_ROWS] {
    match label {
        // Appendix 3, Fig. 3 / Fig. 9 (Robot 1 - Hero / Heavy)
        ArmorLabel::One => &[
            "................",
            ".......###......",
            "......####......",
            ".....#####......",
            "....######......",
            "....##.###......",
            ".......###......",
            ".......###......",
            ".......###......",
            ".......###......",
            ".......###......",
            ".......###......",
            ".......###......",
            "................",
        ],
        // Matching 2027 bold dot-matrix style for legacy Engineer / Shift+C debug cycling
        ArmorLabel::Two => &[
            "................",
            ".....######.....",
            "....########....",
            "....##....##....",
            "..........##....",
            ".........###....",
            "........###.....",
            ".......###......",
            "......###.......",
            ".....###........",
            "....###.........",
            "....########....",
            "....########....",
            "................",
        ],
        // Appendix 3, Fig. 4 / Fig. 10 (Robot 3 - Infantry)
        ArmorLabel::Three => &[
            "................",
            ".....######.....",
            "....########....",
            "....##....##....",
            "..........##....",
            "..........##....",
            "......#####.....",
            "......#####.....",
            "..........##....",
            "..........##....",
            "....##....##....",
            "....########....",
            ".....######.....",
            "................",
        ],
        // Appendix 3, Fig. 5 / Fig. 11 (Robot 4 - Infantry)
        ArmorLabel::Four => &[
            "................",
            "..........##....",
            ".........###....",
            "........####....",
            ".......#####....",
            "......##.###....",
            ".....##..###....",
            "....##...###....",
            "...##....###....",
            "...##########...",
            "...##########...",
            ".........###....",
            ".........###....",
            "................",
        ],
        // Matching 2027 bold dot-matrix style for legacy Shift+C debug cycling
        ArmorLabel::Five => &[
            "................",
            "....########....",
            "....########....",
            "....##..........",
            "....##..........",
            "....#######.....",
            "....########....",
            "..........##....",
            "..........##....",
            "..........##....",
            "....##....##....",
            "....########....",
            ".....######.....",
            "................",
        ],
        // Appendix 3, Fig. 6 / Fig. 12 (Robot 7 - Sentry)
        ArmorLabel::Sentry => &[
            "................",
            "....########....",
            "....########....",
            "....########....",
            ".........###....",
            ".........###....",
            ".........###....",
            ".........###....",
            ".........###....",
            ".........###....",
            ".........###....",
            ".........###....",
            ".........###....",
            "................",
        ],
        // Appendix 3, Fig. 7 / Fig. 13 (Base)
        ArmorLabel::Base => &[
            "................",
            ".....######.....",
            "....#.#..#.#....",
            "....#.#..#.#....",
            "...#..#..#..#...",
            "...#..#..#..#...",
            "...#.##..##.#...",
            "...#.#....#.#...",
            ".##############.",
            ".#...#....#...#.",
            ".#...#....#...#.",
            ".#..#......#..#.",
            ".##############.",
            "................",
        ],
        // Appendix 3, Fig. 8 / Fig. 14 (Outpost)
        ArmorLabel::Outpost => &[
            "................",
            ".....######.....",
            ".....#....#.....",
            ".....#.##.#.....",
            ".....#....#.....",
            ".....######.....",
            ".....#.##.#.....",
            ".....#.##.#.....",
            ".....#.##.#.....",
            "....#.####.#....",
            "...#..#..#..#...",
            "..#..#....#..#..",
            "..############..",
            "................",
        ],
    }
}

/// Exact positions (in meters on the screen plane, +X right, +Y up) of the 64 octagonal border LEDs.
pub fn border_led_positions() -> Vec<Vec2> {
    let mut leds = Vec::with_capacity(64);
    for col in 0..GLYPH_COLS {
        let x = (col as f32 - 7.5) * LED_PITCH_M;
        leds.push(Vec2::new(x, 7.5 * LED_PITCH_M));
        leds.push(Vec2::new(x, -7.5 * LED_PITCH_M));
    }
    for row in 0..GLYPH_ROWS {
        let y = (6.5 - row as f32) * LED_PITCH_M;
        leds.push(Vec2::new(-8.5 * LED_PITCH_M, y));
        leds.push(Vec2::new(8.5 * LED_PITCH_M, y));
    }
    for sx in [-1.0_f32, 1.0] {
        for sy in [-1.0_f32, 1.0] {
            leds.push(Vec2::new(sx * 8.0 * LED_PITCH_M, sy * 7.0 * LED_PITCH_M));
        }
    }
    leds
}

/// Active interior glyph LED positions in meters (+X right, +Y up).
pub fn glyph_led_positions(label: ArmorLabel) -> Vec<Vec2> {
    let rows = glyph_bitmap(label);
    let mut leds = Vec::new();
    for (row_idx, row) in rows.iter().enumerate() {
        let y = (6.5 - row_idx as f32) * LED_PITCH_M;
        for (col_idx, ch) in row.bytes().enumerate() {
            if ch == b'#' {
                let x = (col_idx as f32 - 7.5) * LED_PITCH_M;
                leds.push(Vec2::new(x, y));
            }
        }
    }
    leds
}

/// Builds a 512×512 full-mipmap linear-filtered emissive texture matching the RM2027 LED display.
pub fn build_rm2027_screen_image(team: Team, label: ArmorLabel) -> Image {
    let size = SCREEN_TEX_SIZE as usize;
    let total_px = size * size;
    let mut core_buf = vec![0.0_f32; total_px];
    let mut halo_buf = vec![0.0_f32; total_px];

    let mut all_leds = border_led_positions();
    all_leds.extend(glyph_led_positions(label));

    let width_m = 2.0 * SCREEN_HALF_W;
    let height_m = 2.0 * SCREEN_HALF_H;
    let px_per_m_x = size as f32 / width_m;
    let px_per_m_y = size as f32 / height_m;

    // Optical PSF in meters: crisp bright LED die core + frosted acrylic diffuser halo + wide glow.
    let inv_2_core2 = 1.0 / (2.0 * 0.00105_f32 * 0.00105);
    let inv_2_halo2 = 1.0 / (2.0 * 0.00265_f32 * 0.00265);
    let inv_2_wide2 = 1.0 / (2.0 * 0.00520_f32 * 0.00520);
    let splat_radius_m = 0.017_f32;
    let splat_r2 = splat_radius_m * splat_radius_m;
    let rx_px = (splat_radius_m * px_per_m_x).ceil() as isize;
    let ry_px = (splat_radius_m * px_per_m_y).ceil() as isize;

    for led in &all_leds {
        let cx = ((led.x + SCREEN_HALF_W) / width_m * size as f32) as isize;
        let cy = ((SCREEN_HALF_H - led.y) / height_m * size as f32) as isize;
        let x0 = (cx - rx_px).max(0) as usize;
        let x1 = (cx + rx_px).min(size as isize - 1) as usize;
        let y0 = (cy - ry_px).max(0) as usize;
        let y1 = (cy + ry_px).min(size as isize - 1) as usize;

        for py in y0..=y1 {
            let y_m = SCREEN_HALF_H - ((py as f32 + 0.5) / size as f32) * height_m;
            let dy = y_m - led.y;
            let dy2 = dy * dy;
            let row_off = py * size;
            for px in x0..=x1 {
                let x_m = -SCREEN_HALF_W + ((px as f32 + 0.5) / size as f32) * width_m;
                let dx = x_m - led.x;
                let r2 = dx * dx + dy2;
                if r2 > splat_r2 {
                    continue;
                }
                let idx = row_off + px;
                core_buf[idx] += (-r2 * inv_2_core2).exp();
                halo_buf[idx] +=
                    0.56 * (-r2 * inv_2_halo2).exp() + 0.08 * (-r2 * inv_2_wide2).exp();
            }
        }
    }

    // Continuous faint octagonal bezel light-guide reflection along the border ring.
    let border_loop = border_octagon_loop();
    let inv_2_rim2 = 1.0 / (2.0 * 0.0016_f32 * 0.0016);

    let (halo_rgb, core_rgb) = match team {
        Team::Blue => (Vec3::new(0.0, 0.14, 1.0), Vec3::new(0.55, 0.90, 1.0)),
        Team::Red => (Vec3::new(1.0, 0.045, 0.005), Vec3::new(1.0, 0.52, 0.24)),
    };

    // Base mip level stored in linear RGB for energy-preserving mipmap downsampling.
    let mut linear_level = vec![Vec3::ZERO; total_px];
    for py in 0..size {
        let y_m = SCREEN_HALF_H - ((py as f32 + 0.5) / size as f32) * height_m;
        let row_off = py * size;
        for px in 0..size {
            let x_m = -SCREEN_HALF_W + ((px as f32 + 0.5) / size as f32) * width_m;
            let idx = row_off + px;

            let rim_d = distance_to_closed_polyline(Vec2::new(x_m, y_m), &border_loop);
            let rim_glow = if rim_d < 0.008 {
                0.15 * (-(rim_d * rim_d) * inv_2_rim2).exp()
            } else {
                0.0
            };

            let core = 1.0 - (-1.35 * core_buf[idx]).exp();
            let halo = 1.0 - (-1.10 * (halo_buf[idx] + rim_glow)).exp();
            let combined = (halo_rgb * (halo * 1.15) + core_rgb * (core * 1.35))
                / EMISSIVE_PEAK_SCALE;
            linear_level[idx] = combined.clamp(Vec3::ZERO, Vec3::ONE);
        }
    }

    // Build complete mipmap chain (512 -> 256 -> ... -> 1) in linear light, encode each level sRGB.
    let mip_count = SCREEN_TEX_SIZE.trailing_zeros() + 1;
    let mut mip_bytes = Vec::with_capacity(total_px * 4 * 4 / 3);
    let mut cur_w = size;
    let mut cur_h = size;
    let mut cur_linear = linear_level;

    for level in 0..mip_count {
        for &c in &cur_linear {
            mip_bytes.push(linear_to_srgb_u8(c.x));
            mip_bytes.push(linear_to_srgb_u8(c.y));
            mip_bytes.push(linear_to_srgb_u8(c.z));
            mip_bytes.push(255);
        }
        if level + 1 < mip_count {
            let next_w = (cur_w / 2).max(1);
            let next_h = (cur_h / 2).max(1);
            let mut next_linear = vec![Vec3::ZERO; next_w * next_h];
            for y in 0..next_h {
                for x in 0..next_w {
                    let sx = x * 2;
                    let sy = y * 2;
                    let s00 = cur_linear[sy * cur_w + sx];
                    let s10 = cur_linear[sy * cur_w + (sx + 1).min(cur_w - 1)];
                    let s01 = cur_linear[(sy + 1).min(cur_h - 1) * cur_w + sx];
                    let s11 = cur_linear[(sy + 1).min(cur_h - 1) * cur_w + (sx + 1).min(cur_w - 1)];
                    next_linear[y * next_w + x] = (s00 + s10 + s01 + s11) * 0.25;
                }
            }
            cur_linear = next_linear;
            cur_w = next_w;
            cur_h = next_h;
        }
    }

    let mut image = Image::new_uninit(
        Extent3d {
            width: SCREEN_TEX_SIZE,
            height: SCREEN_TEX_SIZE,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.texture_descriptor.mip_level_count = mip_count;
    image.data = Some(mip_bytes);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 8,
        ..default()
    });
    image
}

fn linear_to_srgb_u8(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let srgb = if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (srgb * 255.0).round().clamp(0.0, 255.0) as u8
}

fn border_octagon_loop() -> [Vec2; 8] {
    let x_out = 8.5 * LED_PITCH_M;
    let x_in = 7.5 * LED_PITCH_M;
    let y_out = 7.5 * LED_PITCH_M;
    let y_in = 6.5 * LED_PITCH_M;
    [
        Vec2::new(x_in, y_out),
        Vec2::new(-x_in, y_out),
        Vec2::new(-x_out, y_in),
        Vec2::new(-x_out, -y_in),
        Vec2::new(-x_in, -y_out),
        Vec2::new(x_in, -y_out),
        Vec2::new(x_out, -y_in),
        Vec2::new(x_out, y_in),
    ]
}

fn distance_to_closed_polyline(p: Vec2, pts: &[Vec2]) -> f32 {
    let mut best = f32::MAX;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        let ab = b - a;
        let t = (p - a).dot(ab) / ab.length_squared().max(1e-12);
        let proj = a + ab * t.clamp(0.0, 1.0);
        best = best.min(p.distance(proj));
    }
    best
}

fn outer_housing_contour() -> [Vec2; 16] {
    let w = OUTER_BODY_HALF_W;
    let we = OUTER_EAR_HALF_W;
    let h = OUTER_BODY_HALF_H;
    let c = OUTER_CORNER_CHAMFER;
    let ef = EAR_FLAT_HALF_H;
    let et = EAR_TAPER_HALF_H;
    [
        Vec2::new(w - c, h),
        Vec2::new(-w + c, h),
        Vec2::new(-w, h - c),
        Vec2::new(-w, et),
        Vec2::new(-we, ef),
        Vec2::new(-we, -ef),
        Vec2::new(-w, -et),
        Vec2::new(-w, -h + c),
        Vec2::new(-w + c, -h),
        Vec2::new(w - c, -h),
        Vec2::new(w, -h + c),
        Vec2::new(w, -et),
        Vec2::new(we, -ef),
        Vec2::new(we, ef),
        Vec2::new(w, et),
        Vec2::new(w, h - c),
    ]
}

fn subdivided_octagon_contour(half_w: f32, half_h: f32, chamfer: f32) -> [Vec2; 16] {
    let ef = EAR_FLAT_HALF_H;
    let et = EAR_TAPER_HALF_H;
    [
        Vec2::new(half_w - chamfer, half_h),
        Vec2::new(-half_w + chamfer, half_h),
        Vec2::new(-half_w, half_h - chamfer),
        Vec2::new(-half_w, et),
        Vec2::new(-half_w, ef),
        Vec2::new(-half_w, -ef),
        Vec2::new(-half_w, -et),
        Vec2::new(-half_w, -half_h + chamfer),
        Vec2::new(-half_w + chamfer, -half_h),
        Vec2::new(half_w - chamfer, -half_h),
        Vec2::new(half_w, -half_h + chamfer),
        Vec2::new(half_w, -et),
        Vec2::new(half_w, -ef),
        Vec2::new(half_w, ef),
        Vec2::new(half_w, et),
        Vec2::new(half_w, half_h - chamfer),
    ]
}

fn octagon_contour(half_w: f32, half_h: f32, chamfer: f32) -> [Vec2; 8] {
    [
        Vec2::new(half_w - chamfer, half_h),
        Vec2::new(-half_w + chamfer, half_h),
        Vec2::new(-half_w, half_h - chamfer),
        Vec2::new(-half_w, -half_h + chamfer),
        Vec2::new(-half_w + chamfer, -half_h),
        Vec2::new(half_w - chamfer, -half_h),
        Vec2::new(half_w, -half_h + chamfer),
        Vec2::new(half_w, half_h - chamfer),
    ]
}

struct MeshBuilder {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

impl MeshBuilder {
    fn new() -> Self {
        Self {
            positions: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            indices: Vec::new(),
        }
    }

    fn push_quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3) {
        let normal = (b - a).cross(c - a).normalize_or(Vec3::Z);
        let base = self.positions.len() as u32;
        for (p, uv) in [
            (a, [0.0, 0.0]),
            (b, [1.0, 0.0]),
            (c, [1.0, 1.0]),
            (d, [0.0, 1.0]),
        ] {
            self.positions.push(p.to_array());
            self.normals.push(normal.to_array());
            self.uvs.push(uv);
        }
        self.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    fn push_tri(&mut self, a: Vec3, b: Vec3, c: Vec3) {
        let normal = (b - a).cross(c - a).normalize_or(Vec3::Z);
        let base = self.positions.len() as u32;
        for (p, uv) in [(a, [0.0, 0.0]), (b, [1.0, 0.0]), (c, [0.5, 1.0])] {
            self.positions.push(p.to_array());
            self.normals.push(normal.to_array());
            self.uvs.push(uv);
        }
        self.indices.extend_from_slice(&[base, base + 1, base + 2]);
    }

    fn push_box(&mut self, min: Vec3, max: Vec3) {
        let p000 = Vec3::new(min.x, min.y, min.z);
        let p100 = Vec3::new(max.x, min.y, min.z);
        let p110 = Vec3::new(max.x, max.y, min.z);
        let p010 = Vec3::new(min.x, max.y, min.z);
        let p001 = Vec3::new(min.x, min.y, max.z);
        let p101 = Vec3::new(max.x, min.y, max.z);
        let p111 = Vec3::new(max.x, max.y, max.z);
        let p011 = Vec3::new(min.x, max.y, max.z);
        self.push_quad(p001, p101, p111, p011); // +Z
        self.push_quad(p100, p000, p010, p110); // -Z
        self.push_quad(p011, p111, p110, p010); // +Y
        self.push_quad(p000, p100, p101, p001); // -Y
        self.push_quad(p101, p100, p110, p111); // +X
        self.push_quad(p000, p001, p011, p010); // -X
    }

    fn push_y_cylinder(&mut self, center_x: f32, y_min: f32, y_max: f32, center_z: f32, radius: f32, segments: usize) {
        let top_center = Vec3::new(center_x, y_max, center_z);
        let bot_center = Vec3::new(center_x, y_min, center_z);
        for i in 0..segments {
            let a0 = (i as f32) * std::f32::consts::TAU / (segments as f32);
            let a1 = ((i + 1) as f32) * std::f32::consts::TAU / (segments as f32);
            let (s0, c0) = a0.sin_cos();
            let (s1, c1) = a1.sin_cos();
            let b0 = Vec3::new(center_x + radius * c0, y_min, center_z - radius * s0);
            let b1 = Vec3::new(center_x + radius * c1, y_min, center_z - radius * s1);
            let t0 = Vec3::new(center_x + radius * c0, y_max, center_z - radius * s0);
            let t1 = Vec3::new(center_x + radius * c1, y_max, center_z - radius * s1);
            self.push_quad(b0, b1, t1, t0);
            self.push_tri(top_center, t0, t1);
            self.push_tri(bot_center, b1, b0);
        }
    }

    fn finish(self) -> Mesh {
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, self.positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs);
        mesh.insert_indices(Indices::U32(self.indices));
        mesh
    }
}

/// Builds the 3D RM2027 armor outer housing with recessed 2.5 mm beveled frame, side grip ears,
/// and twin top M4 mounting tabs (+X right, +Y up, +Z outward, recessed screen at z = 0).
pub fn build_rm2027_housing_mesh() -> Mesh {
    let mut b = MeshBuilder::new();
    let outer = outer_housing_contour();
    let lip = subdivided_octagon_contour(BEZEL_LIP_HALF_W, BEZEL_LIP_HALF_H, BEZEL_LIP_CHAMFER);
    let aperture = subdivided_octagon_contour(SCREEN_HALF_W, SCREEN_HALF_H, SCREEN_CHAMFER);
    let z_front = BEZEL_RECESS_DEPTH;
    let z_screen = 0.0;
    let z_back = HOUSING_BACK_Z;

    let n = outer.len();
    for i in 0..n {
        let j = (i + 1) % n;
        let o0 = outer[i].extend(z_front);
        let o1 = outer[j].extend(z_front);
        let l0 = lip[i].extend(z_front);
        let l1 = lip[j].extend(z_front);
        let a0 = aperture[i].extend(z_screen);
        let a1 = aperture[j].extend(z_screen);
        let k0 = outer[i].extend(z_back);
        let k1 = outer[j].extend(z_back);

        // Front flat bezel face (+Z outward): outer[i] -> outer[j] -> lip[j] -> lip[i]
        b.push_quad(o0, o1, l1, l0);
        // Sloped inner 2.5 mm bevel wall facing inward/outward into the screen recess
        b.push_quad(l0, l1, a1, a0);
        // Outer perimeter side walls
        b.push_quad(k0, k1, o1, o0);
        // Closed back face (-Z)
        b.push_tri(Vec3::new(0.0, 0.0, z_back), k1, k0);
    }

    // Twin top M4 mounting lugs & screw bosses (Fig. 3-16)
    let tab_y0 = OUTER_BODY_HALF_H;
    let tab_y1 = tab_y0 + TAB_HEIGHT;
    let screw_z = 0.5 * (TAB_FRONT_Z + TAB_BACK_Z);
    for sign in [-1.0_f32, 1.0] {
        let cx = sign * TAB_CENTER_X;
        b.push_box(
            Vec3::new(cx - TAB_HALF_W, tab_y0 - 0.001, TAB_BACK_Z),
            Vec3::new(cx + TAB_HALF_W, tab_y1, TAB_FRONT_Z),
        );
        b.push_y_cylinder(cx, tab_y1, tab_y1 + SCREW_HEIGHT, screw_z, SCREW_RADIUS, 12);
    }

    b.finish()
}

/// Builds the recessed flat octagonal LED panel mesh at z = 0 with planar UVs mapped to the
/// 116 mm × 104 mm screen aperture.
pub fn build_rm2027_screen_mesh() -> Mesh {
    let contour = octagon_contour(SCREEN_HALF_W, SCREEN_HALF_H, SCREEN_CHAMFER);
    let mut positions = Vec::with_capacity(contour.len() + 1);
    let mut normals = Vec::with_capacity(contour.len() + 1);
    let mut uvs = Vec::with_capacity(contour.len() + 1);
    let mut indices = Vec::with_capacity(contour.len() * 3);

    let to_uv = |p: Vec2| -> [f32; 2] {
        [
            (p.x + SCREEN_HALF_W) / (2.0 * SCREEN_HALF_W),
            (SCREEN_HALF_H - p.y) / (2.0 * SCREEN_HALF_H),
        ]
    };

    positions.push([0.0, 0.0, 0.0]);
    normals.push([0.0, 0.0, 1.0]);
    uvs.push([0.5, 0.5]);

    for &p in &contour {
        positions.push([p.x, p.y, 0.0]);
        normals.push([0.0, 0.0, 1.0]);
        uvs.push(to_uv(p));
    }

    let n = contour.len() as u32;
    for i in 0..n {
        indices.extend_from_slice(&[0, 1 + i, 1 + (i + 1) % n]);
    }

    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

/// Builds the exact chamfered octagonal prism collider for the Fig. 3-16 `[1]` effective strike
/// detection region (111 mm × 96 mm outer, 101 mm × 86 mm straight edges).
pub fn build_rm2027_strike_collider() -> Collider {
    let contour = octagon_contour(DETECT_HALF_W, DETECT_HALF_H, DETECT_CHAMFER);
    let mut points = Vec::with_capacity(contour.len() * 2);
    for p in contour {
        points.push(p.extend(DETECT_COLLIDER_FRONT_Z));
        points.push(p.extend(DETECT_COLLIDER_BACK_Z));
    }
    Collider::convex_hull(&points).unwrap_or_else(|| {
        Collider::cuboid(
            2.0 * DETECT_HALF_W,
            2.0 * DETECT_HALF_H,
            DETECT_COLLIDER_FRONT_Z - DETECT_COLLIDER_BACK_Z,
        )
    })
}

/// Computes the canonical RM2027 local transform under an `ARMOR_ROOT` from the legacy GLB
/// `MARKER`, `ARMOR`, and `BASE` vertices (all expressed in `ARMOR_ROOT` local space).
///
/// Returned local frame has:
/// - `+X`: viewer's right when facing the armor front
/// - `+Y`: viewer's up along the tilted armor face (`up · world_up > 0`)
/// - `+Z`: outward normal pointing away from the robot / outpost body
/// - `translation`: center of the front strike surface (same plane as legacy `CENTER` / `_ARMOR_C`)
pub fn compute_armor_face_transform(
    marker_pts_in_root: &[Vec3],
    armor_pts_in_root: &[Vec3],
    base_pts_in_root: Option<&[Vec3]>,
    world_up_in_root: Vec3,
) -> Option<Transform> {
    if marker_pts_in_root.len() < 3 || armor_pts_in_root.is_empty() {
        return None;
    }

    // Derive plane normal from the two shortest edges from marker vertex 0.
    let p0 = marker_pts_in_root[0];
    let mut neighbors: Vec<(f32, Vec3)> = marker_pts_in_root[1..]
        .iter()
        .map(|&p| (p.distance_squared(p0), p - p0))
        .filter(|(d2, _)| *d2 > 1e-10)
        .collect();
    neighbors.sort_by(|a, b| a.0.total_cmp(&b.0));
    if neighbors.len() < 2 {
        return None;
    }
    let mut normal = neighbors[0].1.cross(neighbors[1].1).try_normalize()?;

    // Orient normal outward: legacy `ARMOR` always sits in front of `ARMOR_BASE`.
    let armor_centroid = centroid(armor_pts_in_root);
    if let Some(base_pts) = base_pts_in_root.filter(|pts| !pts.is_empty()) {
        let base_centroid = centroid(base_pts);
        if (armor_centroid - base_centroid).dot(normal) < 0.0 {
            normal = -normal;
        }
    }

    // Project world +Y onto the armor plane so digits are always right-side-up.
    let up_hint = world_up_in_root.try_normalize().unwrap_or(Vec3::Y);
    let up = (up_hint - normal * up_hint.dot(normal))
        .try_normalize()
        .or_else(|| {
            // Fallback for a horizontal plate: use longest marker edge.
            neighbors
                .last()
                .and_then(|(_, v)| (*v - normal * v.dot(normal)).try_normalize())
        })?;
    let right = up.cross(normal).try_normalize()?;

    // Place origin at the center of the legacy armor front surface along (right, up, normal).
    let (mut min_r, mut max_r) = (f32::MAX, f32::MIN);
    let (mut min_u, mut max_u) = (f32::MAX, f32::MIN);
    let mut max_n = f32::MIN;
    for &p in armor_pts_in_root {
        min_r = min_r.min(p.dot(right));
        max_r = max_r.max(p.dot(right));
        min_u = min_u.min(p.dot(up));
        max_u = max_u.max(p.dot(up));
        max_n = max_n.max(p.dot(normal));
    }
    let origin = right * (0.5 * (min_r + max_r)) + up * (0.5 * (min_u + max_u)) + normal * max_n;
    let rotation = Quat::from_mat3(&Mat3::from_cols(right, up, normal));
    Some(Transform::from_translation(origin).with_rotation(rotation))
}

fn centroid(points: &[Vec3]) -> Vec3 {
    points.iter().copied().sum::<Vec3>() / (points.len() as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::mesh::VertexAttributeValues;

    #[test]
    fn all_glyph_bitmaps_are_16x14_and_base_outpost_are_symmetric() {
        let labels = [
            ArmorLabel::Sentry,
            ArmorLabel::One,
            ArmorLabel::Two,
            ArmorLabel::Three,
            ArmorLabel::Four,
            ArmorLabel::Five,
            ArmorLabel::Outpost,
            ArmorLabel::Base,
        ];
        for label in labels {
            let rows = glyph_bitmap(label);
            assert_eq!(rows.len(), GLYPH_ROWS, "{label:?}");
            let mut count = 0usize;
            for row in rows {
                assert_eq!(row.len(), GLYPH_COLS, "{label:?} row {row}");
                for ch in row.bytes() {
                    assert!(ch == b'#' || ch == b'.', "{label:?} bad char {ch}");
                    if ch == b'#' {
                        count += 1;
                    }
                }
            }
            assert!(count >= 30, "{label:?} unexpectedly sparse ({count} LEDs)");
        }

        // Base and Outpost icons are horizontally mirror-symmetric in Appendix 3.
        for label in [ArmorLabel::Base, ArmorLabel::Outpost] {
            for row in glyph_bitmap(label) {
                let rev: String = row.chars().rev().collect();
                assert_eq!(*row, rev, "{label:?} row must be horizontally symmetric");
            }
        }
    }

    #[test]
    fn border_led_ring_has_64_symmetric_leds_within_screen_aperture() {
        let leds = border_led_positions();
        assert_eq!(leds.len(), 64);
        let max_x = leds.iter().map(|p| p.x.abs()).fold(0.0_f32, f32::max);
        let max_y = leds.iter().map(|p| p.y.abs()).fold(0.0_f32, f32::max);
        assert!((2.0 * max_x - 17.0 * LED_PITCH_M).abs() < 1e-6);
        assert!((2.0 * max_y - 15.0 * LED_PITCH_M).abs() < 1e-6);
        assert!(max_x < SCREEN_HALF_W);
        assert!(max_y < SCREEN_HALF_H);
    }

    #[test]
    fn housing_and_screen_meshes_match_spec_dimensions() {
        let housing = build_rm2027_housing_mesh();
        let Some(VertexAttributeValues::Float32x3(pts)) =
            housing.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("housing mesh missing positions");
        };
        let (mut mn, mut mx) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for &p in pts {
            let v = Vec3::from(p);
            assert!(v.is_finite());
            mn = mn.min(v);
            mx = mx.max(v);
        }
        assert!(((mx.x - mn.x) - 0.141).abs() < 1e-4, "width={}", mx.x - mn.x);
        assert!(
            ((mx.z - mn.z) - (BEZEL_RECESS_DEPTH - HOUSING_BACK_Z)).abs() < 1e-4,
            "depth={}",
            mx.z - mn.z
        );
        assert!((mx.y - mn.y) > 0.135 && (mx.y - mn.y) < 0.139);

        let screen = build_rm2027_screen_mesh();
        let Some(VertexAttributeValues::Float32x3(spts)) =
            screen.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("screen mesh missing positions");
        };
        let (mut smn, mut smx) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for &p in spts {
            let v = Vec3::from(p);
            smn = smn.min(v);
            smx = smx.max(v);
        }
        assert!(((smx.x - smn.x) - 2.0 * SCREEN_HALF_W).abs() < 1e-5);
        assert!(((smx.y - smn.y) - 2.0 * SCREEN_HALF_H).abs() < 1e-5);
        assert!(smn.z.abs() < 1e-6 && smx.z.abs() < 1e-6);
    }

    #[test]
    fn screen_image_has_full_mipmaps_and_team_color_dominance() {
        let blue = build_rm2027_screen_image(Team::Blue, ArmorLabel::Three);
        assert_eq!(blue.texture_descriptor.mip_level_count, 10);
        let data = blue.data.as_ref().expect("image bytes");
        let base_len = (SCREEN_TEX_SIZE * SCREEN_TEX_SIZE * 4) as usize;
        assert!(data.len() > base_len);
        let (mut r_sum, mut b_sum) = (0u64, 0u64);
        for px in data[..base_len].chunks_exact(4) {
            r_sum += u64::from(px[0]);
            b_sum += u64::from(px[2]);
        }
        assert!(b_sum > r_sum * 3, "blue texture should be blue-dominant");

        let red = build_rm2027_screen_image(Team::Red, ArmorLabel::One);
        let rdata = red.data.as_ref().expect("image bytes");
        let (mut r_sum, mut b_sum) = (0u64, 0u64);
        for px in rdata[..base_len].chunks_exact(4) {
            r_sum += u64::from(px[0]);
            b_sum += u64::from(px[2]);
        }
        assert!(r_sum > b_sum * 3, "red texture should be red-dominant");
    }

    #[test]
    fn compute_armor_face_transform_handles_upright_and_inverted_roots() {
        // Vehicle-style root: armor front at y = 0, base at y > 0 (+Y inward), +Z up.
        let marker = [
            Vec3::new(-0.067, 0.0027, -0.027),
            Vec3::new(0.067, 0.0027, -0.027),
            Vec3::new(0.067, 0.0027, 0.027),
            Vec3::new(-0.067, 0.0027, 0.027),
        ];
        let armor = [
            Vec3::new(-0.0675, 0.0, -0.0625),
            Vec3::new(0.0675, 0.003, 0.0625),
        ];
        let base = [
            Vec3::new(-0.0705, 0.0, -0.0675),
            Vec3::new(0.0705, 0.019, 0.0625),
        ];
        let tf_vehicle =
            compute_armor_face_transform(&marker, &armor, Some(&base), Vec3::Z).unwrap();
        assert!((tf_vehicle.rotation * Vec3::Z - Vec3::NEG_Y).length() < 1e-4);
        assert!((tf_vehicle.rotation * Vec3::Y - Vec3::Z).length() < 1e-4);
        assert!((tf_vehicle.rotation * Vec3::X - Vec3::X).length() < 1e-4);
        assert!(tf_vehicle.translation.distance(Vec3::ZERO) < 1e-4);

        // Hero-style root where local +Z points downward in world: world_up_in_root is -Z.
        let tf_hero =
            compute_armor_face_transform(&marker, &armor, Some(&base), Vec3::NEG_Z).unwrap();
        assert!((tf_hero.rotation * Vec3::Z - Vec3::NEG_Y).length() < 1e-4);
        assert!((tf_hero.rotation * Vec3::Y - Vec3::NEG_Z).length() < 1e-4);
        assert!((tf_hero.rotation * Vec3::X - Vec3::NEG_X).length() < 1e-4);
    }
}
