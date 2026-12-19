//! Vẽ "thanh số liệu" gắn trên taskbar Windows: 3 thẻ tối CPU / RAM / NET.
//! Mỗi thẻ: biểu đồ nhỏ ở trên (đường sóng, ô vuông hoặc mũi tên + đường), nhãn xám, số trắng to.
//! Kết quả là ảnh BGRA đã nhân alpha (premultiplied), đúng định dạng UpdateLayeredWindow cần.

use crate::gdi_text::text_mask_rect;

pub const SKY: [u8; 3] = [0x1e, 0x9b, 0xf0];
pub const AMBER: [u8; 3] = [0xfb, 0xbf, 0x24];
pub const TEAL: [u8; 3] = [0x2d, 0xd4, 0xbf];
const ORANGE: [u8; 3] = [0xf9, 0x73, 0x16];
const RED: [u8; 3] = [0xef, 0x44, 0x44];

const CARD_BG: [f32; 3] = [17.0, 17.0, 19.0];
const CARD_BORDER: [f32; 3] = [63.0, 63.0, 70.0];
const BLOCK_OFF: [f32; 3] = [46.0, 46.0, 50.0];
const LABEL: [f32; 3] = [156.0, 156.0, 162.0];
const CARD_ALPHA: f32 = 245.0;
const BLOCKS: usize = 7;
/// Số mẫu gần nhất vẽ trên đường sóng.
pub const HISTORY: usize = 24;

/// Màu nhấn theo mức tải: ≥70% cam, ≥90% đỏ.
pub fn level_accent(percent: f32, normal: [u8; 3]) -> [u8; 3] {
    if percent >= 90.0 {
        RED
    } else if percent >= 70.0 {
        ORANGE
    } else {
        normal
    }
}

pub enum Graph<'a> {
    /// Đường sóng của lịch sử (giá trị 0–1, mẫu mới nhất ở cuối).
    Wave(&'a [f32]),
    /// 7 ô vuông, sáng theo tỉ lệ 0–1.
    Blocks(f32),
    /// Mũi tên ↓↑ và đường của lịch sử (0–1).
    Arrows(&'a [f32]),
}

pub struct Card<'a> {
    pub label: &'a str,
    pub value: &'a str,
    pub accent: [u8; 3],
    pub graph: Graph<'a>,
}

/// Kích thước thẻ (px vật lý) theo DPI và chiều cao taskbar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub card_w: i32,
    pub card_h: i32,
    pub gap: i32,
}

impl Layout {
    pub fn for_taskbar(dpi: u32, taskbar_h: i32) -> Self {
        let s = dpi.max(96) as f32 / 96.0;
        let margin = (3.0 * s).round() as i32;
        let card_h = ((40.0 * s).round() as i32).min(taskbar_h - 2 * margin).max(20);
        Self { card_w: (card_h as f32 * 1.5).round() as i32, card_h, gap: (5.0 * s).round().max(2.0) as i32 }
    }

    pub fn width(&self) -> i32 {
        self.card_w * 3 + self.gap * 2
    }

    pub fn height(&self) -> i32 {
        self.card_h
    }

    /// Thẻ chứa điểm x (toạ độ trong thanh), hoặc None nếu rơi vào khe giữa hai thẻ.
    pub fn card_at(&self, x: i32) -> Option<usize> {
        let step = self.card_w + self.gap;
        let i = x.div_euclid(step);
        (x >= 0 && (0..3).contains(&i) && x - i * step < self.card_w).then_some(i as usize)
    }
}

fn rr_cov(x: f32, y: f32, x0: f32, y0: f32, w: f32, h: f32, r: f32) -> f32 {
    if w <= 0.0 || h <= 0.0 {
        return 0.0;
    }
    let r = r.min(w / 2.0).min(h / 2.0);
    let cx = x.clamp(x0 + r, x0 + w - r);
    let cy = y.clamp(y0 + r, y0 + h - r);
    let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
    (r - d + 0.5).clamp(0.0, 1.0)
}

type Pt = (f32, f32);
type Seg = (Pt, Pt);

fn seg_dist(p: Pt, a: Pt, b: Pt) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
}

/// Lớp độ phủ (0–1) cho toàn thanh.
struct Layer {
    w: i32,
    h: i32,
    v: Vec<f32>,
}

impl Layer {
    fn new(w: i32, h: i32) -> Self {
        Self { w, h, v: vec![0.0; (w * h) as usize] }
    }

    fn put(&mut self, x: i32, y: i32, c: f32) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            let k = (y * self.w + x) as usize;
            self.v[k] = self.v[k].max(c);
        }
    }

    /// Nét vẽ khử răng cưa qua các đoạn thẳng, độ dày 2·`half`.
    fn stroke(&mut self, segs: &[Seg], half: f32) {
        if segs.is_empty() {
            return;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (a, b) in segs {
            x0 = x0.min(a.0).min(b.0);
            y0 = y0.min(a.1).min(b.1);
            x1 = x1.max(a.0).max(b.0);
            y1 = y1.max(a.1).max(b.1);
        }
        let pad = half + 1.0;
        for y in (y0 - pad).floor() as i32..=(y1 + pad).ceil() as i32 {
            for x in (x0 - pad).floor() as i32..=(x1 + pad).ceil() as i32 {
                let p = (x as f32 + 0.5, y as f32 + 0.5);
                let d = segs.iter().map(|(a, b)| seg_dist(p, *a, *b)).fold(f32::MAX, f32::min);
                self.put(x, y, (half - d + 0.5).clamp(0.0, 1.0));
            }
        }
    }

    fn rounded_rect(&mut self, x0: f32, y0: f32, w: f32, h: f32, r: f32) {
        for y in y0.floor() as i32..=(y0 + h).ceil() as i32 {
            for x in x0.floor() as i32..=(x0 + w).ceil() as i32 {
                self.put(x, y, rr_cov(x as f32 + 0.5, y as f32 + 0.5, x0, y0, w, h, r));
            }
        }
    }

    fn mask(&mut self, m: &[u8]) {
        for (v, &c) in self.v.iter_mut().zip(m) {
            *v = v.max(c as f32 / 255.0);
        }
    }
}

/// Điểm của đường lịch sử trong khung (x0..x1, y0..y1). Tự co giãn theo khoảng giá trị
/// (khoảng tối thiểu 0.2 để dao động nhỏ không bị phóng thành sóng lớn).
fn history_points(values: &[f32], x0: f32, x1: f32, y0: f32, y1: f32) -> Vec<Pt> {
    let vals: Vec<f32> = values.iter().rev().take(HISTORY).rev().map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }).collect();
    if vals.len() < 2 {
        return Vec::new();
    }
    let lo = vals.iter().copied().fold(f32::MAX, f32::min);
    let hi = vals.iter().copied().fold(f32::MIN, f32::max).max(lo + 0.2);
    let step = (x1 - x0) / (HISTORY - 1) as f32;
    let start = x1 - step * (vals.len() - 1) as f32; // mẫu mới nhất luôn ở mép phải
    vals.iter().enumerate().map(|(i, v)| (start + step * i as f32, y1 - (v - lo) / (hi - lo) * (y1 - y0))).collect()
}

fn polyline(points: &[Pt]) -> Vec<Seg> {
    points.windows(2).map(|p| (p[0], p[1])).collect()
}

/// Ảnh BGRA premultiplied, `layout.width()`×`layout.height()`, hàng trên cùng trước.
pub fn render(layout: &Layout, cards: &[Card; 3]) -> Vec<u8> {
    let (w, h) = (layout.width(), layout.height());
    let (cw, ch) = (layout.card_w as f32, layout.card_h as f32);
    let mut out = vec![0u8; (w * h * 4) as usize];

    for (i, card) in cards.iter().enumerate() {
        let x0 = i as i32 * (layout.card_w + layout.gap);
        let fx0 = x0 as f32;
        let pad = (cw * 0.14).round();
        let (gx0, gx1) = (fx0 + pad, fx0 + cw - pad);
        let (gy0, gy1) = ((ch * 0.12).round(), (ch * 0.31).round());
        let half = (ch * 0.035).max(0.8);

        let mut accent = Layer::new(w, h);
        let mut dim = Layer::new(w, h);
        match card.graph {
            Graph::Wave(values) => accent.stroke(&polyline(&history_points(values, gx0, gx1, gy0 + half, gy1 - half)), half),
            Graph::Blocks(fill) => {
                let gap = (cw * 0.025).round().max(1.0);
                let bw = ((gx1 - gx0) - gap * (BLOCKS - 1) as f32) / BLOCKS as f32;
                let lit = (fill.clamp(0.0, 1.0) * BLOCKS as f32).round() as usize;
                for b in 0..BLOCKS {
                    let layer = if b < lit { &mut accent } else { &mut dim };
                    layer.rounded_rect(gx0 + b as f32 * (bw + gap), gy0, bw, gy1 - gy0, (bw * 0.18).max(1.0));
                }
            }
            Graph::Arrows(values) => {
                // Mũi tên mảnh hơn đường sóng để đầu mũi tên không dính thành cục ở cỡ nhỏ.
                let thin = (half * 0.8).max(0.7);
                let (top, bot) = (gy0 + thin, gy1 - thin);
                let head = (bot - top) * 0.38;
                let wing = head * 0.85;
                let xd = gx0 + wing + thin;
                let xu = xd + wing * 2.0 + (head * 1.1).max(2.0);
                accent.stroke(&[((xd, top), (xd, bot)), ((xd - wing, bot - head), (xd, bot)), ((xd + wing, bot - head), (xd, bot))], thin);
                accent.stroke(&[((xu, top), (xu, bot)), ((xu - wing, top + head), (xu, top)), ((xu + wing, top + head), (xu, top))], thin);
                let lx0 = xu + wing + (head * 2.0).max(3.0);
                accent.stroke(&polyline(&history_points(values, lx0, gx1, gy0 + half, gy1 - half)), half);
            }
        }

        let mut label = Layer::new(w, h);
        let label_area = (x0, (ch * 0.34).round() as i32, layout.card_w, (ch * 0.2).round() as i32);
        label.mask(&text_mask_rect(card.label, w, h, label_area, (ch * 0.2).round() as i32, 600));
        let mut value = Layer::new(w, h);
        let value_top = (ch * 0.53).round() as i32;
        let value_area = (x0 + 1, value_top, layout.card_w - 2, layout.card_h - value_top - (ch * 0.04).round() as i32);
        value.mask(&text_mask_rect(card.value, w, h, value_area, (ch * 0.46).round() as i32, 700));

        let accent_rgb = card.accent.map(|v| v as f32);
        let radius = ch * 0.2;
        for y in 0..h {
            for x in x0..x0 + layout.card_w {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let outer = rr_cov(px, py, fx0, 0.0, cw, ch, radius);
                if outer <= 0.0 {
                    continue;
                }
                let inner = rr_cov(px, py, fx0 + 1.0, 1.0, cw - 2.0, ch - 2.0, radius - 1.0);
                let mut c = CARD_BG;
                let k = (y * w + x) as usize;
                for (layer, color) in [
                    (((outer - inner) / outer).clamp(0.0, 1.0), CARD_BORDER),
                    (dim.v[k], BLOCK_OFF),
                    (accent.v[k], accent_rgb),
                    (label.v[k], LABEL),
                    (value.v[k], [255.0; 3]),
                ] {
                    for j in 0..3 {
                        c[j] = c[j] * (1.0 - layer) + color[j] * layer;
                    }
                }
                let a = outer * CARD_ALPHA;
                let f = a / 255.0;
                out[k * 4] = (c[2] * f).round() as u8;
                out[k * 4 + 1] = (c[1] * f).round() as u8;
                out[k * 4 + 2] = (c[0] * f).round() as u8;
                out[k * 4 + 3] = a.round() as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_cards<'a>(hist: &'a [f32]) -> [Card<'a>; 3] {
        [
            Card { label: "CPU", value: "17", accent: SKY, graph: Graph::Wave(hist) },
            Card { label: "RAM", value: "74", accent: AMBER, graph: Graph::Blocks(0.74) },
            Card { label: "NET", value: "61K", accent: TEAL, graph: Graph::Arrows(hist) },
        ]
    }

    fn px(img: &[u8], w: i32, x: i32, y: i32) -> [u8; 4] {
        let k = ((y * w + x) * 4) as usize;
        [img[k], img[k + 1], img[k + 2], img[k + 3]]
    }

    #[test]
    fn layout_fits_taskbar_at_common_dpis() {
        for (dpi, tb_h) in [(96, 48), (120, 60), (144, 72), (192, 96), (120, 40)] {
            let l = Layout::for_taskbar(dpi, tb_h);
            assert!(l.height() <= tb_h - 2, "{dpi} dpi: thẻ cao {} > taskbar {tb_h}", l.height());
            assert!(l.card_w > l.card_h && l.gap >= 2);
        }
        assert_eq!(Layout::for_taskbar(120, 60), Layout { card_w: 75, card_h: 50, gap: 6 });
    }

    #[test]
    fn card_at_maps_clicks_and_ignores_gaps() {
        let l = Layout { card_w: 75, card_h: 50, gap: 6 };
        assert_eq!(l.card_at(0), Some(0));
        assert_eq!(l.card_at(74), Some(0));
        assert_eq!(l.card_at(77), None);
        assert_eq!(l.card_at(81), Some(1));
        assert_eq!(l.card_at(l.width() - 1), Some(2));
        assert_eq!(l.card_at(l.width()), None);
        assert_eq!(l.card_at(-1), None);
    }

    #[test]
    fn renders_cards_with_graph_label_and_value() {
        let hist: Vec<f32> = (0..30).map(|i| ((i as f32) * 0.5).sin() * 0.3 + 0.4).collect();
        let l = Layout::for_taskbar(120, 60);
        let img = render(&l, &sample_cards(&hist));
        assert_eq!(img.len(), (l.width() * l.height() * 4) as usize);
        assert_eq!(px(&img, l.width(), 0, 0)[3], 0, "góc bo phải trong suốt");
        assert_eq!(px(&img, l.width(), l.card_w + 2, l.height() / 2)[3], 0, "khe giữa hai thẻ trong suốt");
        for i in 0..3 {
            let x0 = i * (l.card_w + l.gap);
            let region = |y0: i32, y1: i32, pred: &dyn Fn([u8; 4]) -> bool| {
                (y0..y1).flat_map(|y| (x0..x0 + l.card_w).map(move |x| (x, y))).filter(|&(x, y)| pred(px(&img, l.width(), x, y))).count()
            };
            let white = region(l.height() / 2, l.height(), &|p| p[0] > 230 && p[1] > 230 && p[2] > 230);
            assert!(white > 20, "thẻ {i}: số phải có nét trắng ({white})");
            let accent = cards_accent(i);
            let colored = region(0, (l.height() as f32 * 0.4) as i32, &|p| (p[2] as i32 - accent[0] as i32).abs() < 40 && (p[0] as i32 - accent[2] as i32).abs() < 40 && p[3] > 200);
            assert!(colored > 5, "thẻ {i}: biểu đồ phải có màu nhấn ({colored})");
        }
    }

    fn cards_accent(i: i32) -> [u8; 3] {
        [SKY, AMBER, TEAL][i as usize]
    }

    #[test]
    fn blocks_light_up_in_proportion() {
        let l = Layout::for_taskbar(120, 60);
        let lit = |fill: f32| {
            let cards = [
                Card { label: "", value: "", accent: SKY, graph: Graph::Wave(&[]) },
                Card { label: "", value: "", accent: AMBER, graph: Graph::Blocks(fill) },
                Card { label: "", value: "", accent: TEAL, graph: Graph::Arrows(&[]) },
            ];
            let img = render(&l, &cards);
            (0..l.height()).flat_map(|y| (0..l.width()).map(move |x| (x, y))).filter(|&(x, y)| px(&img, l.width(), x, y)[2] > 200).count()
        };
        assert_eq!(lit(0.0), 0);
        assert!(lit(0.5) > 0 && lit(0.5) < lit(1.0));
    }

    #[test]
    fn survives_empty_short_and_invalid_history() {
        let l = Layout::for_taskbar(96, 48);
        for hist in [vec![], vec![0.5], vec![f32::NAN, f32::INFINITY, -3.0, 9.0], vec![0.3; 100]] {
            let img = render(&l, &sample_cards(&hist));
            assert_eq!(img.len(), (l.width() * l.height() * 4) as usize);
        }
    }

    #[test]
    fn level_accent_thresholds() {
        assert_eq!(level_accent(69.9, SKY), SKY);
        assert_eq!(level_accent(70.0, SKY), ORANGE);
        assert_eq!(level_accent(90.0, AMBER), RED);
    }
}
