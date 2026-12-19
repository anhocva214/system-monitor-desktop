//! Vẽ icon số liệu (dùng cho cả khay hệ thống và nút trên taskbar):
//! ô bo góc khử răng cưa, nền chuyển màu nhẹ, số màu trắng, thanh mức tải ở đáy.
//! Chữ: Windows dùng Segoe UI qua GDI; hệ điều hành khác dùng font điểm ảnh 3×5 dự phòng.

/// Màu nền (RGB) theo chỉ số.
pub const BLUE: [u8; 3] = [0x25, 0x63, 0xeb];
pub const PURPLE: [u8; 3] = [0x7c, 0x3a, 0xed];
pub const GREEN: [u8; 3] = [0x05, 0x96, 0x69];
const ORANGE: [u8; 3] = [0xea, 0x58, 0x0c];
const RED: [u8; 3] = [0xdc, 0x26, 0x26];

/// Màu nền theo mức tải: bình thường dùng màu riêng của chỉ số, ≥70% cam, ≥90% đỏ.
pub fn level_color(percent: f32, normal: [u8; 3]) -> [u8; 3] {
    if percent >= 90.0 {
        RED
    } else if percent >= 70.0 {
        ORANGE
    } else {
        normal
    }
}

/// Phần trăm → tối đa 2 chữ số (100% hiện "99"; số chính xác nằm ở tooltip / tiêu đề nút).
pub fn percent_text(percent: f32) -> String {
    format!("{}", percent.round().clamp(0.0, 99.0) as u32)
}

/// Tốc độ mạng (byte/giây) → tối đa 3 ký tự theo bit/giây hệ 1000: "0K", "85K", ".2M", "54M", ".2G", "1G".
pub fn rate_text(bytes_per_sec: f64) -> String {
    let bits = (bytes_per_sec * 8.0).max(0.0);
    for (i, unit) in ['K', 'M', 'G'].into_iter().enumerate() {
        let v = bits / 1000f64.powi(i as i32 + 1);
        if i > 0 && v < 0.95 {
            return format!(".{}{unit}", (v * 10.0).round() as u32);
        }
        if v < 99.5 {
            return format!("{}{unit}", v.round() as u32);
        }
    }
    "99G".into()
}

/// Độ dài thanh mạng theo thang log: 1 Kbps → 0, 1 Gbps → 1.
pub fn rate_fill(bytes_per_sec: f64) -> f32 {
    let bits = (bytes_per_sec * 8.0).max(1.0);
    ((bits.log10() - 3.0) / 6.0).clamp(0.0, 1.0) as f32
}

/// Cho tooltip: dung lượng theo hệ 1024, giống `formatBytes` ở giao diện.
pub fn format_gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1024f64.powi(3))
}

/// Cho tooltip: bit/giây hệ 1000, giống `formatBitRate` ở giao diện.
pub fn format_bit_rate(bytes_per_sec: f64) -> String {
    let mut v = (bytes_per_sec * 8.0).max(0.0);
    let units = ["bps", "Kbps", "Mbps", "Gbps"];
    let mut i = 0;
    while v >= 1000.0 && i < units.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    if i == 0 { format!("{v:.0} {}", units[i]) } else { format!("{v:.1} {}", units[i]) }
}

/// Một ô icon: chữ, màu nền, độ dài thanh mức (0–1).
pub struct Tile<'a> {
    pub text: &'a str,
    pub color: [u8; 3],
    pub fill: f32,
}

fn shade(c: [u8; 3], f: f32) -> [f32; 3] {
    c.map(|v| (v as f32 * f).min(255.0))
}

/// Độ phủ (0–1) của hình chữ nhật bo góc tại tâm điểm ảnh (x, y).
fn rounded_rect_coverage(x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let cx = x.clamp(r, w - r);
    let cy = y.clamp(r, h - r);
    let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
    (r - d + 0.5).clamp(0.0, 1.0)
}

fn blend(dst: &mut [f32; 3], src: [f32; 3], a: f32) {
    for i in 0..3 {
        dst[i] = dst[i] * (1.0 - a) + src[i] * a;
    }
}

/// Ảnh RGBA `size`×`size`.
pub fn render(tile: &Tile, size: u32) -> Vec<u8> {
    let s = size as usize;
    let sf = size as f32;
    let radius = (sf * 0.22).max(2.0);
    let margin = (sf / 8.0).round().max(1.0);
    let bar_h = (sf / 10.0).round().max(2.0);
    let bar_y = sf - margin - bar_h;
    let bar_x0 = margin;
    let bar_w = sf - 2.0 * margin;
    let fill_w = bar_w * tile.fill.clamp(0.0, 1.0);

    // Vùng chữ: phía trên thanh mức.
    let text_area = (1, 0, size as i32 - 2, bar_y as i32);
    let mask = text_mask(tile.text, size, text_area, (sf * 0.62).round() as i32);

    let top = shade(tile.color, 1.18);
    let bottom = shade(tile.color, 0.88);
    let mut px = vec![0u8; s * s * 4];
    for y in 0..s {
        let t = y as f32 / (sf - 1.0).max(1.0);
        let base = [0, 1, 2].map(|i| top[i] * (1.0 - t) + bottom[i] * t);
        for x in 0..s {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let a = rounded_rect_coverage(fx, fy, sf, sf, radius);
            if a <= 0.0 {
                continue;
            }
            let mut c = base;
            // Thanh mức: nền mờ + phần đã dùng sáng.
            if fy >= bar_y && fy < bar_y + bar_h && fx >= bar_x0 && fx < bar_x0 + bar_w {
                let on = fx < bar_x0 + fill_w;
                blend(&mut c, [255.0; 3], if on { 0.92 } else { 0.28 });
            }
            let m = mask[y * s + x] as f32 / 255.0;
            if m > 0.0 {
                blend(&mut c, [255.0; 3], m);
            }
            let i = (y * s + x) * 4;
            px[i] = c[0].round() as u8;
            px[i + 1] = c[1].round() as u8;
            px[i + 2] = c[2].round() as u8;
            px[i + 3] = (a * 255.0).round() as u8;
        }
    }
    px
}

#[cfg(windows)]
fn text_mask(text: &str, size: u32, area: (i32, i32, i32, i32), max_font_px: i32) -> Vec<u8> {
    crate::gdi_text::text_mask(text, size, area, max_font_px)
}

#[cfg(not(windows))]
fn text_mask(text: &str, size: u32, area: (i32, i32, i32, i32), _max_font_px: i32) -> Vec<u8> {
    pixel_font::text_mask(text, size, area)
}

/// Font điểm ảnh 3×5 dự phòng (chỉ chữ số, K/M/G và dấu chấm), phóng to theo số nguyên lần.
#[cfg_attr(windows, allow(dead_code))]
mod pixel_font {
    const GLYPH_H: usize = 5;

    fn glyph(c: char) -> Option<&'static [&'static str; GLYPH_H]> {
        Some(match c {
            '0' => &["XXX", "X.X", "X.X", "X.X", "XXX"],
            '1' => &[".X.", "XX.", ".X.", ".X.", "XXX"],
            '2' => &["XXX", "..X", "XXX", "X..", "XXX"],
            '3' => &["XXX", "..X", "XXX", "..X", "XXX"],
            '4' => &["X.X", "X.X", "XXX", "..X", "..X"],
            '5' => &["XXX", "X..", "XXX", "..X", "XXX"],
            '6' => &["XXX", "X..", "XXX", "X.X", "XXX"],
            '7' => &["XXX", "..X", "..X", "..X", "..X"],
            '8' => &["XXX", "X.X", "XXX", "X.X", "XXX"],
            '9' => &["XXX", "X.X", "XXX", "..X", "XXX"],
            'K' => &["X.X", "X.X", "XX.", "X.X", "X.X"],
            'M' => &["X.X", "XXX", "XXX", "X.X", "X.X"],
            'G' => &[".XX", "X..", "X.X", "X.X", ".XX"],
            '.' => &[".", ".", ".", ".", "X"],
            _ => return None,
        })
    }

    pub fn text_mask(text: &str, size: u32, area: (i32, i32, i32, i32)) -> Vec<u8> {
        let s = size as usize;
        let mut mask = vec![0u8; s * s];
        let glyphs: Vec<_> = text.chars().filter_map(glyph).collect();
        if glyphs.is_empty() {
            return mask;
        }
        let (ax, ay, aw, ah) = (area.0.max(0) as usize, area.1.max(0) as usize, area.2.max(1) as usize, area.3.max(1) as usize);
        let units: usize = glyphs.iter().map(|g| g[0].len()).sum();
        let gaps = glyphs.len() - 1;
        let k = (aw.saturating_sub(gaps) / units).min(ah / GLYPH_H).max(1);
        let mut x0 = ax + aw.saturating_sub(units * k + gaps) / 2;
        let y0 = ay + ah.saturating_sub(GLYPH_H * k) / 2;
        for g in glyphs {
            for (row, line) in g.iter().enumerate() {
                for (col, ch) in line.chars().enumerate() {
                    if ch != 'X' {
                        continue;
                    }
                    for dy in 0..k {
                        for dx in 0..k {
                            let (x, y) = (x0 + col * k + dx, y0 + row * k + dy);
                            if x < s && y < s {
                                mask[y * s + x] = 255;
                            }
                        }
                    }
                }
            }
            x0 += g[0].len() * k + 1;
        }
        mask
    }

    #[cfg(test)]
    #[test]
    fn pixel_font_draws_inside_bounds() {
        for size in [16, 20, 32] {
            let m = text_mask("85K", size, (1, 0, size as i32 - 2, size as i32 - 4));
            assert_eq!(m.len(), (size * size) as usize);
            assert!(m.contains(&255));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_text_fits_three_chars() {
        let mbps = |m: f64| m * 1_000_000.0 / 8.0;
        assert_eq!(rate_text(0.0), "0K");
        assert_eq!(rate_text(85_000.0 / 8.0), "85K");
        assert_eq!(rate_text(mbps(0.15)), ".2M");
        assert_eq!(rate_text(mbps(5.4)), "5M");
        assert_eq!(rate_text(mbps(53.5)), "54M");
        assert_eq!(rate_text(mbps(150.0)), ".2G");
        assert_eq!(rate_text(mbps(1_200.0)), "1G");
        for b in [0.0, 1.0, 12_437.5, 124_000.0, 1e7, 1e8, 1e9, 1e12, f64::NAN, f64::INFINITY] {
            assert!(rate_text(b).len() <= 3, "{b} → {}", rate_text(b));
        }
    }

    #[test]
    fn rate_fill_is_log_scaled() {
        assert_eq!(rate_fill(0.0), 0.0);
        assert!((rate_fill(1e9 / 8.0) - 1.0).abs() < 1e-6);
        assert!((rate_fill(1e6 / 8.0) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn tooltip_formats_match_frontend() {
        assert_eq!(format_bit_rate(0.0), "0 bps");
        assert_eq!(format_bit_rate(6_687_500.0), "53.5 Mbps");
        assert_eq!(format_gb(16_938_131_456), "15.8 GB");
    }

    #[test]
    fn percent_text_is_at_most_two_digits() {
        assert_eq!(percent_text(0.4), "0");
        assert_eq!(percent_text(37.6), "38");
        assert_eq!(percent_text(100.0), "99");
        assert_eq!(percent_text(-1.0), "0");
    }

    #[test]
    fn level_color_thresholds() {
        assert_eq!(level_color(69.9, BLUE), BLUE);
        assert_eq!(level_color(70.0, BLUE), ORANGE);
        assert_eq!(level_color(90.0, BLUE), RED);
    }

    #[test]
    fn render_has_transparent_corner_text_and_bar() {
        for size in [16, 20, 24, 30, 32, 48] {
            let tile = Tile { text: "85K", color: BLUE, fill: 0.5 };
            let px = render(&tile, size);
            assert_eq!(px.len(), (size * size * 4) as usize);
            assert_eq!(px[3], 0, "góc trên trái phải trong suốt ({size}px)");
            let bright = px.chunks(4).filter(|p| p[0] > 230 && p[1] > 230 && p[2] > 230 && p[3] == 255).count();
            assert!(bright > 0, "phải có chữ / thanh sáng ({size}px)");
        }
    }
}
