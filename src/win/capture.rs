use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT, TRUE};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    BitBlt, ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, EnumDisplayMonitors, GetDC, GetDIBits, GetMonitorInfoW, MonitorFromPoint, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTONULL, DIB_RGB_COLORS, SRCCOPY,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetClientRect, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
};

/// PW_CLIENTONLY | PW_RENDERFULLCONTENT — client pixels even when the window is covered.
const PRINT_CLIENT_FULL: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(3);

pub struct Frame {
    pub rgb: Vec<u8>,
    pub w: u32,
    pub h: u32,
    pub origin_x: i32,
    pub origin_y: i32,
    pub dark: bool,
    pub hwnd: isize,
}

#[derive(Clone, Debug)]
pub struct MonitorInfo {
    pub index: u32,
    pub primary: bool,
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl MonitorInfo {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    pub fn work(&self) -> (i32, i32, i32, i32) {
        (self.left, self.top, self.right, self.bottom)
    }
}

/// Displays in Windows enumeration order (0 = first).
pub fn list_monitors() -> Vec<MonitorInfo> {
    let mut out = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_monitors),
            LPARAM(&mut out as *mut _ as isize),
        );
    }
    out
}

unsafe extern "system" fn enum_monitors(
    monitor: HMONITOR,
    _hdc: HDC,
    _rc: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let out = &mut *(lparam.0 as *mut Vec<MonitorInfo>);
    let mut info = MONITORINFOEXW {
        monitorInfo: MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFOEXW>() as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    if GetMonitorInfoW(monitor, &mut info as *mut _ as *mut MONITORINFO).as_bool() {
        let rc = info.monitorInfo.rcMonitor;
        let primary = (info.monitorInfo.dwFlags & 1) != 0; // MONITORINFOF_PRIMARY
        out.push(MonitorInfo {
            index: out.len() as u32,
            primary,
            left: rc.left,
            top: rc.top,
            right: rc.right,
            bottom: rc.bottom,
        });
    }
    TRUE
}

pub fn grab_game(prefer_monitor: i32) -> Result<Frame, String> {
    let hwnd = find_game(prefer_monitor).ok_or_else(|| "окно STALCRAFT не найдено".to_string())?;
    grab_hwnd(hwnd, true)
}

/// Other candidate windows (a trade screenshot behind the game). PrintWindow only:
/// a screen blit would copy whatever covers it, i.e. the game itself.
pub fn grab_alts(skip: isize, prefer_monitor: i32) -> Vec<Frame> {
    let mut all: Vec<(HWND, i64)> = Vec::new();
    let mut bag = EnumBag {
        prefer: prefer_monitor,
        best: None,
        all: Some(&mut all),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut bag as *mut _ as isize));
    }
    all.sort_by(|a, b| b.1.cmp(&a.1));
    all.into_iter()
        .filter(|(h, _)| hwnd_bits(*h) != skip)
        .filter_map(|(h, _)| grab_hwnd(h, false).ok())
        .collect()
}

struct EnumBag<'a> {
    prefer: i32,
    best: Option<(HWND, i64)>,
    all: Option<&'a mut Vec<(HWND, i64)>>,
}

fn grab_hwnd(hwnd: HWND, allow_blit: bool) -> Result<Frame, String> {
    let (origin_x, origin_y, w, h) = client_box(hwnd).ok_or_else(|| "не вижу клиентскую область игры".to_string())?;
    if !(200..=8000).contains(&w) || !(200..=8000).contains(&h) {
        return Err("странное разрешение окна игры".into());
    }
    let bgra = capture(hwnd, w, h, allow_blit)?;
    let dark = mean_luma(&bgra) < 8.0;
    Ok(Frame {
        rgb: bgra_to_rgb(&bgra),
        w,
        h,
        origin_x,
        origin_y,
        dark,
        hwnd: hwnd_bits(hwnd),
    })
}

pub fn find_game(prefer_monitor: i32) -> Option<HWND> {
    let mut bag = EnumBag {
        prefer: prefer_monitor,
        best: None,
        all: None,
    };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut bag as *mut _ as isize));
    }
    bag.best.map(|(hwnd, _)| hwnd)
}

fn score_candidate(hwnd: HWND, prefer_monitor: i32) -> Option<i64> {
    if !(unsafe { IsWindowVisible(hwnd).as_bool() }
        && !unsafe { IsIconic(hwnd).as_bool() }
        && !cloaked(hwnd)
        && !our_window(hwnd))
    {
        return None;
    }
    let title = window_title(hwnd);
    let title_ok = title.as_deref().is_some_and(title_matches);
    let process_ok = process_matches(hwnd);
    let shot_ok = title.as_deref().is_some_and(screenshot_training);
    if !(title_ok || process_ok || shot_ok) {
        return None;
    }
    let (ox, oy, w, h) = client_box(hwnd)?;
    if shot_ok && !title_ok && !process_ok && (w < 900 || h < 700) {
        return None;
    }
    let area = w as i64 * h as i64;
    // Live game wins over a Photos screenshot used for training.
    let mut score = area
        + if title_ok {
            1_000_000_000
        } else if process_ok {
            500_000_000
        } else {
            100_000_000
        };
    if prefer_monitor >= 0 {
        let monitors = list_monitors();
        if let Some(mon) = monitors.get(prefer_monitor as usize) {
            let cx = ox + w as i32 / 2;
            let cy = oy + h as i32 / 2;
            if mon.contains(cx, cy) {
                score += 2_000_000_000;
            } else {
                // Soft penalty: still usable if nothing sits on the chosen display.
                score -= 750_000_000;
            }
        }
    }
    Some(score)
}

/// True when a STALZONE/STALCRAFT process window exists but is minimized.
pub fn game_minimized() -> bool {
    let mut found = false;
    unsafe {
        let _ = EnumWindows(Some(enum_minimized), LPARAM(&mut found as *mut _ as isize));
    }
    found
}

unsafe extern "system" fn enum_minimized(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
    let found = &mut *(lparam.0 as *mut bool);
    if IsIconic(hwnd).as_bool() && !our_window(hwnd) {
        let title_ok = window_title(hwnd).as_deref().is_some_and(title_matches);
        let process_ok = process_matches(hwnd);
        if title_ok || process_ok {
            *found = true;
        }
    }
    TRUE
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
    let bag = &mut *(lparam.0 as *mut EnumBag<'_>);
    if let Some(score) = score_candidate(hwnd, bag.prefer) {
        if let Some(all) = bag.all.as_mut() {
            all.push((hwnd, score));
        }
        if score > bag.best.map(|(_, a)| a).unwrap_or(i64::MIN) {
            bag.best = Some((hwnd, score));
        }
    }
    TRUE
}

/// Work area of the preferred monitor, or None for auto.
pub fn preferred_monitor_work(prefer: i32) -> Option<(i32, i32, i32, i32)> {
    if prefer < 0 {
        return None;
    }
    let monitors = list_monitors();
    monitors.get(prefer as usize).map(|m| m.work())
}

/// Monitor work area under a screen point (game client origin).
pub fn monitor_work_at(x: i32, y: i32) -> Option<(i32, i32, i32, i32)> {
    unsafe {
        let mon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL);
        if mon.is_invalid() {
            return None;
        }
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut info).as_bool() {
            return Some((
                info.rcWork.left,
                info.rcWork.top,
                info.rcWork.right,
                info.rcWork.bottom,
            ));
        }
    }
    None
}

fn title_matches(title: &str) -> bool {
    let t = title.to_lowercase();
    t.contains("stalcraft") || t.contains("stalzone") || t.contains("сталкрафт") || t.contains("сталзон")
}

/// Open image viewers with a trade screenshot — for OCR training when the live
/// exchange UI is closed.
fn screenshot_training(title: &str) -> bool {
    let t = title.to_lowercase();
    t.contains("screenshot")
        || t.contains("снимок")
        || t.contains(".png")
        || t.contains(".jpg")
        || t.contains(".jpeg")
        || t.contains(".webp")
}

fn process_matches(hwnd: HWND) -> bool {
    unsafe {
        let mut pid = 0u32;
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return false;
        }
        // Toolhelp does not OpenProcess the game — anti-cheat often blocks that,
        // and GetWindowText on STALZONE is empty from some sessions.
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return false;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut matched = false;
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                if entry.th32ProcessID == pid {
                    let end = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let name = String::from_utf16_lossy(&entry.szExeFile[..end]).to_lowercase();
                    matched = name.contains("stalzone") || name.contains("stalcraft");
                    break;
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        matched
    }
}

fn cloaked(hwnd: HWND) -> bool {
    unsafe {
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, std::mem::size_of::<u32>() as u32).is_err() {
            return false;
        }
        cloaked != 0
    }
}

fn our_window(hwnd: HWND) -> bool {
    unsafe {
        let mut buf = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut buf);
        let name = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        name.starts_with("StalcraftTrade")
    }
}

fn window_title(hwnd: HWND) -> Option<String> {
    unsafe {
        let mut buf = [0u16; 512];
        let n = GetWindowTextW(hwnd, &mut buf);
        if n <= 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..n as usize]))
    }
}

fn client_box(hwnd: HWND) -> Option<(i32, i32, u32, u32)> {
    unsafe {
        let mut rc = RECT::default();
        if GetClientRect(hwnd, &mut rc).is_err() {
            return None;
        }
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;
        if w <= 0 || h <= 0 {
            return None;
        }
        let mut pt = POINT { x: 0, y: 0 };
        let _ = ClientToScreen(hwnd, &mut pt);
        Some((pt.x, pt.y, w as u32, h as u32))
    }
}

fn capture(hwnd: HWND, w: u32, h: u32, allow_blit: bool) -> Result<Vec<u8>, String> {
    let (ox, oy, _, _) = client_box(hwnd).ok_or_else(|| "не вижу клиентскую область игры".to_string())?;
    // Prefer PrintWindow: reads the game itself while Discord/overlay cover it.
    // Screen BitBlt is the fallback when PrintWindow returns a black DX frame.
    if let Ok(bgra) = unsafe { capture_print(hwnd, w, h) } {
        if mean_luma(&bgra) >= 8.0 {
            return Ok(bgra);
        }
    }
    if !allow_blit {
        return Err("окно закрыто другим, снимок недоступен".into());
    }
    let mut bgra = unsafe { blit_screen(ox, oy, w, h)? };
    blank_our_windows(&mut bgra, w, h, ox, oy);
    Ok(bgra)
}

unsafe fn capture_print(hwnd: HWND, w: u32, h: u32) -> Result<Vec<u8>, String> {
    let screen = GetDC(None);
    if screen.is_invalid() {
        return Err("не открылся контекст экрана".into());
    }
    let mem = CreateCompatibleDC(Some(screen));
    if mem.is_invalid() {
        ReleaseDC(None, screen);
        return Err("не создался контекст кадра".into());
    }
    let bmp = CreateCompatibleBitmap(screen, w as i32, h as i32);
    if bmp.is_invalid() {
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        return Err("не создалась картинка кадра".into());
    }
    let old = SelectObject(mem, bmp.into());
    let ok = PrintWindow(hwnd, mem, PRINT_CLIENT_FULL).as_bool();
    let mut info = BITMAPINFO {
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
    };
    let mut bgra = vec![0u8; (w as usize) * (h as usize) * 4];
    let rows = GetDIBits(mem, bmp, 0, h, Some(bgra.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
    SelectObject(mem, old);
    let _ = DeleteObject(bmp.into());
    let _ = DeleteDC(mem);
    ReleaseDC(None, screen);
    if !ok || rows == 0 {
        return Err("PrintWindow не отдал кадр".into());
    }
    Ok(bgra)
}

unsafe fn blit_screen(ox: i32, oy: i32, w: u32, h: u32) -> Result<Vec<u8>, String> {
    let screen = GetDC(None);
    if screen.is_invalid() {
        return Err("не открылся контекст экрана".into());
    }
    let mem = CreateCompatibleDC(Some(screen));
    if mem.is_invalid() {
        ReleaseDC(None, screen);
        return Err("не создался контекст кадра".into());
    }
    let bmp = CreateCompatibleBitmap(screen, w as i32, h as i32);
    if bmp.is_invalid() {
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        return Err("не создалась картинка кадра".into());
    }
    let old = SelectObject(mem, bmp.into());
    let copied = BitBlt(mem, 0, 0, w as i32, h as i32, Some(screen), ox, oy, SRCCOPY).is_ok();
    let mut info = BITMAPINFO {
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
    };
    let mut bgra = vec![0u8; (w as usize) * (h as usize) * 4];
    let rows = GetDIBits(mem, bmp, 0, h, Some(bgra.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
    SelectObject(mem, old);
    let _ = DeleteObject(bmp.into());
    let _ = DeleteDC(mem);
    ReleaseDC(None, screen);
    if !copied || rows == 0 {
        return Err("не прочитался кадр игры".into());
    }
    Ok(bgra)
}

fn blank_our_windows(bgra: &mut [u8], w: u32, h: u32, ox: i32, oy: i32) {
    let mut found = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(enum_ours), LPARAM(&mut found as *mut _ as isize));
    }
    for hwnd in found {
        let mut rc = RECT::default();
        unsafe {
            if GetWindowRect(hwnd, &mut rc).is_err() {
                continue;
            }
        }
        let pad = 6;
        let left = (rc.left - ox - pad).clamp(0, w as i32);
        let top = (rc.top - oy - pad).clamp(0, h as i32);
        let right = (rc.right - ox + pad).clamp(0, w as i32);
        let bottom = (rc.bottom - oy + pad).clamp(0, h as i32);
        if right <= left || bottom <= top {
            continue;
        }
        for y in top..bottom {
            for x in left..right {
                let i = ((y as u32 * w + x as u32) * 4) as usize;
                // Warm brown world color. Chroma stays above is_ui_gray's cutoff.
                bgra[i] = 28;
                bgra[i + 1] = 42;
                bgra[i + 2] = 72;
                bgra[i + 3] = 255;
            }
        }
    }
}

unsafe extern "system" fn enum_ours(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
    let out = &mut *(lparam.0 as *mut Vec<HWND>);
    if our_window(hwnd) && IsWindowVisible(hwnd).as_bool() {
        out.push(hwnd);
    }
    TRUE
}

fn mean_luma(bgra: &[u8]) -> f32 {
    if bgra.len() < 4 {
        return 0.0;
    }
    let mut sum = 0u64;
    let mut n = 0u64;
    let mut i = 0;
    while i + 3 < bgra.len() {
        let b = bgra[i] as u64;
        let g = bgra[i + 1] as u64;
        let r = bgra[i + 2] as u64;
        sum += (r * 3 + g * 6 + b) / 10;
        n += 1;
        i += 64;
    }
    if n == 0 { 0.0 } else { sum as f32 / n as f32 }
}

fn bgra_to_rgb(bgra: &[u8]) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(bgra.len() / 4 * 3);
    for px in bgra.chunks_exact(4) {
        rgb.push(px[2]);
        rgb.push(px[1]);
        rgb.push(px[0]);
    }
    rgb
}

pub fn hwnd_bits(hwnd: HWND) -> isize {
    hwnd.0 as isize
}

pub fn hwnd_from(bits: isize) -> HWND {
    HWND(bits as *mut _)
}
