use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EndPaint, GetDC, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, DIB_RGB_COLORS, SRCCOPY, PAINTSTRUCT,
};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

pub unsafe fn present_layered(hwnd: HWND, x: i32, y: i32, rgba_premul: &[u8], w: u32, h: u32) {
    if w == 0 || h == 0 || rgba_premul.len() < (w as usize) * (h as usize) * 4 {
        return;
    }
    let screen = GetDC(None);
    if screen.is_invalid() {
        return;
    }
    let mem = CreateCompatibleDC(Some(screen));
    if mem.is_invalid() {
        ReleaseDC(None, screen);
        return;
    }
    let info = dib_info(w, h);
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let Ok(bmp) = CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        return;
    };
    if bits.is_null() {
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        return;
    }
    swizzle(rgba_premul, std::slice::from_raw_parts_mut(bits as *mut u8, rgba_premul.len()));
    let old = SelectObject(mem, bmp.into());
    let dst = POINT { x, y };
    let size = SIZE { cx: w as i32, cy: h as i32 };
    let src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let _ = UpdateLayeredWindow(hwnd, Some(screen), Some(&dst), Some(&size), Some(mem), Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA);
    SelectObject(mem, old);
    let _ = DeleteObject(bmp.into());
    let _ = DeleteDC(mem);
    ReleaseDC(None, screen);
}

pub unsafe fn paint_pixmap(hwnd: HWND, rgba_premul: &[u8], w: u32, h: u32) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    if hdc.is_invalid() || w == 0 || h == 0 || rgba_premul.len() < (w as usize) * (h as usize) * 4 {
        let _ = EndPaint(hwnd, &ps);
        return;
    }
    let mem = CreateCompatibleDC(Some(hdc));
    if mem.is_invalid() {
        let _ = EndPaint(hwnd, &ps);
        return;
    }
    let info = dib_info(w, h);
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    if let Ok(bmp) = CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
        if !bits.is_null() {
            swizzle(rgba_premul, std::slice::from_raw_parts_mut(bits as *mut u8, (w as usize) * (h as usize) * 4));
            let old = SelectObject(mem, bmp.into());
            let _ = BitBlt(hdc, 0, 0, w as i32, h as i32, Some(mem), 0, 0, SRCCOPY);
            SelectObject(mem, old);
        }
        let _ = DeleteObject(bmp.into());
    }
    let _ = DeleteDC(mem);
    let _ = EndPaint(hwnd, &ps);
}

fn dib_info(w: u32, h: u32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: 0,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn swizzle(src: &[u8], dst: &mut [u8]) {
    let n = src.len().min(dst.len()) / 4;
    for i in 0..n {
        let o = i * 4;
        dst[o] = src[o + 2];
        dst[o + 1] = src[o + 1];
        dst[o + 2] = src[o];
        dst[o + 3] = src[o + 3];
    }
}
