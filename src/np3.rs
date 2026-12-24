use anyhow::{bail, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// 8-канальный Color Blender из .NP3 (Hue, Chroma, Brightness в -1.0..+1.0)
/// Одно колесо 3-way Color Grading из тега 0x00002000 (0 = Highlights, 1 = Midtones, 2 = Shadows)
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct ColorGradeWheel {
    pub hue: f32,    // 0.0..1.0
    pub sat: f32,    // 0.0..1.0
    pub luma: f32,   // -1.0..+1.0
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct HslShift {
    pub hue: f32,
    pub chroma: f32,
    pub luma: f32,
}

/// Параметры Picture Control / Flexible Color (.NP3) + базовые правки
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PictureControlParams {
    pub name: String,
    pub description: String,
    pub exposure: f32,     // EV (-3.0 .. +3.0)
    pub wb_temp: f32,      // -1.0 .. +1.0
    pub wb_tint: f32,      // -1.0 .. +1.0
    pub highlights: f32,   // -1.0 .. +1.0
    pub shadows: f32,      // -1.0 .. +1.0
    pub whites: f32,       // -1.0 .. +1.0
    pub blacks: f32,       // -1.0 .. +1.0
    pub contrast: f32,     // -1.0 .. +1.0
    pub brightness: f32,   // -1.0 .. +1.0
    pub saturation: f32,   // -1.0 .. +1.0
    pub clarity: f32,      // -1.0 .. +1.0
    /// 8 каналов: R, O, Y, G, C, B, P, M
    pub color_blender: [HslShift; 8],
    /// 0 = Shadows, 1 = Midtones, 2 = Highlights
    pub color_grading: [ColorGradeWheel; 3],
    pub cg_balance: f32,
    pub cg_blending: f32,
    pub curve_points: [(f32, f32); 5],
    pub curve_lut: Vec<f32>,
}

impl Default for PictureControlParams {
    fn default() -> Self {
        let mut p = Self {
            name: "Neutral".to_string(),
            description: String::new(),
            exposure: 0.0,
            wb_temp: 0.0,
            wb_tint: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            whites: 0.0,
            blacks: 0.0,
            contrast: 0.0,
            brightness: 0.0,
            saturation: 0.0,
            clarity: 0.0,
            color_blender: [HslShift::default(); 8],
            color_grading: [ColorGradeWheel::default(); 3],
            cg_balance: 0.0,
            cg_blending: 0.5,
            curve_points: [
                (0.0, 0.0),
                (0.25, 0.25),
                (0.5, 0.5),
                (0.75, 0.75),
                (1.0, 1.0),
            ],
            curve_lut: vec![0.0; 256],
        };
        p.rebuild_curve_lut();
        p
    }
}

/// Строит 1D LUT на 256 значений по произвольному числу точек (x, y в 0.0..1.0)
fn build_lut_from_points(pts: &[(f32, f32)]) -> Vec<f32> {
    let n = pts.len();
    if n < 2 {
        return (0..256).map(|i| i as f32 / 255.0).collect();
    }

    let mut d = vec![0.0f32; n - 1];
    for i in 0..(n - 1) {
        let dx = (pts[i + 1].0 - pts[i].0).max(1e-4);
        d[i] = (pts[i + 1].1 - pts[i].1) / dx;
    }

    let mut m = vec![0.0f32; n];
    m[0] = d[0];
    m[n - 1] = d[n - 2];
    for i in 1..(n - 1) {
        if d[i - 1] * d[i] <= 0.0 {
            m[i] = 0.0;
        } else {
            m[i] = 0.5 * (d[i - 1] + d[i]);
        }
    }

    let mut lut = vec![0.0f32; 256];
    for i in 0..256 {
        let x = i as f32 / 255.0;
        if x <= pts[0].0 {
            lut[i] = pts[0].1.clamp(0.0, 1.0);
            continue;
        }
        if x >= pts[n - 1].0 {
            lut[i] = pts[n - 1].1.clamp(0.0, 1.0);
            continue;
        }

        let mut seg = 0;
        for j in 0..(n - 1) {
            if x >= pts[j].0 && x <= pts[j + 1].0 {
                seg = j;
                break;
            }
        }

        let h = (pts[seg + 1].0 - pts[seg].0).max(1e-4);
        let t = (x - pts[seg].0) / h;
        let t2 = t * t;
        let t3 = t2 * t;

        let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
        let h10 = t3 - 2.0 * t2 + t;
        let h01 = -2.0 * t3 + 3.0 * t2;
        let h11 = t3 - t2;

        let y = h00 * pts[seg].1 + h10 * h * m[seg] + h01 * pts[seg + 1].1 + h11 * h * m[seg + 1];
        lut[i] = y.clamp(0.0, 1.0);
    }
    lut
}

impl PictureControlParams {
    pub fn rebuild_curve_lut(&mut self) {
        self.curve_lut = build_lut_from_points(&self.curve_points);
    }
}

/// Декодирует 2-байтный параметр NCP [val, div]: 0xFF и 0x01 (в 0x1900..0x1D00) = не задано, 0x80 = 0
#[inline]
fn decode_ncp_i8(payload: &[u8]) -> Option<f32> {
    if payload.len() < 2 || payload[0] == 0xFF || payload[0] == 0x01 {
        return None;
    }
    let div = payload[1].max(1) as f32;
    Some((payload[0] as f32 - 128.0) / div)
}

/// Парсит контрольные точки кастомной тоновой кривой из тега 0x00000002 (578 байт)
fn parse_custom_curve(payload: &[u8]) -> Option<Vec<(f32, f32)>> {
    if payload.len() < 12 {
        return None;
    }
    let num_pts = payload[8] as usize;
    if num_pts < 2 || num_pts > 20 || 9 + num_pts * 2 > payload.len() {
        return None;
    }
    let mut pts = Vec::with_capacity(num_pts);
    for i in 0..num_pts {
        let x = payload[9 + i * 2] as f32 / 255.0;
        let y = payload[9 + i * 2 + 1] as f32 / 255.0;
        pts.push((x, y));
    }
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    pts.dedup_by(|a, b| (a.0 - b.0).abs() < 0.002);
    if pts.len() >= 2 {
        Some(pts)
    } else {
        None
    }
}

/// Чтение .NP3 (разбор TLV-тегов формата NCP 0310 / Flexible Color + кривая 0x00000002)
pub fn parse_np3(bytes: &[u8]) -> Result<PictureControlParams> {
    if bytes.len() < 4 || &bytes[0..4] != b"NCP\0" {
        bail!("Неверная сигнатура .NP3 (ожидалось NCP\\0)");
    }

    let mut params = PictureControlParams::default();
    let mut offset = 4usize;
    let mut curve_pts_count = 0usize;

    while offset + 8 <= bytes.len() {
        let tag = u32::from_be_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]);
        let len = u32::from_be_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]) as usize;
        offset += 8;

        if offset + len > bytes.len() {
            break;
        }

        let payload = &bytes[offset..offset + len];
        offset += len;

        match tag {
            0x00000200 => {
                let name = String::from_utf8_lossy(payload)
                    .trim_end_matches('\0')
                    .trim()
                    .to_string();
                if !name.is_empty() {
                    params.name = name;
                }
            }
            0x00010100 => {
                params.description = String::from_utf8_lossy(payload)
                    .trim_end_matches('\0')
                    .trim()
                    .to_string();
            }
            0x00001400 => {
                if let Some(v) = decode_ncp_i8(payload) {
                    params.brightness = (v / 100.0).clamp(-0.5, 0.5);
                }
            }
            0x00001600 => {
                if let Some(v) = decode_ncp_i8(payload) {
                    params.clarity = (v / 5.0).clamp(-1.0, 1.0);
                }
            }
            0x00001900 => {
                if let Some(v) = decode_ncp_i8(payload) {
                    params.contrast = (v / 100.0).clamp(-0.8, 0.8);
                }
            }
            0x00001A00 => {
                if let Some(v) = decode_ncp_i8(payload) {
                    params.highlights = (v / 100.0).clamp(-1.0, 1.0);
                }
            }
            0x00001B00 => {
                if let Some(v) = decode_ncp_i8(payload) {
                    params.shadows = (v / 100.0).clamp(-1.0, 1.0);
                }
            }
            0x00001C00 => {
                if let Some(v) = decode_ncp_i8(payload) {
                    params.whites = (v / 100.0).clamp(-1.0, 1.0);
                }
            }
            0x00001D00 => {
                if let Some(v) = decode_ncp_i8(payload) {
                    params.blacks = (v / 100.0).clamp(-1.0, 1.0);
                }
            }
            0x00001E00 => {
                if let Some(v) = decode_ncp_i8(payload) {
                    params.saturation = (v / 100.0).clamp(-1.0, 1.0);
                }
            }
            // 8-канальный Color Blender (24 байта: 8 * [H, C, L])
            0x00001F00 if payload.len() >= 24 => {
                for ch in 0..8 {
                    let h = (payload[ch * 3] as f32 - 128.0) / 100.0;
                    let c = (payload[ch * 3 + 1] as f32 - 128.0) / 100.0;
                    let l = (payload[ch * 3 + 2] as f32 - 128.0) / 100.0;
                    params.color_blender[ch] = HslShift {
                        hue: h.clamp(-1.0, 1.0),
                        chroma: c.clamp(-1.0, 1.0),
                        luma: l.clamp(-1.0, 1.0),
                    };
                }
            }
            // 3-way Color Grading (20 байт: Shadows, Midtones, Highlights, Blending, Balance)
            0x00002000 if payload.len() >= 12 => {
                for w in 0..3 {
                    let raw_hue = (((payload[w * 4] & 0x0F) as u16) << 8) | (payload[w * 4 + 1] as u16);
                    let hue = ((raw_hue % 360) as f32) / 360.0;
                    let b_sat = payload[w * 4 + 2];
                    let b_lum = payload[w * 4 + 3];
                    let sat = if b_sat <= 1 { 0.0 } else { ((b_sat as f32 - 128.0).abs() / 127.0).clamp(0.0, 1.0) * 0.35 };
                    let luma = if b_lum == 0 { 0.0 } else { ((b_lum as f32 - 128.0) / 127.0).clamp(-1.0, 1.0) * 0.12 };
                    let dst_idx = 2 - w;
                    params.color_grading[dst_idx] = ColorGradeWheel { hue, sat, luma };
                }
                if payload.len() >= 20 {
                    params.cg_blending = ((payload[16] as f32 - 128.0) / 100.0).clamp(0.1, 1.0);
                    params.cg_balance = ((payload[18] as f32 - 128.0) / 100.0).clamp(-1.0, 1.0);
                }
            }
            // Кастомная тоновая кривая (578 байт)
            0x00000002 => {
                if payload.len() >= 66 + 512 {
                    let lut: Vec<f32> = (0..256)
                        .map(|i| {
                            let off = 66 + i * 2;
                            let v = u16::from_be_bytes([payload[off], payload[off + 1]]);
                            (v as f32 / 32767.0).clamp(0.0, 1.0)
                        })
                        .collect();
                    curve_pts_count = 256;
                    params.curve_points = [
                        (0.0, lut[0]),
                        (0.25, lut[64]),
                        (0.5, lut[128]),
                        (0.75, lut[192]),
                        (1.0, lut[255]),
                    ];
                    params.curve_lut = lut;
                } else if let Some(pts) = parse_custom_curve(payload) {
                    curve_pts_count = pts.len();
                    let lut = build_lut_from_points(&pts);
                    params.curve_points = [
                        (0.0, lut[0]),
                        (0.25, lut[64]),
                        (0.5, lut[128]),
                        (0.75, lut[192]),
                        (1.0, lut[255]),
                    ];
                    params.curve_lut = lut;
                }
            }
            _ => {}
        }
    }

    println!(
        "[NP3 LOADED] {} | curve={} pts (lut[0]={:.2} lut[64]={:.2} lut[128]={:.2} lut[192]={:.2} lut[255]={:.2}) | bri={:.2} con={:.2} hi={:.2} sh={:.2} wh={:.2} bl={:.2} sat={:.2}",
        params.name,
        curve_pts_count,
        params.curve_lut[0],
        params.curve_lut[64],
        params.curve_lut[128],
        params.curve_lut[192],
        params.curve_lut[255],
        params.brightness,
        params.contrast,
        params.highlights,
        params.shadows,
        params.whites,
        params.blacks,
        params.saturation
    );

    Ok(params)
}

#[inline]
fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

#[inline]
fn apply_lut(lut: &[f32], x: f32) -> f32 {
    if lut.is_empty() {
        return x;
    }
    let clamped = x.clamp(0.0, 1.0);
    let pos = clamped * (lut.len() - 1) as f32;
    let i0 = pos.floor() as usize;
    let i1 = (i0 + 1).min(lut.len() - 1);
    let frac = pos - i0 as f32;
    lut[i0] * (1.0 - frac) + lut[i1] * frac
}

#[inline]
#[allow(dead_code)]
fn rgb_to_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = 0.5 * (max + min);
    let d = max - min;
    if d < 1e-5 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if (max - r).abs() < 1e-6 {
        ((g - b) / d + if g < b { 6.0 } else { 0.0 }) / 6.0
    } else if (max - g).abs() < 1e-6 {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    (h, s, l)
}

#[inline]
fn hue_to_rgb(p: f32, q: f32, mut t: f32) -> f32 {
    if t < 0.0 { t += 1.0; }
    if t > 1.0 { t -= 1.0; }
    if t < 1.0 / 6.0 { return p + (q - p) * 6.0 * t; }
    if t < 0.5 { return q; }
    if t < 2.0 / 3.0 { return p + (q - p) * (2.0 / 3.0 - t) * 6.0; }
    p
}

#[inline]
fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    if s < 1e-5 {
        return (l, l, l);
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    (
        hue_to_rgb(p, q, h + 1.0 / 3.0),
        hue_to_rgb(p, q, h),
        hue_to_rgb(p, q, h - 1.0 / 3.0),
    )
}


// --- Перцептивное цветовое пространство OKLab / OKLCh ---
#[inline]
fn linear_srgb_to_oklab(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let l = 0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b;
    let m = 0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b;
    let s = 0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b;

    let l_ = l.max(0.0).cbrt();
    let m_ = m.max(0.0).cbrt();
    let s_ = s.max(0.0).cbrt();

    let big_l = 0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_;
    let a = 1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_;
    let b_ = 0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_;
    (big_l, a, b_)
}

#[inline]
fn oklab_to_linear_srgb(big_l: f32, a: f32, b: f32) -> (f32, f32, f32) {
    let l_ = big_l + 0.3963377774 * a + 0.2158037573 * b;
    let m_ = big_l - 0.1055613458 * a - 0.0638541728 * b;
    let s_ = big_l - 0.0894841775 * a - 1.2914855480 * b;

    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;

    let r = 4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s;
    let g = -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s;
    let b_ = -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s;
    (r, g, b_)
}

#[inline]
fn linear_srgb_to_oklch(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let (l, a, b_) = linear_srgb_to_oklab(r, g, b);
    let c = (a * a + b_ * b_).sqrt();
    let h = b_.atan2(a).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU; // 0.0..1.0
    (l, c, h)
}

#[inline]
fn oklch_to_linear_srgb(l: f32, c: f32, h: f32) -> (f32, f32, f32) {
    let ang = h * std::f32::consts::TAU;
    let a = c * ang.cos();
    let b = c * ang.sin();
    oklab_to_linear_srgb(l, a, b)
}

pub fn rgb8_to_linear_f32(rgb: &[u8]) -> Vec<f32> {
    rgb.par_iter()
        .map(|&v| srgb_to_linear(v as f32 / 255.0))
        .collect()
}


// --- Хроматическая адаптация Bradford для баланса белого ---
#[inline]
fn apply_bradford_wb(r: f32, g: f32, b: f32, r_mul: f32, g_mul: f32, b_mul: f32) -> (f32, f32, f32) {
    // Быстрый выход, если ББ не сдвинут
    if (r_mul - 1.0).abs() < 1e-4 && (g_mul - 1.0).abs() < 1e-4 && (b_mul - 1.0).abs() < 1e-4 {
        return (r, g, b);
    }

    // Линейный sRGB -> LMS (Bradford, свёрнуто через XYZ D65)
    let l = 0.8951 * r + 0.2664 * g - 0.1614 * b;
    let m = -0.7502 * r + 1.7135 * g + 0.0367 * b;
    let s = 0.0389 * r - 0.0685 * g + 1.0296 * b;

    // Масштабирование отклика колбочек по целевой точке белого
    let tl = 0.8951 * r_mul + 0.2664 * g_mul - 0.1614 * b_mul;
    let tm = -0.7502 * r_mul + 1.7135 * g_mul + 0.0367 * b_mul;
    let ts = 0.0389 * r_mul - 0.0685 * g_mul + 1.0296 * b_mul;

    let l_a = l * tl;
    let m_a = m * tm;
    let s_a = s * ts;

    // LMS -> линейный sRGB (обратная матрица Bradford)
    let nr = 0.9869929 * l_a - 0.1470543 * m_a + 0.1599627 * s_a;
    let ng = 0.4323053 * l_a + 0.5183603 * m_a + 0.0492912 * s_a;
    let nb = -0.0085287 * l_a + 0.0400428 * m_a + 0.9684867 * s_a;

    (nr.max(0.0), ng.max(0.0), nb.max(0.0))
}


/// Базовая матрица коррекции камеры (Camera Color Match под Nikon Z f / ZR).
/// По умолчанию — единичная. Заполняется коэффициентами по парам NEF + родной JPEG.
const CAMERA_MATCH_MATRIX: [[f32; 3]; 3] = [
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
];
const BASELINE_EV: f32 = 0.75;

#[inline]
fn apply_camera_match(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let m = CAMERA_MATCH_MATRIX;
    (
        (m[0][0] * r + m[0][1] * g + m[0][2] * b).max(0.0),
        (m[1][0] * r + m[1][1] * g + m[1][2] * b).max(0.0),
        (m[2][0] * r + m[2][1] * g + m[2][2] * b).max(0.0),
    )
}


const LUT3D_SIZE: usize = 33;

/// 3D LUT 33x33x33 в пространстве sRGB (запекает curve_lut + Color Grading + OKLCh Color Blender)
struct ColorLut3D {
    data: Vec<[f32; 3]>,
}

impl ColorLut3D {
    fn build(params: &PictureControlParams) -> Self {
        let has_cg = params
            .color_grading
            .iter()
            .any(|w| w.sat > 0.002 || w.luma.abs() > 0.002);
        let has_hsl = params
            .color_blender
            .iter()
            .any(|c| c.hue.abs() > 0.001 || c.chroma.abs() > 0.001 || c.luma.abs() > 0.001);

        let n = LUT3D_SIZE;
        let inv = 1.0 / (n - 1) as f32;
        let mut data = Vec::with_capacity(n * n * n);

        const NIKON_HUE_DEG: [f32; 9] = [0.0, 30.0, 60.0, 120.0, 180.0, 240.0, 270.0, 300.0, 360.0];

        for bi in 0..n {
            let b_in = bi as f32 * inv;
            for gi in 0..n {
                let g_in = gi as f32 * inv;
                for ri in 0..n {
                    let r_in = ri as f32 * inv;

                    let mut sr = apply_lut(&params.curve_lut, r_in);
                    let mut sg = apply_lut(&params.curve_lut, g_in);
                    let mut sb = apply_lut(&params.curve_lut, b_in);

                    if has_cg {
                        let lum_cg = (0.2126 * sr + 0.7152 * sg + 0.0722 * sb).clamp(0.0, 1.0);
                        let bal = params.cg_balance * 0.25;
                        let w_sh = (1.0 - (lum_cg / (0.5 + bal).max(0.1)).clamp(0.0, 1.0)).powi(2);
                        let w_hi = (((lum_cg - (0.5 + bal)) / (0.5 - bal).max(0.1)).clamp(0.0, 1.0)).powi(2);
                        let w_mid = (1.0 - w_sh - w_hi).max(0.0);
                        let weights = [w_sh, w_mid, w_hi];

                        let mut add_r = 0.0f32;
                        let mut add_g = 0.0f32;
                        let mut add_b = 0.0f32;
                        for i in 0..3 {
                            let wheel = params.color_grading[i];
                            let wt = weights[i] * params.cg_blending;
                            if wheel.sat > 0.002 {
                                let (tr, tg, tb) = hsl_to_rgb(wheel.hue, 1.0, 0.5);
                                add_r += (tr - 0.5) * wheel.sat * wt;
                                add_g += (tg - 0.5) * wheel.sat * wt;
                                add_b += (tb - 0.5) * wheel.sat * wt;
                            }
                            if wheel.luma.abs() > 0.002 {
                                let dl = wheel.luma * wt;
                                add_r += dl;
                                add_g += dl;
                                add_b += dl;
                            }
                        }
                        sr = (sr + add_r).clamp(0.0, 1.0);
                        sg = (sg + add_g).clamp(0.0, 1.0);
                        sb = (sb + add_b).clamp(0.0, 1.0);
                    }

                    if has_hsl {
                        let (mut l, mut c, mut h) = linear_srgb_to_oklch(
                            srgb_to_linear(sr),
                            srgb_to_linear(sg),
                            srgb_to_linear(sb),
                        );
                        let t = ((c - 0.006) / (0.055 - 0.006)).clamp(0.0, 1.0);
                        let c_mask = t * t * (3.0 - 2.0 * t);

                        if c_mask > 1e-4 {
                            let h_deg = h.rem_euclid(1.0) * 360.0;
                            let mut i0 = 0usize;
                            let mut frac = 0.0f32;
                            for k in 0..8 {
                                if h_deg >= NIKON_HUE_DEG[k] && h_deg < NIKON_HUE_DEG[k + 1] {
                                    i0 = k;
                                    frac = (h_deg - NIKON_HUE_DEG[k]) / (NIKON_HUE_DEG[k + 1] - NIKON_HUE_DEG[k]);
                                    break;
                                }
                            }
                            let i1 = (i0 + 1) % 8;

                            let c0 = params.color_blender[i0];
                            let c1 = params.color_blender[i1];
                            let dh = (c0.hue * (1.0 - frac) + c1.hue * frac) * c_mask;
                            let dc = (c0.chroma * (1.0 - frac) + c1.chroma * frac) * c_mask;
                            let dl = (c0.luma * (1.0 - frac) + c1.luma * frac) * c_mask;

                            h = (h + dh * 0.05).rem_euclid(1.0);
                            c = (c * (1.0 + dc)).clamp(0.0, 0.45);
                            l = (l + dl * 0.12).clamp(0.0, 1.0);

                            let (nr, ng, nb) = oklch_to_linear_srgb(l, c, h);
                            sr = linear_to_srgb(nr);
                            sg = linear_to_srgb(ng);
                            sb = linear_to_srgb(nb);
                        }
                    }

                    data.push([sr.clamp(0.0, 1.0), sg.clamp(0.0, 1.0), sb.clamp(0.0, 1.0)]);
                }
            }
        }

        Self { data }
    }

    #[inline]
    fn sample(&self, r: f32, g: f32, b: f32) -> (f32, f32, f32) {
        let max_i = (LUT3D_SIZE - 1) as f32;
        let rx = r.clamp(0.0, 1.0) * max_i;
        let gx = g.clamp(0.0, 1.0) * max_i;
        let bx = b.clamp(0.0, 1.0) * max_i;

        let r0 = rx.floor() as usize;
        let g0 = gx.floor() as usize;
        let b0 = bx.floor() as usize;
        let r1 = (r0 + 1).min(LUT3D_SIZE - 1);
        let g1 = (g0 + 1).min(LUT3D_SIZE - 1);
        let b1 = (b0 + 1).min(LUT3D_SIZE - 1);

        let fr = rx - r0 as f32;
        let fg = gx - g0 as f32;
        let fb = bx - b0 as f32;

        let idx = |ri: usize, gi: usize, bi: usize| -> [f32; 3] {
            self.data[(bi * LUT3D_SIZE + gi) * LUT3D_SIZE + ri]
        };

        let c000 = idx(r0, g0, b0);
        let c100 = idx(r1, g0, b0);
        let c010 = idx(r0, g1, b0);
        let c110 = idx(r1, g1, b0);
        let c001 = idx(r0, g0, b1);
        let c101 = idx(r1, g0, b1);
        let c011 = idx(r0, g1, b1);
        let c111 = idx(r1, g1, b1);

        let mut out = [0.0f32; 3];
        for ch in 0..3 {
            let c00 = c000[ch] + (c100[ch] - c000[ch]) * fr;
            let c10 = c010[ch] + (c110[ch] - c010[ch]) * fr;
            let c01 = c001[ch] + (c101[ch] - c001[ch]) * fr;
            let c11 = c011[ch] + (c111[ch] - c011[ch]) * fr;
            let c0 = c00 + (c10 - c00) * fg;
            let c1 = c01 + (c11 - c01) * fg;
            out[ch] = c0 + (c1 - c0) * fb;
        }
        (out[0], out[1], out[2])
    }
}

pub fn apply_linear_to_srgb8(src: &[f32], dst: &mut [u8], params: &PictureControlParams) {
    let ev_mul = 2.0f32.powf(params.exposure);
    let r_wb = 1.0 + params.wb_temp * 0.35 + params.wb_tint * 0.15;
    let g_wb = 1.0 - params.wb_tint * 0.20;
    let b_wb = 1.0 - params.wb_temp * 0.35 + params.wb_tint * 0.15;

    let contrast_factor = 1.0 + params.contrast;
    let sat_factor = 1.0 + params.saturation;
    let bright_mul = 2.0f32.powf(params.brightness * 2.0);

    let black_pt = params.blacks * 0.08;
    let white_pt = (1.0 - params.whites * 0.35).max(black_pt + 0.05);
    let wb_range = white_pt - black_pt;

    let lut3d = ColorLut3D::build(params);

    src.par_chunks_exact(3)
        .zip(dst.par_chunks_exact_mut(3))
        .for_each(|(sp, dp)| {
            let (wr, wg, wb) = apply_bradford_wb(sp[0], sp[1], sp[2], r_wb, g_wb, b_wb);
            let mut r = wr * ev_mul * bright_mul;
            let mut g = wg * ev_mul * bright_mul;
            let mut b = wb * ev_mul * bright_mul;

            r = ((r - black_pt) / wb_range).max(0.0);
            g = ((g - black_pt) / wb_range).max(0.0);
            b = ((b - black_pt) / wb_range).max(0.0);

            // Мягкие перцептивные маски теней/светов и экспозиционный (EV) сдвиг
            let luma_in = (0.2126 * r + 0.7152 * g + 0.0722 * b).max(0.0);
            // Переводим яркость для масок в перцептивную шкалу (близко к sRGB), где 0.18 -> ~0.46
            let luma_perc = luma_in.powf(0.45).clamp(0.0, 1.0);
            let shadow_mask = (1.0 - luma_perc).powf(2.2);
            let highlight_mask = luma_perc.powf(2.2);
            let ev_shift = params.shadows * shadow_mask * 1.5 + params.highlights * highlight_mask * 1.25;
            let tone_gain = 2.0f32.powf(ev_shift);
            r *= tone_gain;
            g *= tone_gain;
            b *= tone_gain;

            // Мягкий контраст вокруг 18% серого (без жёсткого перегиба)
            if (contrast_factor - 1.0).abs() > 1e-4 {
                let pivot = 0.18f32;
                let c_pow = 1.0 + params.contrast * 0.75;
                r = (r / pivot).max(0.0).powf(c_pow) * pivot;
                g = (g / pivot).max(0.0).powf(c_pow) * pivot;
                b = (b / pivot).max(0.0).powf(c_pow) * pivot;
            }

            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            r = (luma + (r - luma) * sat_factor).max(0.0);
            g = (luma + (g - luma) * sat_factor).max(0.0);
            b = (luma + (b - luma) * sat_factor).max(0.0);

            // Универсальная базовая тоновая кривая (ACES Filmic tone mapping + linear -> sRGB)
            let aces_filmic = |x: f32| -> f32 {
                let v = x.max(0.0);
                let a = 2.51;
                let b = 0.03;
                let c = 2.43;
                let d = 0.59;
                let e = 0.14;
                ((v * (a * v + b)) / (v * (c * v + d) + e)).clamp(0.0, 1.0)
            };
            // Luminance-preserving ACES Filmic (не обесцвечивает света и не уводит красные в оранжевый)
            let (cr, cg, cb) = apply_camera_match(r, g, b);
            let baseline_mul = 2.0f32.powf(BASELINE_EV);
            let br = (cr * baseline_mul).max(0.0);
            let bg = (cg * baseline_mul).max(0.0);
            let bb = (cb * baseline_mul).max(0.0);
            let luma_pre = (0.2126 * br + 0.7152 * bg + 0.0722 * bb).max(1e-6);
            let luma_mapped = aces_filmic(luma_pre);
            let scale = luma_mapped / luma_pre;

            let mr = (br * scale).clamp(0.0, 1.0);
            let mg = (bg * scale).clamp(0.0, 1.0);
            let mb = (bb * scale).clamp(0.0, 1.0);

            let (sr, sg, sb) = lut3d.sample(
                linear_to_srgb(mr),
                linear_to_srgb(mg),
                linear_to_srgb(mb),
            );

            dp[0] = (sr.clamp(0.0, 1.0) * 255.0).round() as u8;
            dp[1] = (sg.clamp(0.0, 1.0) * 255.0).round() as u8;
            dp[2] = (sb.clamp(0.0, 1.0) * 255.0).round() as u8;
        });
}


pub fn sidecar_path(nef_path: &Path) -> PathBuf {
    let mut os = nef_path.as_os_str().to_os_string();
    os.push(".imtruenikon.json");
    PathBuf::from(os)
}

pub fn save_sidecar(nef_path: &Path, params: &PictureControlParams) {
    let path = sidecar_path(nef_path);
    if let Ok(json) = serde_json::to_string_pretty(params) {
        let _ = std::fs::write(path, json);
    }
}

pub fn load_sidecar(nef_path: &Path) -> Option<PictureControlParams> {
    let path = sidecar_path(nef_path);
    let data = std::fs::read_to_string(path).ok()?;
    let mut params: PictureControlParams = serde_json::from_str(&data).ok()?;
    if params.curve_lut.len() != 256 {
        params.rebuild_curve_lut();
    }
    Some(params)
}
