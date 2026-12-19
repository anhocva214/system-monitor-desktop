//! Vẽ chữ bằng font hệ thống (Segoe UI) qua GDI → mặt nạ độ phủ 0–255. Chỉ Windows.
//! Dùng khử răng cưa xám (ANTIALIASED_QUALITY), không dùng ClearType vì ClearType tạo viền màu
//! không hợp với icon có nền trong suốt.

use std::ffi::c_void;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, RECT, SIZE};
use windows::Win32::Graphics::Gdi::*;

const MIN_FONT_PX: i32 = 6;

unsafe fn make_font(px: i32, weight: i32, face: &[u16]) -> HFONT {
    unsafe {
        CreateFontW(
            -px,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_TT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            PCWSTR(face.as_ptr()),
        )
    }
}

/// Mặt nạ `size`×`size` (1 byte/điểm ảnh): chữ căn giữa trong `area` = (x, y, rộng, cao).
/// Cỡ chữ bắt đầu từ `max_font_px` và tự giảm tới khi vừa chiều rộng `area`.
pub fn text_mask(text: &str, size: u32, area: (i32, i32, i32, i32), max_font_px: i32) -> Vec<u8> {
    text_mask_rect(text, size as i32, size as i32, area, max_font_px, FW_SEMIBOLD.0 as i32)
}

/// Như `text_mask` nhưng cho ảnh `w`×`h` bất kỳ và độ đậm chữ tùy chọn (400 thường, 600 nửa đậm, 700 đậm).
pub fn text_mask_rect(text: &str, w: i32, h: i32, area: (i32, i32, i32, i32), max_font_px: i32, weight: i32) -> Vec<u8> {
    let n = (w.max(0) * h.max(0)) as usize;
    let mut mask = vec![0u8; n];
    if text.is_empty() || n == 0 {
        return mask;
    }
    let wide: Vec<u16> = text.encode_utf16().collect();
    let face: Vec<u16> = "Segoe UI\0".encode_utf16().collect();

    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return mask;
        }
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h; // top-down
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB.0;
        let mut bits: *mut c_void = std::ptr::null_mut();
        let Ok(bmp) = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(dc);
            return mask;
        };
        let old_bmp = SelectObject(dc, bmp.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0x00FF_FFFF));

        let mut font_px = max_font_px.max(MIN_FONT_PX);
        let mut font = make_font(font_px, weight, &face);
        let orig_font = SelectObject(dc, font.into());
        loop {
            let mut ext = SIZE::default();
            let _ = GetTextExtentPoint32W(dc, &wide, &mut ext);
            if ext.cx <= area.2 || font_px <= MIN_FONT_PX {
                break;
            }
            font_px -= 1;
            let next = make_font(font_px, weight, &face);
            SelectObject(dc, next.into());
            let _ = DeleteObject(font.into());
            font = next;
        }

        let mut rc = RECT { left: area.0, top: area.1, right: area.0 + area.2, bottom: area.1 + area.3 };
        let mut buf = wide.clone();
        DrawTextW(dc, &mut buf, &mut rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        let _ = GdiFlush();

        if !bits.is_null() {
            // Chữ trắng trên nền đen, khử răng cưa xám → R = G = B = độ phủ.
            let px = std::slice::from_raw_parts(bits as *const u8, n * 4);
            for (i, m) in mask.iter_mut().enumerate() {
                *m = px[i * 4 + 1];
            }
        }

        SelectObject(dc, orig_font);
        let _ = DeleteObject(font.into());
        SelectObject(dc, old_bmp);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(dc);
    }
    mask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_some_coverage_inside_area() {
        let size = 30;
        let m = text_mask("38", size, (1, 0, 28, 24), 18);
        let covered = m.iter().filter(|&&v| v > 128).count();
        assert!(covered > 20, "chữ phải có nét, được {covered} điểm");
        // Hàng cuối nằm ngoài vùng chữ → không có nét.
        assert!(m[(size * (size - 1)) as usize..].iter().all(|&v| v == 0));
    }

    #[test]
    fn rect_mask_stays_inside_area() {
        let (w, h) = (80, 40);
        let m = text_mask_rect("CPU", w, h, (10, 5, 60, 14), 12, 600);
        assert_eq!(m.len(), (w * h) as usize);
        assert!(m.iter().filter(|&&v| v > 128).count() > 10);
        for (i, &v) in m.iter().enumerate() {
            let (x, y) = (i as i32 % w, i as i32 / w);
            if v > 0 {
                assert!((8..72).contains(&x) && (3..21).contains(&y), "nét chữ ngoài vùng tại ({x},{y})");
            }
        }
    }

    #[test]
    fn empty_text_is_blank() {
        assert!(text_mask("", 20, (0, 0, 20, 20), 12).iter().all(|&v| v == 0));
    }
}
