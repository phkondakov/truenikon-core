use std::path::Path;
use std::fs::File;
use std::io::BufWriter;
use image::codecs::jpeg::JpegEncoder;

pub fn build_exif_app1_from_nef(nef_path: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut f = File::open(nef_path).ok()?;
    let mut buf = vec![0u8; 262_144];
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
    let r_u16 = |o: usize| -> Option<u16> {
        let b: [u8; 2] = data.get(o..o + 2)?.try_into().ok()?;
        Some(if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    };
    let r_u32 = |o: usize| -> Option<u32> {
        let b: [u8; 4] = data.get(o..o + 4)?.try_into().ok()?;
        Some(if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    };

    let read_ascii = |ifd_entry: usize, count: usize| -> Option<Vec<u8>> {
        if count == 0 || count > 500 {
            return None;
        }
        let raw = if count <= 4 {
            data.get(ifd_entry + 8..ifd_entry + 8 + count)?
        } else {
            let off = r_u32(ifd_entry + 8)? as usize;
            data.get(off..off + count)?
        };
        let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
        let mut s = raw[..end].to_vec();
        if s.is_empty() {
            return None;
        }
        s.push(0);
        Some(s)
    };

    let read_rational = |ifd_entry: usize| -> Option<(u32, u32)> {
        let off = r_u32(ifd_entry + 8)? as usize;
        let num = r_u32(off)?;
        let den = r_u32(off + 4)?;
        if den == 0 {
            return None;
        }
        Some((num, den))
    };

    let ifd0_off = r_u32(4)? as usize;
    let ifd0_cnt = r_u16(ifd0_off)? as usize;

    let mut main_tags: Vec<(u16, u16, u32, Vec<u8>)> = Vec::new();
    let mut exif_ifd_off: Option<usize> = None;

    for i in 0..ifd0_cnt {
        let e = ifd0_off + 2 + i * 12;
        if e + 12 > data.len() {
            break;
        }
        let tag = r_u16(e)?;
        let ttype = r_u16(e + 2)?;
        let count = r_u32(e + 4)? as usize;
        match tag {
            0x8769 if count == 1 => {
                exif_ifd_off = Some(r_u32(e + 8)? as usize);
            }
            271 | 272 | 306 | 315 | 33432 if ttype == 2 => {
                if let Some(bytes) = read_ascii(e, count) {
                    main_tags.push((tag, 2, bytes.len() as u32, bytes));
                }
            }
            _ => {}
        }
    }

    let mut sub_tags: Vec<(u16, u16, u32, Vec<u8>)> = Vec::new();
    if let Some(sub_off) = exif_ifd_off {
        if let Some(sub_cnt) = r_u16(sub_off) {
            for i in 0..sub_cnt as usize {
                let e = sub_off + 2 + i * 12;
                if e + 12 > data.len() {
                    break;
                }
                let tag = r_u16(e)?;
                let ttype = r_u16(e + 2)?;
                let count = r_u32(e + 4)? as usize;
                match tag {
                    36867 | 36868 | 42036 if ttype == 2 => {
                        if let Some(bytes) = read_ascii(e, count) {
                            sub_tags.push((tag, 2, bytes.len() as u32, bytes));
                        }
                    }
                    33434 | 33437 | 37386 if ttype == 5 && count == 1 => {
                        if let Some((num, den)) = read_rational(e) {
                            let mut b = Vec::with_capacity(8);
                            b.extend_from_slice(&num.to_le_bytes());
                            b.extend_from_slice(&den.to_le_bytes());
                            sub_tags.push((tag, 5, 1, b));
                        }
                    }
                    34855 if ttype == 3 && count >= 1 => {
                        let iso = r_u16(e + 8)?;
                        sub_tags.push((34855, 3, 1, iso.to_le_bytes().to_vec()));
                    }
                    _ => {}
                }
            }
        }
    }

    if main_tags.is_empty() && sub_tags.is_empty() {
        return None;
    }

    // Orientation = 1 (пиксели уже повернуты физически)
    main_tags.push((274, 3, 1, 1u16.to_le_bytes().to_vec()));
    main_tags.sort_by_key(|t| t.0);
    sub_tags.sort_by_key(|t| t.0);

    let has_sub = !sub_tags.is_empty();
    let main_count = main_tags.len() + if has_sub { 1 } else { 0 };
    let sub_off_out = 8 + 2 + 12 * main_count + 4;
    if has_sub {
        main_tags.push((34665, 4, 1, (sub_off_out as u32).to_le_bytes().to_vec()));
        main_tags.sort_by_key(|t| t.0);
    }

    let data_start = if has_sub {
        sub_off_out + 2 + 12 * sub_tags.len() + 4
    } else {
        sub_off_out
    };

    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"II");
    tiff.extend_from_slice(&42u16.to_le_bytes());
    tiff.extend_from_slice(&8u32.to_le_bytes());

    let mut extra = Vec::new();
    let groups: [&[(u16, u16, u32, Vec<u8>)]; 2] = [
        &main_tags,
        if has_sub { &sub_tags } else { &[] },
    ];
    for (gi, group) in groups.iter().enumerate() {
        if gi == 1 && !has_sub {
            continue;
        }
        tiff.extend_from_slice(&(group.len() as u16).to_le_bytes());
        for (tag, ttype, count, val) in *group {
            tiff.extend_from_slice(&tag.to_le_bytes());
            tiff.extend_from_slice(&ttype.to_le_bytes());
            tiff.extend_from_slice(&count.to_le_bytes());
            if val.len() <= 4 {
                tiff.extend_from_slice(val);
                tiff.resize(tiff.len() + (4 - val.len()), 0);
            } else {
                let off = (data_start + extra.len()) as u32;
                tiff.extend_from_slice(&off.to_le_bytes());
                extra.extend_from_slice(val);
                if extra.len() % 2 != 0 {
                    extra.push(0);
                }
            }
        }
        tiff.extend_from_slice(&0u32.to_le_bytes());
    }
    tiff.extend_from_slice(&extra);

    let mut payload = Vec::with_capacity(6 + tiff.len());
    payload.extend_from_slice(b"Exif\0\0");
    payload.extend_from_slice(&tiff);
    if payload.len() + 2 > u16::MAX as usize {
        return None;
    }
    Some(payload)
}

pub fn save_jpeg(
    path: &Path,
    src_nef: Option<&Path>,
    w: u32,
    h: u32,
    rgb: &[u8],
    quality: u8,
) -> anyhow::Result<()> {
    let mut jpeg_bytes = Vec::new();
    {
        let mut encoder = JpegEncoder::new_with_quality(&mut jpeg_bytes, quality.clamp(50, 100));
        encoder.encode(rgb, w, h, image::ExtendedColorType::Rgb8)?;
    }

    let file = File::create(path)?;
    let mut writer = BufWriter::new(file);
    use std::io::Write;
    if let Some(exif) = src_nef.and_then(build_exif_app1_from_nef) {
        if jpeg_bytes.len() >= 2 && jpeg_bytes[0] == 0xFF && jpeg_bytes[1] == 0xD8 {
            writer.write_all(&[0xFF, 0xD8, 0xFF, 0xE1])?;
            let seg_len = (exif.len() + 2) as u16;
            writer.write_all(&seg_len.to_be_bytes())?;
            writer.write_all(&exif)?;
            writer.write_all(&jpeg_bytes[2..])?;
            return Ok(());
        }
    }
    writer.write_all(&jpeg_bytes)?;
    Ok(())
}
