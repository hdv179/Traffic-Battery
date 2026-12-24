//! RunCat365-inspired animated runners (Cat, Parrot, Horse, Rocket, Coffee)
//! whose animation speed scales dynamically with system load (CPU, RAM, GPU, Network).

use serde::{Deserialize, Serialize};
use std::path::Path;

/// Ảnh premultiplied ARGB (0xAARRGGBB).
#[derive(Clone, Debug, Default)]
pub struct Image {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

fn premul(r: u8, g: u8, b: u8, a: u8) -> u32 {
    let m = |c: u8| (c as u32 * a as u32 + 127) / 255;
    ((a as u32) << 24) | (m(r) << 16) | (m(g) << 8) | m(b)
}

fn decode_png(bytes: &[u8]) -> Option<Image> {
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
fn decode_bmp(b: &[u8]) -> Option<Image> {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Runner {
    Cat,
    Parrot,
    Horse,
    Rocket,
    Coffee,
}

impl Runner {
    pub const ALL: [Runner; 5] = [Runner::Cat, Runner::Parrot, Runner::Horse, Runner::Rocket, Runner::Coffee];

    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(Runner::Cat)
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&r| r == self).unwrap_or(0)
    }

    pub fn label(self, vi: bool) -> &'static str {
        match (self, vi) {
            (Runner::Cat, false) => "Cat (RunCat)",
            (Runner::Cat, true) => "Mèo chạy (RunCat)",
            (Runner::Parrot, false) => "Party Parrot",
            (Runner::Parrot, true) => "Vẹt (Party Parrot)",
            (Runner::Horse, false) => "Galloping Horse",
            (Runner::Horse, true) => "Ngựa phi",
            (Runner::Rocket, false) => "Rocket",
            (Runner::Rocket, true) => "Tên lửa",
            (Runner::Coffee, false) => "Steaming Coffee",
            (Runner::Coffee, true) => "Cà phê nóng",
        }
    }

    pub fn frame_count(self) -> usize {
        match self {
            Runner::Cat => CAT_FRAMES.len(),
            Runner::Parrot => PARROT_FRAMES.len(),
            Runner::Horse => HORSE_FRAMES.len(),
            Runner::Rocket => ROCKET_FRAMES.len(),
            Runner::Coffee => COFFEE_FRAMES.len(),
        }
    }

    pub fn frame(self, idx: usize) -> &'static [&'static str; 16] {
        let frames: &'static [[&'static str; 16]] = match self {
            Runner::Cat => &CAT_FRAMES,
            Runner::Parrot => &PARROT_FRAMES,
            Runner::Horse => &HORSE_FRAMES,
            Runner::Rocket => &ROCKET_FRAMES,
            Runner::Coffee => &COFFEE_FRAMES,
        };
        &frames[idx % frames.len()]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpeedSource {
    Cpu,
    Memory,
    Gpu,
    Network,
}

impl SpeedSource {
    pub const ALL: [SpeedSource; 4] = [SpeedSource::Cpu, SpeedSource::Memory, SpeedSource::Gpu, SpeedSource::Network];

    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(SpeedSource::Cpu)
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&s| s == self).unwrap_or(0)
    }
}

/// Computes frame interval in milliseconds from a 0..100 utilization percentage.
/// At 0% load -> 200ms (slow stroll); at 100% load -> 25ms (full sprint).
pub fn frame_interval_ms(load_pct: f32) -> u32 {
    let u = load_pct.clamp(0.0, 100.0);
    (200.0 / (1.0 + u * 0.07)).clamp(25.0, 200.0).round() as u32
}

/// Same as `frame_interval_ms`, but respects `fps_limit` (0 = unlimited).
pub fn frame_interval_ms_capped(load_pct: f32, fps_limit: u8) -> u32 {
    let base = frame_interval_ms(load_pct);
    if fps_limit == 0 {
        base
    } else {
        let min_ms = (1000 / fps_limit as u32).max(25);
        base.max(min_ms)
    }
}

#[derive(Clone, Debug)]
pub enum CustomFrame {
    Grid(Vec<String>),
    Img(Image),
}

#[derive(Clone, Debug)]
pub struct CustomRunner {
    pub name: String,
    pub frames: Vec<CustomFrame>,
}

#[derive(Deserialize)]
struct JsonProfile {
    name: String,
    frames: Vec<Vec<String>>,
}

/// Creates `%APPDATA%\TrafficBattery\runners\` and writes a sample README if missing.
pub fn ensure_runners_dir(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    let readme = dir.join("README.txt");
    if !readme.exists() {
        let _ = std::fs::write(
            readme,
            "Custom Runners for TrafficBattery (RunCat 365)\r\n\
             ==============================================\r\n\
             Option 1 (Images):\r\n\
               Create a subfolder, e.g. runners\\MyCat\\\r\n\
               Put frame images inside sorted by name: 0.png, 1.png, 2.png... (or .bmp)\r\n\r\n\
             Option 2 (profiles.json):\r\n\
               Create runners\\profiles.json with an array of { \"name\": \"...\", \"frames\": [[16 strings of 16 chars]] }\r\n\
               Characters: '.' transparent, '#' foreground, 'E' eye, 'A' party, 'B' orange, 'C' red, 'S' cyan.\r\n",
        );
    }
}

/// Loads custom runners from `runners/` (subfolders of PNG/BMP frames and/or `profiles.json`).
pub fn load_custom_runners(dir: &Path) -> Vec<CustomRunner> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    let mut subdirs = Vec::new();
    for ent in entries.flatten() {
        let p = ent.path();
        if p.is_dir() {
            subdirs.push(p);
        }
    }
    subdirs.sort();
    for sd in subdirs {
        let Some(name) = sd.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
        let Ok(files) = std::fs::read_dir(&sd) else { continue };
        let mut imgs: Vec<_> = files
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .map_or(false, |e| e.eq_ignore_ascii_case("png") || e.eq_ignore_ascii_case("bmp"))
            })
            .collect();
        imgs.sort();
        let mut frames = Vec::new();
        for img_path in imgs {
            if let Ok(bytes) = std::fs::read(&img_path) {
                let is_png = img_path.extension().and_then(|e| e.to_str()).map_or(false, |e| e.eq_ignore_ascii_case("png"));
                if let Some(im) = if is_png { decode_png(&bytes) } else { decode_bmp(&bytes) } {
                    frames.push(CustomFrame::Img(im));
                }
            }
        }
        if !frames.is_empty() {
            out.push(CustomRunner { name, frames });
        }
    }
    if let Ok(json_str) = std::fs::read_to_string(dir.join("profiles.json")) {
        if let Ok(profiles) = serde_json::from_str::<Vec<JsonProfile>>(&json_str) {
            for p in profiles {
                let frames: Vec<CustomFrame> = p
                    .frames
                    .into_iter()
                    .filter(|g| !g.is_empty())
                    .map(CustomFrame::Grid)
                    .collect();
                if !frames.is_empty() {
                    out.push(CustomRunner { name: p.name, frames });
                }
            }
        }
    }
    out
}

/// Blits either a `CustomFrame::Grid` or `CustomFrame::Img` onto an ARGB buffer.
pub fn blit_custom_frame(
    px: &mut [u32],
    buf_w: i32,
    buf_h: i32,
    dx: i32,
    dy: i32,
    size: i32,
    frame: &CustomFrame,
    fg: u32,
    frame_idx: usize,
    straight_alpha: bool,
) {
    match frame {
        CustomFrame::Grid(rows) => {
            if rows.is_empty() || size <= 0 || buf_w <= 0 || buf_h <= 0 {
                return;
            }
            let gh = rows.len() as i32;
            for py in 0..size {
                let ty = dy + py;
                if ty < 0 || ty >= buf_h {
                    continue;
                }
                let sy = (py * gh / size).clamp(0, gh - 1) as usize;
                let row = rows[sy].as_bytes();
                let gw = row.len().max(1) as i32;
                for px_x in 0..size {
                    let tx = dx + px_x;
                    if tx < 0 || tx >= buf_w {
                        continue;
                    }
                    let sx = (px_x * gw / size).clamp(0, gw - 1) as usize;
                    let ch = row.get(sx).copied().unwrap_or(b'.');
                    let color = match ch {
                        b'#' => fg,
                        b'E' => {
                            let luma = ((fg >> 16) & 0xFF) + ((fg >> 8) & 0xFF) + (fg & 0xFF);
                            if luma > 384 { 0x1E1E1E } else { 0xF5F5F5 }
                        }
                        b'A' => parrot_accent(frame_idx),
                        b'B' => 0xFF9E3D,
                        b'C' => 0xFF4D4D,
                        b'S' => 0x70D6FF,
                        _ => continue,
                    };
                    px[(ty * buf_w + tx) as usize] = 0xFF000000 | (color & 0xFFFFFF);
                }
            }
        }
        CustomFrame::Img(img) => {
            if img.w <= 0 || img.h <= 0 || size <= 0 || buf_w <= 0 || buf_h <= 0 {
                return;
            }
            for py in 0..size {
                let ty = dy + py;
                if ty < 0 || ty >= buf_h {
                    continue;
                }
                let sy = (py * img.h / size).clamp(0, img.h - 1);
                for px_x in 0..size {
                    let tx = dx + px_x;
                    if tx < 0 || tx >= buf_w {
                        continue;
                    }
                    let sx = (px_x * img.w / size).clamp(0, img.w - 1);
                    let src = img.px[(sy * img.w + sx) as usize];
                    let sa = src >> 24;
                    if sa == 0 {
                        continue;
                    }
                    let idx = (ty * buf_w + tx) as usize;
                    if sa == 255 {
                        px[idx] = src;
                    } else if !straight_alpha {
                        // src is premultiplied ARGB
                        let dst = px[idx];
                        let isa = 255 - sa;
                        let a = sa + ((dst >> 24) * isa / 255);
                        let r = (((src >> 16) & 255) + ((dst >> 16) & 255) * isa / 255).min(255);
                        let g = (((src >> 8) & 255) + ((dst >> 8) & 255) * isa / 255).min(255);
                        let b = ((src & 255) + (dst & 255) * isa / 255).min(255);
                        px[idx] = (a << 24) | (r << 16) | (g << 8) | b;
                    } else {
                        // Convert premultiplied src to straight alpha for tray icon
                        let r = (((src >> 16) & 255) * 255 / sa).min(255);
                        let g = (((src >> 8) & 255) * 255 / sa).min(255);
                        let b = ((src & 255) * 255 / sa).min(255);
                        px[idx] = (sa << 24) | (r << 16) | (g << 8) | b;
                    }
                }
            }
        }
    }
}

/// Converts network bytes/sec into a 0..100 percentage using a logarithmic scale
/// (10 KB/s -> ~20%, 1 MB/s -> ~60%, 100 MB/s -> 100%).
pub fn network_load_pct(bps: f64) -> f32 {
    if bps <= 100.0 {
        return 0.0;
    }
    let log_v = bps.log10(); // 2.0 at 100 B/s, 8.0 at 100 MB/s
    (((log_v - 2.0) / 6.0) * 100.0).clamp(0.0, 100.0) as f32
}

/// Blits a 16x16 sprite frame onto an ARGB pixel buffer at `(dx, dy)` scaled to `size x size`.
/// `fg` is `0xRRGGBB` for monochrome `#` pixels; accent chars (`A`, `B`, `C`) use vivid colors.
pub fn blit_sprite(
    px: &mut [u32],
    buf_w: i32,
    buf_h: i32,
    dx: i32,
    dy: i32,
    size: i32,
    frame: &[&str; 16],
    fg: u32,
    frame_idx: usize,
    straight_alpha: bool,
) {
    if size <= 0 || buf_w <= 0 || buf_h <= 0 {
        return;
    }
    for py in 0..size {
        let ty = dy + py;
        if ty < 0 || ty >= buf_h {
            continue;
        }
        let sy = (py * 16 / size).clamp(0, 15) as usize;
        let row = frame[sy].as_bytes();
        for px_x in 0..size {
            let tx = dx + px_x;
            if tx < 0 || tx >= buf_w {
                continue;
            }
            let sx = (px_x * 16 / size).clamp(0, 15) as usize;
            let ch = row.get(sx).copied().unwrap_or(b'.');
            let color = match ch {
                b'#' => fg,
                b'E' => {
                    // Eye / dark detail: invert relative to fg brightness
                    let luma = ((fg >> 16) & 0xFF) + ((fg >> 8) & 0xFF) + (fg & 0xFF);
                    if luma > 384 { 0x1E1E1E } else { 0xF5F5F5 }
                }
                b'A' => parrot_accent(frame_idx),
                b'B' => 0xFF9E3D, // warm orange (beak / flame)
                b'C' => 0xFF4D4D, // red accent
                b'S' => 0x70D6FF, // cyan / steam
                _ => continue,
            };
            let idx = (ty * buf_w + tx) as usize;
            let _ = straight_alpha; // opaque pixel: straight == premultiplied (alpha = 255)
            px[idx] = 0xFF000000 | (color & 0xFFFFFF);
        }
    }
}

fn parrot_accent(frame_idx: usize) -> u32 {
    const PARTY: [u32; 4] = [0xFF5964, 0xFFCA3A, 0x8AC926, 0x1982C4];
    PARTY[frame_idx % PARTY.len()]
}

// 5-frame running cat silhouette (16x16), inspired by RunCat.
const CAT_FRAMES: [[&str; 16]; 5] = [
    [
        "................",
        "................",
        "..........#.#...",
        ".........#####..",
        ".........###E#..",
        "..##....######..",
        "....#..######...",
        "....#########...",
        ".....#######....",
        ".....##...##....",
        "....##.....##...",
        "...##.......##..",
        "................",
        "................",
        "................",
        "................",
    ],
    [
        "................",
        "................",
        "..........#.#...",
        ".........#####..",
        ".........###E#..",
        ".###....######..",
        "....#########...",
        ".....########...",
        ".....#######....",
        "......##..##....",
        ".....##....##...",
        ".....#......#...",
        "................",
        "................",
        "................",
        "................",
    ],
    [
        "................",
        "................",
        "..........#.#...",
        ".........#####..",
        ".........###E#..",
        "........######..",
        ".####..######...",
        "....#########...",
        ".....#######....",
        "......#####.....",
        ".......#..#.....",
        "......#....#....",
        "................",
        "................",
        "................",
        "................",
    ],
    [
        "................",
        "................",
        "..........#.#...",
        ".........#####..",
        ".........###E#..",
        "........######..",
        "..###..######...",
        "....#########...",
        ".....#######....",
        ".....###.###....",
        "....##.....##...",
        "....#.......#...",
        "................",
        "................",
        "................",
        "................",
    ],
    [
        "................",
        "................",
        "..........#.#...",
        ".........#####..",
        ".........###E#..",
        "...#....######..",
        "...##########...",
        ".....########...",
        ".....#######....",
        "....###...##....",
        "...##......##...",
        "...#........#...",
        "................",
        "................",
        "................",
        "................",
    ],
];

// 4-frame Party Parrot (16x16).
const PARROT_FRAMES: [[&str; 16]; 4] = [
    [
        "................",
        "......AAAA......",
        "....AAAAAAAA....",
        "...AAAAAEAAAB...",
        "...AAAAAAAAABB..",
        "....AAAAAAAAB...",
        "...AAAAAAAA.....",
        "..AAAAAAAAA.....",
        "..AAAAAAAAAA....",
        "..AAA.AAAAAA....",
        "...AA.AAAAA.....",
        "......AAAA......",
        "......B..B......",
        "................",
        "................",
        "................",
    ],
    [
        "................",
        ".....AAAA.......",
        "...AAAAAAAA.....",
        "..AAAAAEAAAB....",
        "..AAAAAAAAABB...",
        "...AAAAAAAAB....",
        "...AAAAAAAA.....",
        "...AAAAAAAAA....",
        "...AAAAAAAAAA...",
        "....AAAAAAAAA...",
        ".....AAAAAA.....",
        "......AAAA......",
        "......B..B......",
        "................",
        "................",
        "................",
    ],
    [
        "................",
        ".......AAAA.....",
        ".....AAAAAAAA...",
        "....AAAAAEAAAB..",
        "....AAAAAAAAABB.",
        ".....AAAAAAAAB..",
        "....AAAAAAAA....",
        "...AAAAAAAAA....",
        "...AAAAAAAAAA...",
        "...AAA.AAAAAA...",
        "....AA.AAAAA....",
        "......AAAA......",
        "......B..B......",
        "................",
        "................",
        "................",
    ],
    [
        "................",
        "......AAAA......",
        "....AAAAAAAA....",
        "...AAAAAEAAAB...",
        "...AAAAAAAAABB..",
        "....AAAAAAAAB...",
        "....AAAAAAAA....",
        "....AAAAAAAAA...",
        "...AAAAAAAAAA...",
        "...AAAAAAAAA....",
        "....AAAAAAA.....",
        "......AAAA......",
        "......B..B......",
        "................",
        "................",
        "................",
    ],
];

// 5-frame galloping horse (16x16).
const HORSE_FRAMES: [[&str; 16]; 5] = [
    [
        "................",
        "...........###..",
        "..........###E#.",
        ".........######.",
        "....###.#####...",
        "..###########...",
        ".#..########....",
        "....#######.....",
        "....##...##.....",
        "...##.....##....",
        "..##.......##...",
        "................",
        "................",
        "................",
        "................",
        "................",
    ],
    [
        "................",
        "...........###..",
        "..........###E#.",
        ".........######.",
        "...##########...",
        ".#..#########...",
        "....########....",
        ".....######.....",
        ".....##..##.....",
        "....##....##....",
        "....#......#....",
        "................",
        "................",
        "................",
        "................",
        "................",
    ],
    [
        "................",
        "...........###..",
        "..........###E#.",
        ".........######.",
        "....#########...",
        "..###########...",
        ".#..########....",
        ".....######.....",
        "......####......",
        "......#..#......",
        ".....#....#.....",
        "................",
        "................",
        "................",
        "................",
        "................",
    ],
    [
        "................",
        "...........###..",
        "..........###E#.",
        ".........######.",
        "....#########...",
        "..#..########...",
        ".....#######....",
        ".....######.....",
        "....###..###....",
        "...##......##...",
        "................",
        "................",
        "................",
        "................",
        "................",
        "................",
    ],
    [
        "................",
        "...........###..",
        "..........###E#.",
        ".........######.",
        "...##########...",
        "..#..########...",
        ".....#######....",
        ".....######.....",
        "....##...##.....",
        "...##.....##....",
        "..........##....",
        "................",
        "................",
        "................",
        "................",
        "................",
    ],
];

// 4-frame rocket with animated exhaust (16x16).
const ROCKET_FRAMES: [[&str; 16]; 4] = [
    [
        ".......##.......",
        "......####......",
        "......####......",
        ".....######.....",
        ".....##SS##.....",
        ".....##SS##.....",
        ".....######.....",
        "....########....",
        "...##.####.##...",
        "...#..####..#...",
        "......CCCC......",
        "......BBBB......",
        ".......BB.......",
        "................",
        "................",
        "................",
    ],
    [
        ".......##.......",
        "......####......",
        "......####......",
        ".....######.....",
        ".....##SS##.....",
        ".....##SS##.....",
        ".....######.....",
        "....########....",
        "...##.####.##...",
        "...#..####..#...",
        "......CCCC......",
        ".....BBBBBB.....",
        "......B..B......",
        ".......BB.......",
        "................",
        "................",
    ],
    [
        ".......##.......",
        "......####......",
        "......####......",
        ".....######.....",
        ".....##SS##.....",
        ".....##SS##.....",
        ".....######.....",
        "....########....",
        "...##.####.##...",
        "...#..####..#...",
        "......CCCC......",
        "......BBBB......",
        ".....BB..BB.....",
        ".......CC.......",
        "................",
        "................",
    ],
    [
        ".......##.......",
        "......####......",
        "......####......",
        ".....######.....",
        ".....##SS##.....",
        ".....##SS##.....",
        ".....######.....",
        "....########....",
        "...##.####.##...",
        "...#..####..#...",
        "......CCCC......",
        ".....BBBBBB.....",
        ".......BB.......",
        "................",
        "................",
        "................",
    ],
];

// 4-frame steaming coffee cup (16x16).
const COFFEE_FRAMES: [[&str; 16]; 4] = [
    [
        "....S.....S.....",
        ".....S.....S....",
        "....S.....S.....",
        "................",
        "..##########....",
        "..##########.##.",
        "..##########..#.",
        "..##########.##.",
        "..##########....",
        "...########.....",
        "....######......",
        ".############...",
        "................",
        "................",
        "................",
        "................",
    ],
    [
        ".....S.....S....",
        "....S.....S.....",
        ".....S.....S....",
        "................",
        "..##########....",
        "..##########.##.",
        "..##########..#.",
        "..##########.##.",
        "..##########....",
        "...########.....",
        "....######......",
        ".############...",
        "................",
        "................",
        "................",
        "................",
    ],
    [
        "......S.....S...",
        ".....S.....S....",
        "....S.....S.....",
        "................",
        "..##########....",
        "..##########.##.",
        "..##########..#.",
        "..##########.##.",
        "..##########....",
        "...########.....",
        "....######......",
        ".############...",
        "................",
        "................",
        "................",
        "................",
    ],
    [
        ".....S.....S....",
        "......S.....S...",
        ".....S.....S....",
        "................",
        "..##########....",
        "..##########.##.",
        "..##########..#.",
        "..##########.##.",
        "..##########....",
        "...########.....",
        "....######......",
        ".############...",
        "................",
        "................",
        "................",
        "................",
    ],
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interval_scales_inversely_with_load() {
        let idle = frame_interval_ms(0.0);
        let mid = frame_interval_ms(50.0);
        let full = frame_interval_ms(100.0);
        assert_eq!(idle, 200);
        assert!(mid < idle && mid > full);
        assert_eq!(full, 25);
        assert_eq!(frame_interval_ms_capped(100.0, 10), 100);
        assert_eq!(frame_interval_ms_capped(100.0, 20), 50);
    }

    #[test]
    fn custom_runners_load_from_json() {
        let dir = std::env::temp_dir().join(format!("tb-runners-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        ensure_runners_dir(&dir);
        std::fs::write(
            dir.join("profiles.json"),
            "[{\"name\":\"Box\",\"frames\":[[\"####\",\"####\",\"####\",\"####\"]]}]",
        )
        .unwrap();
        let loaded = load_custom_runners(&dir);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "Box");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn network_load_is_bounded() {
        assert_eq!(network_load_pct(0.0), 0.0);
        assert!(network_load_pct(1_000_000.0) > 50.0);
        assert_eq!(network_load_pct(1_000_000_000.0), 100.0);
    }

    #[test]
    fn all_frames_have_16_columns() {
        for r in Runner::ALL {
            for i in 0..r.frame_count() {
                for row in r.frame(i) {
                    assert_eq!(row.len(), 16, "runner {:?} frame {} bad row len", r, i);
                }
            }
        }
    }
}
