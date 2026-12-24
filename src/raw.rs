use std::fs::File;
use std::path::Path;
use rawler::decoders::RawDecodeParams;
use rawler::imgop::develop::{Intermediate, ProcessingStep, RawDevelop};
use rawler::rawsource::RawSource;
use rawler::Orientation;
use crate::np3;

pub fn read_tiff_orientation(path: &Path) -> Option<Orientation> {
    use std::io::Read;
    let mut f = File::open(path).ok()?;
    let mut buf = vec![0u8; 65536];
    let n = f.read(&mut buf).ok()?;
    let data = &buf[..n];
    if data.len() < 16 {
        return None;
    }
    let le = match &data[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let read_u16 = |off: usize| -> Option<u16> {
        let b: [u8; 2] = data.get(off..off + 2)?.try_into().ok()?;
        Some(if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    };
    let read_u32 = |off: usize| -> Option<u32> {
        let b: [u8; 4] = data.get(off..off + 4)?.try_into().ok()?;
        Some(if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    };

    let ifd_off = read_u32(4)? as usize;
    let count = read_u16(ifd_off)? as usize;
    for i in 0..count {
        let e = ifd_off + 2 + i * 12;
        if read_u16(e)? == 0x0112 {
            return match read_u16(e + 8)? {
                1 => Some(Orientation::Normal),
                3 => Some(Orientation::Rotate180),
                6 => Some(Orientation::Rotate90),
                8 => Some(Orientation::Rotate270),
                _ => None,
            };
        }
    }
    None
}

pub fn apply_orientation_f32(
    w: usize,
    h: usize,
    src: Vec<f32>,
    orientation: Orientation,
) -> (usize, usize, Vec<f32>) {
    match orientation {
        Orientation::Normal => (w, h, src),
        Orientation::Rotate180 => {
            let mut dst = vec![0.0f32; src.len()];
            for y in 0..h {
                for x in 0..w {
                    let si = (y * w + x) * 3;
                    let di = ((h - 1 - y) * w + (w - 1 - x)) * 3;
                    dst[di..di + 3].copy_from_slice(&src[si..si + 3]);
                }
            }
            (w, h, dst)
        }
        Orientation::Rotate90 => {
            let (nw, nh) = (h, w);
            let mut dst = vec![0.0f32; src.len()];
            for y in 0..h {
                for x in 0..w {
                    let si = (y * w + x) * 3;
                    let di = (x * nw + (h - 1 - y)) * 3;
                    dst[di..di + 3].copy_from_slice(&src[si..si + 3]);
                }
            }
            (nw, nh, dst)
        }
        Orientation::Rotate270 => {
            let (nw, nh) = (h, w);
            let mut dst = vec![0.0f32; src.len()];
            for y in 0..h {
                for x in 0..w {
                    let si = (y * w + x) * 3;
                    let di = ((w - 1 - x) * nw + y) * 3;
                    dst[di..di + 3].copy_from_slice(&src[si..si + 3]);
                }
            }
            (nw, nh, dst)
        }
        Orientation::HorizontalFlip => {
            let mut dst = vec![0.0f32; src.len()];
            for y in 0..h {
                for x in 0..w {
                    let si = (y * w + x) * 3;
                    let di = (y * w + (w - 1 - x)) * 3;
                    dst[di..di + 3].copy_from_slice(&src[si..si + 3]);
                }
            }
            (w, h, dst)
        }
        Orientation::VerticalFlip => {
            let mut dst = vec![0.0f32; src.len()];
            for y in 0..h {
                for x in 0..w {
                    let si = (y * w + x) * 3;
                    let di = ((h - 1 - y) * w + x) * 3;
                    dst[di..di + 3].copy_from_slice(&src[si..si + 3]);
                }
            }
            (w, h, dst)
        }
        _ => (w, h, src),
    }
}

pub fn resize_linear_f32(w: usize, h: usize, src: &[f32], max_side: usize) -> (usize, usize, Vec<f32>) {
    let max_dim = w.max(h);
    if max_dim <= max_side {
        return (w, h, src.to_vec());
    }
    let scale = max_side as f32 / max_dim as f32;
    let nw = ((w as f32 * scale).round() as usize).max(1);
    let nh = ((h as f32 * scale).round() as usize).max(1);
    let mut dst = vec![0.0f32; nw * nh * 3];

    let x_ratio = (w - 1) as f32 / (nw - 1).max(1) as f32;
    let y_ratio = (h - 1) as f32 / (nh - 1).max(1) as f32;

    for y in 0..nh {
        let sy = y as f32 * y_ratio;
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(h - 1);
        let fy = sy - y0 as f32;

        for x in 0..nw {
            let sx = x as f32 * x_ratio;
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(w - 1);
            let fx = sx - x0 as f32;

            let i00 = (y0 * w + x0) * 3;
            let i10 = (y0 * w + x1) * 3;
            let i01 = (y1 * w + x0) * 3;
            let i11 = (y1 * w + x1) * 3;
            let di = (y * nw + x) * 3;

            for c in 0..3 {
                let top = src[i00 + c] * (1.0 - fx) + src[i10 + c] * fx;
                let bot = src[i01 + c] * (1.0 - fx) + src[i11 + c] * fx;
                dst[di + c] = top * (1.0 - fy) + bot * fy;
            }
        }
    }
    (nw, nh, dst)
}

pub fn decode_nef_to_linear_f32(path: &Path) -> anyhow::Result<(usize, usize, Vec<f32>, String)> {
    let rawsource = RawSource::new(path)?;
    let decoder = rawler::get_decoder(&rawsource)?;
    let rawimage = decoder.raw_image(&rawsource, &RawDecodeParams::default(), false)?;
    let orientation = rawimage.orientation;

    let developer = RawDevelop {
        steps: vec![
            ProcessingStep::Rescale,
            ProcessingStep::Demosaic,
            ProcessingStep::CropActiveArea,
            ProcessingStep::WhiteBalance,
            ProcessingStep::Calibrate,
            ProcessingStep::CropDefault,
        ],
    };

    let intermediate = developer.develop_intermediate(&rawimage)?;
    let (w, h, data, path_kind) = match intermediate {
        Intermediate::ThreeColor(img) => {
            let w = img.width;
            let h = img.height;
            let mut flat = Vec::with_capacity(w * h * 3);
            for px in img.data {
                flat.push(px[0]);
                flat.push(px[1]);
                flat.push(px[2]);
            }
            (w, h, flat, "ThreeColor f32")
        }
        other => {
            let dyn_img = other
                .to_dynamic_image()
                .ok_or_else(|| anyhow::anyhow!("Неподдерживаемый формат Intermediate"))?;
            let rgb = dyn_img.to_rgb8();
            let lin = np3::rgb8_to_linear_f32(rgb.as_raw());
            (rgb.width() as usize, rgb.height() as usize, lin, "fallback u8")
        }
    };

    let mut min_v = f32::INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    for &v in &data {
        if v < min_v {
            min_v = v;
        }
        if v > max_v {
            max_v = v;
        }
    }

    println!(
        "[RAW CHECK] {} | {} | {}x{} | MIN={:.4} MAX={:.4}",
        path.file_name().and_then(|s| s.to_str()).unwrap_or("NEF"),
        path_kind,
        w,
        h,
        min_v,
        max_v
    );

    let info = format!(
        "{} {} | {}x{} | MAX={:.2}",
        rawimage.make, rawimage.model, rawimage.width, rawimage.height, max_v
    );

    let orientation = if matches!(orientation, Orientation::Normal) {
        read_tiff_orientation(path).unwrap_or(orientation)
    } else {
        orientation
    };
    let (ow, oh, odata) = apply_orientation_f32(w, h, data, orientation);
    Ok((ow, oh, odata, info))
}
