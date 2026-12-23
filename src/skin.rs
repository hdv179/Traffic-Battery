//! Skin của TrafficMonitor: thư mục chứa skin.ini + background(.png|.bmp) / background_l(.png|.bmp).
//! Chỉ hỗ trợ định dạng .ini (không hỗ trợ skin.xml).

use crate::layout::Id;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SkinItem {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    /// 0 trái, 1 phải, 2 giữa
    pub align: u8,
    pub show: bool,
}

#[derive(Clone, Debug, Default)]
pub struct SkinLayout {
    pub width: i32,
    pub height: i32,
    pub items: HashMap<Id, SkinItem>,
}

#[derive(Clone, Debug, Default)]
pub struct SkinDef {
    pub dir: PathBuf,
    pub author: String,
    /// Màu chữ 0xRRGGBB cho Up, Down, Cpu, Mem (một màu thì lặp lại).
    pub colors: [u32; 4],
    pub text_height: i32,
    pub font_name: Option<String>,
    pub font_size: Option<i32>,
    pub labels: HashMap<Id, String>,
    pub large: SkinLayout,
    pub small: SkinLayout,
}

/// Ảnh premultiplied ARGB (0xAARRGGBB).
#[derive(Clone, Debug, Default)]
pub struct Image {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

fn parse_ini(text: &str) -> HashMap<String, HashMap<String, String>> {
    let mut out: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut sec = String::new();
    for line in text.lines() {
        let l = line.trim().trim_start_matches('\u{feff}');
        if l.is_empty() || l.starts_with(';') {
            continue;
        }
        if l.starts_with('[') && l.ends_with(']') {
            sec = l[1..l.len() - 1].to_lowercase();
            continue;
        }
        if let Some((k, v)) = l.split_once('=') {
            let v = v.trim().trim_matches('"').to_string();
            out.entry(sec.clone()).or_default().insert(k.trim().to_lowercase(), v);
        }
    }
    out
}

/// COLORREF (0x00BBGGRR, thập phân) -> 0xRRGGBB.
pub fn colorref_to_rgb(v: u32) -> u32 {
    ((v & 0xFF) << 16) | (v & 0xFF00) | ((v >> 16) & 0xFF)
}

fn geti(m: &HashMap<String, String>, k: &str) -> i32 {
    m.get(k).and_then(|v| v.trim().parse().ok()).unwrap_or(0)
}

fn layout_from(m: &HashMap<String, String>, suf: &str) -> SkinLayout {
    let mut l = SkinLayout { width: geti(m, &format!("width_{suf}")), height: geti(m, &format!("height_{suf}")), items: HashMap::new() };
    for (name, id) in [("up", Id::Up), ("down", Id::Down), ("cpu", Id::Cpu), ("memory", Id::Mem)] {
        let show = m.get(&format!("show_{name}_{suf}")).map_or(true, |v| v.trim() != "0");
        l.items.insert(
            id,
            SkinItem {
                x: geti(m, &format!("{name}_x_{suf}")),
                y: geti(m, &format!("{name}_y_{suf}")),
                w: geti(m, &format!("{name}_width_{suf}")),
                align: geti(m, &format!("{name}_align_{suf}")) as u8,
                show,
            },
        );
    }
    l
}

pub fn parse(ini: &str, dir: &Path) -> Option<SkinDef> {
    let t = parse_ini(ini);
    // Skin không khai báo [layout] dùng bố cục mặc định của TrafficMonitor.
    let dft = parse_ini(include_str!("default_layout.ini"));
    let skin = t.get("skin")?;
    let lay = t.get("layout").or_else(|| dft.get("layout"))?;
    let mut colors = [0xFFFFFFu32; 4];
    if let Some(tc) = skin.get("text_color") {
        let vals: Vec<u32> = tc.split(',').filter_map(|x| x.trim().parse::<u32>().ok()).map(colorref_to_rgb).collect();
        if vals.len() == 1 {
            colors = [vals[0]; 4];
        } else if vals.len() >= 4 {
            colors.copy_from_slice(&vals[..4]);
        } else if !vals.is_empty() {
            colors = [vals[0]; 4];
        }
    }
    let mut labels = HashMap::new();
    for (k, id) in [("up_string", Id::Up), ("down_string", Id::Down), ("cpu_string", Id::Cpu), ("memory_string", Id::Mem)] {
        if let Some(v) = skin.get(k) {
            labels.insert(id, v.clone());
        }
    }
    let large = layout_from(lay, "l");
    if large.width <= 0 || large.height <= 0 {
        return None;
    }
    Some(SkinDef {
        dir: dir.to_path_buf(),
        author: skin.get("skin_author").cloned().unwrap_or_default(),
        colors,
        text_height: geti(lay, "text_height").max(8),
        font_name: skin.get("font_name").filter(|s| !s.is_empty()).cloned(),
        font_size: skin.get("font_size").and_then(|v| v.parse().ok()),
        labels,
        large,
        small: layout_from(lay, "s"),
    })
}

/// Đọc skin từ thư mục; None nếu thiếu / sai định dạng.
pub fn load(dir: &Path) -> Option<SkinDef> {
    let bytes = std::fs::read(dir.join("skin.ini")).ok()?;
    let text = String::from_utf8(bytes.clone()).unwrap_or_else(|_| String::from_utf8_lossy(&bytes).into_owned());
    parse(&text, dir)
}

/// Danh sách thư mục skin hợp lệ trong `root`.
pub fn list(root: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(root)
        .map(|d| d.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.join("skin.ini").is_file()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

fn premul(r: u8, g: u8, b: u8, a: u8) -> u32 {
    let m = |c: u8| (c as u32 * a as u32 + 127) / 255;
    ((a as u32) << 24) | (m(r) << 16) | (m(g) << 8) | m(b)
}

pub fn decode_png(bytes: &[u8]) -> Option<Image> {
    let mut dec = png::Decoder::new(bytes);
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as i32, info.height as i32);
    let mut px = Vec::with_capacity((w * h) as usize);
    let d = &buf[..info.buffer_size()];
    match info.color_type {
        png::ColorType::Rgba => d.chunks_exact(4).for_each(|c| px.push(premul(c[0], c[1], c[2], c[3]))),
        png::ColorType::Rgb => d.chunks_exact(3).for_each(|c| px.push(premul(c[0], c[1], c[2], 255))),
        png::ColorType::GrayscaleAlpha => d.chunks_exact(2).for_each(|c| px.push(premul(c[0], c[0], c[0], c[1]))),
        png::ColorType::Grayscale => d.iter().for_each(|&g| px.push(premul(g, g, g, 255))),
        _ => return None,
    }
    Some(Image { w, h, px })
}

/// BMP không nén 24 / 32 bit.
pub fn decode_bmp(b: &[u8]) -> Option<Image> {
    if b.len() < 54 || &b[0..2] != b"BM" {
        return None;
    }
    let u32le = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    let off = u32le(10) as usize;
    let w = u32le(18) as i32;
    let hraw = u32le(22) as i32;
    let bpp = u16::from_le_bytes([b[28], b[29]]);
    let comp = u32le(30);
    if comp != 0 || (bpp != 24 && bpp != 32) || w <= 0 || hraw == 0 {
        return None;
    }
    let (h, top_down) = if hraw < 0 { (-hraw, true) } else { (hraw, false) };
    let bytes_pp = (bpp / 8) as usize;
    let stride = ((w as usize * bytes_pp + 3) / 4) * 4;
    if b.len() < off + stride * h as usize {
        return None;
    }
    let mut px = vec![0u32; (w * h) as usize];
    for row in 0..h as usize {
        let src_row = if top_down { row } else { h as usize - 1 - row };
        let base = off + src_row * stride;
        for col in 0..w as usize {
            let o = base + col * bytes_pp;
            px[row * w as usize + col] = premul(b[o + 2], b[o + 1], b[o], 255);
        }
    }
    Some(Image { w, h, px })
}

pub fn load_image(dir: &Path, stem: &str) -> Option<Image> {
    for (ext, png_fmt) in [("png", true), ("bmp", false)] {
        if let Ok(bytes) = std::fs::read(dir.join(format!("{stem}.{ext}"))) {
            let img = if png_fmt { decode_png(&bytes) } else { decode_bmp(&bytes) };
            if img.is_some() {
                return img;
            }
        }
    }
    None
}

/// Phóng ảnh (nearest) về kích thước mới.
pub fn scale(img: &Image, w: i32, h: i32) -> Vec<u32> {
    let mut out = vec![0u32; (w.max(0) * h.max(0)) as usize];
    if img.w <= 0 || img.h <= 0 {
        return out;
    }
    for y in 0..h {
        let sy = (y as i64 * img.h as i64 / h as i64) as i32;
        for x in 0..w {
            let sx = (x as i64 * img.w as i64 / w as i64) as i32;
            out[(y * w + x) as usize] = img.px[(sy * img.w + sx) as usize];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const INI: &str = "\u{feff}[skin]\ntext_color=16384\nskin_author=\"zy\"\nup_string=\"U: \"\n[layout]\ntext_height=20\nwidth_l=232\nheight_l=55\nup_x_l=12\nup_y_l=8\nup_width_l=108\nup_align_l=0\ndown_x_l=120\ndown_y_l=8\ndown_width_l=110\ndown_align_l=1\ncpu_x_l=12\ncpu_y_l=28\ncpu_width_l=108\nmemory_x_l=120\nmemory_y_l=28\nmemory_width_l=110\nshow_up_l=1\nshow_down_l=1\nshow_cpu_l=1\nshow_memory_l=1\nwidth_s=232\nheight_s=40\nup_x_s=12\nup_y_s=10\nup_width_s=108\ndown_x_s=120\ndown_y_s=10\ndown_width_s=110\nshow_up_s=1\nshow_down_s=1\nshow_cpu_s=0\nshow_memory_s=0\n";

    #[test]
    fn parses_default_skin() {
        let s = parse(INI, Path::new("x")).unwrap();
        assert_eq!(s.author, "zy");
        assert_eq!(s.colors, [0x004000; 4]); // COLORREF 16384 = G 0x40
        assert_eq!(s.text_height, 20);
        assert_eq!((s.large.width, s.large.height), (232, 55));
        assert_eq!(s.large.items[&Id::Down], SkinItem { x: 120, y: 8, w: 110, align: 1, show: true });
        assert!(!s.small.items[&Id::Cpu].show);
        assert!(s.small.items[&Id::Up].show);
        assert_eq!(s.labels[&Id::Up], "U: ");
    }

    #[test]
    fn colorref_swaps_channels() {
        assert_eq!(colorref_to_rgb(0x0000FF), 0xFF0000);
        assert_eq!(colorref_to_rgb(16777215), 0xFFFFFF);
    }

    #[test]
    fn per_item_colors() {
        let ini = INI.replace("text_color=16384", "text_color=255,65280,16711680,0");
        let s = parse(&ini, Path::new("x")).unwrap();
        assert_eq!(s.colors, [0xFF0000, 0x00FF00, 0x0000FF, 0x000000]);
    }

    #[test]
    fn missing_layout_uses_default() {
        let s = parse("[skin]\ntext_color=1\n", Path::new("x")).unwrap();
        assert_eq!((s.large.width, s.large.height), (232, 55));
        assert!(parse("[layout]\nwidth_l=1\n", Path::new("x")).is_none()); // thiếu [skin]
    }

    #[test]
    fn bmp_24bit_bottom_up() {
        // 2x2: hàng dưới (đọc trước) = đỏ, xanh lá ; hàng trên = xanh dương, trắng
        let mut b = vec![0u8; 54];
        b[0] = b'B';
        b[1] = b'M';
        b[10] = 54;
        b[14] = 40;
        b[18] = 2;
        b[22] = 2;
        b[26] = 1;
        b[28] = 24;
        let row = |a: [u8; 3], c: [u8; 3]| {
            let mut r = vec![a[2], a[1], a[0], c[2], c[1], c[0]]; // BGR
            r.extend([0, 0]); // padding tới 8 byte
            r
        };
        b.extend(row([255, 0, 0], [0, 255, 0]));
        b.extend(row([0, 0, 255], [255, 255, 255]));
        let img = decode_bmp(&b).unwrap();
        assert_eq!((img.w, img.h), (2, 2));
        assert_eq!(img.px[0], 0xFF0000FF); // trái-trên = xanh dương
        assert_eq!(img.px[3], 0xFF00FF00); // phải-dưới = xanh lá
    }

    #[test]
    fn png_roundtrip_with_alpha() {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, 2, 1);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&[255, 0, 0, 255, 0, 0, 255, 128]).unwrap();
        }
        let img = decode_png(&out).unwrap();
        assert_eq!(img.px[0], 0xFFFF0000);
        assert_eq!(img.px[1] >> 24, 128);
        assert_eq!(img.px[1] & 0xFF, 128); // premultiplied
    }

    #[test]
    fn scales_nearest() {
        let img = Image { w: 2, h: 1, px: vec![1, 2] };
        assert_eq!(scale(&img, 4, 1), vec![1, 1, 2, 2]);
    }

    #[test]
    fn real_skins_load_if_present() {
        let root = Path::new("skins");
        for d in list(root) {
            assert!(load(&d).is_some(), "{d:?}");
        }
    }
}
