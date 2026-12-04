// Bluetooth battery desktop widget. Drag to move; right-click for Refresh / Devices / Start with Windows / Exit.
// Battery levels are the ones Windows itself reads (same as Settings > Bluetooth & devices).
#![windows_subsystem = "windows"]

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::mem::zeroed;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

// ---------- Reading devices ----------

struct Device {
    mac: String,
    name: String,
    battery: Option<u8>,
    connected: bool,
}

const BATTERY: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x104EA319_6EE2_4701_BD47_8DDBF425BBE5), pid: 2 }; // DEVPKEY_Bluetooth_Battery
const CONNECTED: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x83DA6326_97A6_4088_9453_A1923F573B29), pid: 15 }; // DEVPKEY_Device_IsConnected
const FRIENDLY_NAME: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0xA45C254E_DF1C_4EFD_8020_67D146A850E0), pid: 14 }; // DEVPKEY_Device_FriendlyName
const DESCRIPTION: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0xA45C254E_DF1C_4EFD_8020_67D146A850E0), pid: 2 }; // DEVPKEY_Device_DeviceDesc
const TYPE_BYTE: u32 = 0x3;
const TYPE_BOOLEAN: u32 = 0x11;
const TYPE_STRING: u32 = 0x12;

// Every node of a device (its main node and its profile nodes) ends with the device's address,
// optionally followed by "_C<digits>".
fn mac_of(id: &str) -> Option<String> {
    let up = id.to_ascii_uppercase();
    let mut s = up.as_str();
    if let Some(p) = s.rfind("_C") {
        let tail = &s[p + 2..];
        if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) {
            s = &s[..p];
        }
    }
    let mac = s.get(s.len().checked_sub(12)?..)?;
    mac.bytes().all(|b| b.is_ascii_hexdigit()).then(|| mac.to_string())
}

// Instance IDs of the present devices under one enumerator (BTHENUM = classic, BTHLE = Low Energy).
fn device_ids(enumerator: &str) -> Result<Vec<String>, String> {
    let filter = wide(enumerator);
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    loop {
        let mut len = 0u32;
        let r = unsafe { CM_Get_Device_ID_List_SizeW(&mut len, filter.as_ptr(), flags) };
        if r != CR_SUCCESS {
            return Err(format!("device list error {r}"));
        }
        let mut buf = vec![0u16; len as usize];
        match unsafe { CM_Get_Device_ID_ListW(filter.as_ptr(), buf.as_mut_ptr(), len, flags) } {
            CR_SUCCESS => {
                return Ok(buf.split(|&c| c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect())
            }
            CR_BUFFER_SMALL => continue, // a device was added between the two calls
            r => return Err(format!("device list error {r}")),
        }
    }
}

fn property(inst: u32, key: &DEVPROPKEY) -> Option<(u32, Vec<u8>)> {
    let (mut ty, mut size) = (0u32, 0u32);
    unsafe { CM_Get_DevNode_PropertyW(inst, key, &mut ty, null_mut(), &mut size, 0) };
    if size == 0 {
        return None; // the device doesn't have this property
    }
    let mut buf = vec![0u8; size as usize];
    let r = unsafe { CM_Get_DevNode_PropertyW(inst, key, &mut ty, buf.as_mut_ptr(), &mut size, 0) };
    (r == CR_SUCCESS).then_some((ty, buf))
}

// One entry per paired Bluetooth device, sorted by name.
fn read_devices() -> Result<Vec<Device>, String> {
    let mut list: Vec<Device> = Vec::new();
    for id in device_ids("BTHENUM")?.into_iter().chain(device_ids("BTHLE")?) {
        let Some(mac) = mac_of(&id) else { continue };
        let mut inst = 0u32;
        let wid = wide(&id);
        if unsafe { CM_Locate_DevNodeW(&mut inst, wid.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) } != CR_SUCCESS {
            continue; // device vanished mid-read
        }
        let i = match list.iter().position(|d| d.mac == mac) {
            Some(i) => i,
            None => {
                list.push(Device { mac, name: String::new(), battery: None, connected: false });
                list.len() - 1
            }
        };
        let d = &mut list[i];
        let up = id.to_ascii_uppercase();
        if up.starts_with("BTHENUM\\DEV_") || up.starts_with("BTHLE\\DEV_") {
            // The name Device Manager shows: the friendly name, or the description when there is none.
            if let Some((TYPE_STRING, buf)) = property(inst, &FRIENDLY_NAME).or_else(|| property(inst, &DESCRIPTION)) {
                let units: Vec<u16> = buf.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
                d.name = String::from_utf16_lossy(&units);
            }
        }
        if let Some((TYPE_BYTE, buf)) = property(inst, &BATTERY) {
            let b = buf[0];
            if b <= 100 && d.battery.map_or(true, |x| b > x) {
                d.battery = Some(b);
            }
        }
        if let Some((TYPE_BOOLEAN, buf)) = property(inst, &CONNECTED) {
            d.connected |= buf[0] != 0;
        }
    }
    list.retain(|d| !d.name.is_empty());
    list.sort_by_key(|d| d.name.to_lowercase());
    Ok(list)
}

// ---------- Settings: %LOCALAPPDATA%\BtBatteryWidget\config.txt as key=value lines ----------

#[derive(Default)]
struct Config {
    tracked: Option<BTreeSet<String>>, // None until the first refresh picks defaults
    left: Option<i32>,
    top: Option<i32>,
}

fn config_path() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("BtBatteryWidget").join("config.txt")
}

impl Config {
    fn load() -> Config {
        let mut c = Config::default();
        let text = match std::fs::read_to_string(config_path()) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return c,
            Err(_) => String::new(), // unreadable: start with nothing tracked rather than re-picking defaults
        };
        let mut tracked = BTreeSet::new();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            match k {
                "track" => drop(tracked.insert(v.to_string())),
                "left" => c.left = v.parse().ok(),
                "top" => c.top = v.parse().ok(),
                _ => {}
            }
        }
        c.tracked = Some(tracked);
        c
    }

    fn save(&self) -> std::io::Result<()> {
        let path = config_path();
        std::fs::create_dir_all(path.parent().unwrap())?;
        let num = |v: Option<i32>| v.map(|n| n.to_string()).unwrap_or_default();
        let mut text = format!("left={}\r\ntop={}\r\n", num(self.left), num(self.top));
        for mac in self.tracked.iter().flatten() {
            text += &format!("track={mac}\r\n");
        }
        std::fs::write(path, text)
    }
}

// ---------- "Start with Windows": a value under the current user's Run key ----------

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "BtBatteryWidget";

fn startup_command() -> String {
    format!("\"{}\"", std::env::current_exe().unwrap_or_default().display())
}

fn startup_enabled() -> bool {
    let mut buf = [0u16; 1024];
    let mut size = std::mem::size_of_val(&buf) as u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), wide(RUN_VALUE).as_ptr(), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr().cast(), &mut size)
    };
    let len = (size as usize / 2).saturating_sub(1); // size includes the terminating null
    r == ERROR_SUCCESS && String::from_utf16_lossy(&buf[..len]).eq_ignore_ascii_case(&startup_command())
}

fn set_startup(on: bool) -> bool {
    let (key, name) = (wide(RUN_KEY), wide(RUN_VALUE));
    unsafe {
        if on {
            let cmd = wide(&startup_command());
            RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, cmd.as_ptr().cast(), (cmd.len() * 2) as u32) == ERROR_SUCCESS
        } else {
            let r = RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr());
            r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND
        }
    }
}

// ---------- The widget window ----------

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}
const BG: u32 = rgb(30, 30, 30);
const TITLE: u32 = rgb(238, 238, 238);
const LIGHT: u32 = rgb(225, 225, 225);
const GRAY: u32 = rgb(136, 136, 136);
const TRACK: u32 = rgb(60, 60, 60);
const GREEN: u32 = rgb(76, 175, 80);
const AMBER: u32 = rgb(255, 193, 7);
const RED: u32 = rgb(244, 67, 54);

struct Font {
    handle: HFONT,
    height: i32,
}

struct App {
    cfg: Config,
    devices: Vec<Device>,
    status: String,
    dpi: i32,
    title: Font,
    row: Font,
    pct: Font,
    small: Font,
    refresh_rect: RECT,
    exit_requested: bool, // false when the window went away because Explorer restarted
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

// Never call while already inside: Windows calls that pump messages (menus, moving the window) must run outside it.
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> R {
    APP.with(|a| f(a.borrow_mut().as_mut().unwrap()))
}

impl App {
    fn s(&self, px: i32) -> i32 {
        (px * self.dpi + 48) / 96
    }

    fn save(&mut self) {
        if self.cfg.save().is_err() {
            self.status = "Couldn't save settings".into();
        }
    }

    // Draws everything and returns the height the window needs.
    unsafe fn draw(&mut self, dc: HDC, width: i32) -> i32 {
        let pad = self.s(14);
        let w = width - 2 * pad;
        let mut y = self.s(10);

        draw_text(dc, &self.title, "Bluetooth battery", pad, y, TITLE);
        let rw = text_width(dc, &self.title, "↻");
        self.refresh_rect = RECT { left: pad + w - rw - self.s(2), top: y - self.s(2), right: pad + w + self.s(2), bottom: y + self.title.height + self.s(2) };
        draw_text(dc, &self.title, "↻", pad + w - rw, y, LIGHT);
        y += self.title.height + self.s(8);

        let tracked = self.cfg.tracked.as_ref();
        let shown: Vec<&Device> = self.devices.iter().filter(|d| d.connected && tracked.is_some_and(|t| t.contains(&d.mac))).collect();
        if shown.is_empty() {
            draw_text(dc, &self.row, "No tracked devices connected.", pad, y, GRAY);
            y += self.row.height + self.s(6);
        }
        for d in shown {
            let color = match d.battery {
                None => GRAY,
                Some(b) if b >= 50 => GREEN,
                Some(b) if b >= 20 => AMBER,
                _ => RED,
            };
            let pct = d.battery.map_or("—".to_string(), |b| format!("{b}%"));
            let pw = text_width(dc, &self.pct, &pct);
            draw_text(dc, &self.pct, &pct, pad + w - pw, y, color);
            let mut name_rect = RECT { left: pad, top: y, right: pad + w - pw - self.s(8), bottom: y + self.row.height };
            text_into(dc, &self.row, &d.name, &mut name_rect, LIGHT, DT_END_ELLIPSIS);
            y += self.row.height + self.s(3);
            fill(dc, pad, y, w, self.s(3), TRACK);
            if let Some(b) = d.battery {
                fill(dc, pad, y, w * b as i32 / 100, self.s(3), color);
            }
            y += self.s(3) + self.s(9);
        }

        draw_text(dc, &self.small, &self.status, pad, y, GRAY);
        y + self.small.height + self.s(10)
    }
}

unsafe fn text_into(dc: HDC, font: &Font, s: &str, rect: &mut RECT, color: u32, extra: DRAW_TEXT_FORMAT) {
    let text: Vec<u16> = s.encode_utf16().collect();
    SelectObject(dc, font.handle);
    SetTextColor(dc, color);
    DrawTextW(dc, text.as_ptr(), text.len() as i32, rect, DT_SINGLELINE | DT_NOPREFIX | extra);
}

unsafe fn draw_text(dc: HDC, font: &Font, s: &str, x: i32, y: i32, color: u32) {
    let mut r = RECT { left: x, top: y, right: x, bottom: y };
    text_into(dc, font, s, &mut r, color, DT_NOCLIP);
}

unsafe fn text_width(dc: HDC, font: &Font, s: &str) -> i32 {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    text_into(dc, font, s, &mut r, 0, DT_CALCRECT);
    r.right
}

unsafe fn fill(dc: HDC, x: i32, y: i32, w: i32, h: i32, color: u32) {
    let brush = CreateSolidBrush(color);
    FillRect(dc, &RECT { left: x, top: y, right: x + w, bottom: y + h }, brush);
    DeleteObject(brush);
}

// tenths: size in tenths of a point, so 95 = 9.5 pt.
unsafe fn make_font(dc: HDC, tenths: i32, weight: u32, dpi: i32) -> Font {
    let face = wide("Segoe UI");
    let handle = CreateFontW(
        -(tenths * dpi + 360) / 720, 0, 0, 0, weight as i32, 0, 0, 0,
        DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32, DEFAULT_PITCH as u32, face.as_ptr(),
    );
    SelectObject(dc, handle);
    let mut tm: TEXTMETRICW = zeroed();
    GetTextMetricsW(dc, &mut tm);
    Font { handle, height: tm.tmHeight + tm.tmExternalLeading }
}

// The top-level window that holds the desktop icons: Progman, or a WorkerW on some setups.
unsafe fn desktop_window() -> HWND {
    let progman = FindWindowW(wide("Progman").as_ptr(), null());
    let defview = wide("SHELLDLL_DefView");
    if !FindWindowExW(progman, null_mut(), defview.as_ptr(), null()).is_null() {
        return progman;
    }
    let worker = wide("WorkerW");
    let mut w = null_mut();
    loop {
        w = FindWindowExW(null_mut(), w, worker.as_ptr(), null());
        if w.is_null() {
            return progman;
        }
        if !FindWindowExW(w, null_mut(), defview.as_ptr(), null()).is_null() {
            return w;
        }
    }
}

// Bottom of the stack; being owned by the desktop keeps it from dropping behind the desktop itself.
unsafe fn stay_behind_apps(hwnd: HWND) {
    SetWindowPos(hwnd, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE);
}

unsafe fn refresh(hwnd: HWND) {
    let result = read_devices(); // takes milliseconds: it reads what Windows already knows
    with_app(|a| {
        match result {
            Ok(list) => {
                if a.cfg.tracked.is_none() {
                    // First run: track every device that reports a battery level.
                    a.cfg.tracked = Some(list.iter().filter(|d| d.battery.is_some()).map(|d| d.mac.clone()).collect());
                    a.save();
                }
                a.devices = list;
                let mut t: SYSTEMTIME = zeroed();
                GetLocalTime(&mut t);
                a.status = format!("Updated {:02}:{:02}", t.wHour, t.wMinute);
            }
            Err(e) => a.status = format!("Refresh failed: {e}"),
        }
    });
    InvalidateRect(hwnd, null(), 0);
}

unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc: RECT = zeroed();
    GetClientRect(hwnd, &mut rc);
    // Draw off-screen first so it doesn't flicker.
    let mem = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, rc.right, rc.bottom);
    let old = SelectObject(mem, bmp);
    fill(mem, 0, 0, rc.right, rc.bottom, BG);
    SetBkMode(mem, TRANSPARENT as _);
    let height = with_app(|a| a.draw(mem, rc.right));
    BitBlt(hdc, 0, 0, rc.right, rc.bottom, mem, 0, 0, SRCCOPY);
    SelectObject(mem, old);
    DeleteObject(bmp);
    DeleteDC(mem);
    EndPaint(hwnd, &ps);
    if height != rc.bottom {
        // grows/shrinks with the list
        SetWindowPos(hwnd, null_mut(), 0, 0, rc.right, height, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

const CMD_REFRESH: usize = 1;
const CMD_STARTUP: usize = 2;
const CMD_EXIT: usize = 3;
const CMD_DEVICE: usize = 100; // + index into the device list

unsafe fn show_menu(hwnd: HWND) {
    let menu = CreatePopupMenu();
    let devices = CreatePopupMenu();
    let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
    AppendMenuW(menu, MF_STRING, CMD_REFRESH, wide("Refresh now").as_ptr());
    let macs: Vec<String> = with_app(|a| {
        for (i, d) in a.devices.iter().enumerate() {
            let battery = d.battery.map_or("no battery info".to_string(), |b| format!("{b}%"));
            let label = format!("{}  ({battery})", d.name.replace('&', "&&"));
            let tracked = a.cfg.tracked.as_ref().is_some_and(|t| t.contains(&d.mac));
            AppendMenuW(devices, MF_STRING | check(tracked), CMD_DEVICE + i, wide(&label).as_ptr());
        }
        a.devices.iter().map(|d| d.mac.clone()).collect()
    });
    if macs.is_empty() {
        AppendMenuW(devices, MF_STRING | MF_GRAYED, 0, wide("(none found yet)").as_ptr());
    }
    AppendMenuW(menu, MF_POPUP, devices as usize, wide("Devices").as_ptr());
    let startup = startup_enabled();
    AppendMenuW(menu, MF_STRING | check(startup), CMD_STARTUP, wide("Start with Windows").as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, CMD_EXIT, wide("Exit").as_ptr());

    let mut pt: POINT = zeroed();
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd); // without this the menu doesn't close when you click elsewhere
    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, null()) as usize;
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu); // also destroys the Devices submenu

    match cmd {
        CMD_REFRESH => refresh(hwnd),
        CMD_STARTUP => {
            if !set_startup(!startup) {
                with_app(|a| a.status = "Couldn't change Start with Windows".into());
            }
        }
        CMD_EXIT => {
            with_app(|a| a.exit_requested = true);
            DestroyWindow(hwnd);
        }
        n if n >= CMD_DEVICE && n - CMD_DEVICE < macs.len() => with_app(|a| {
            let tracked = a.cfg.tracked.get_or_insert_with(BTreeSet::new);
            let mac = &macs[n - CMD_DEVICE];
            if !tracked.remove(mac) {
                tracked.insert(mac.clone());
            }
            a.save();
        }),
        _ => {}
    }
    InvalidateRect(hwnd, null(), 0);
}

fn in_rect(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => paint(hwnd),
        WM_ERASEBKGND => return 1,
        WM_TIMER => refresh(hwnd),
        WM_ACTIVATE if (wp & 0xFFFF) as u32 != WA_INACTIVE => stay_behind_apps(hwnd),
        WM_LBUTTONDOWN => {
            let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
            if with_app(|a| in_rect(&a.refresh_rect, x, y)) {
                refresh(hwnd);
            } else {
                // Let Windows move the window as if its title bar were dragged.
                ReleaseCapture();
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
            }
        }
        WM_EXITSIZEMOVE => {
            let mut r: RECT = zeroed();
            GetWindowRect(hwnd, &mut r);
            with_app(|a| {
                (a.cfg.left, a.cfg.top) = (Some(r.left), Some(r.top));
                a.save();
            });
        }
        WM_SETCURSOR if (lp & 0xFFFF) as u32 == HTCLIENT => {
            let mut pt: POINT = zeroed();
            GetCursorPos(&mut pt);
            ScreenToClient(hwnd, &mut pt);
            let over = with_app(|a| in_rect(&a.refresh_rect, pt.x, pt.y));
            SetCursor(LoadCursorW(null_mut(), if over { IDC_HAND } else { IDC_ARROW }));
            return 1;
        }
        WM_CONTEXTMENU => show_menu(hwnd),
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    0
}

unsafe fn create_widget(class: &[u16]) -> HWND {
    let (x, y, w, h) = with_app(|a| {
        let (w, h) = (a.s(250), a.s(80));
        // Default spot is the top-right corner; a saved spot is used only if it is still on a screen.
        let mut work: RECT = zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut work as *mut RECT).cast(), 0);
        let (mut x, mut y) = (work.right - w - a.s(20), work.top + a.s(20));
        if let (Some(l), Some(t)) = (a.cfg.left, a.cfg.top) {
            if !MonitorFromPoint(POINT { x: l, y: t }, MONITOR_DEFAULTTONULL).is_null() {
                (x, y) = (l, t);
            }
        }
        (x, y, w, h)
    });
    // Owned by the desktop window: it sits just above the desktop, under every app, and stays
    // visible when "Show desktop" (Win+D) brings the desktop to the front.
    // WS_EX_TOOLWINDOW keeps it out of Alt+Tab and the taskbar.
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_LAYERED, class.as_ptr(), wide("Bluetooth battery").as_ptr(), WS_POPUP,
        x, y, w, h, desktop_window(), null_mut(), GetModuleHandleW(null()), null(),
    );
    SetLayeredWindowAttributes(hwnd, 0, 235, LWA_ALPHA); // 92% opaque
    let round: i32 = 2; // DWMWA_WINDOW_CORNER_PREFERENCE (33) = round; Windows 11, ignored elsewhere
    DwmSetWindowAttribute(hwnd, 33, (&round as *const i32).cast(), 4);
    hwnd
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--selftest") {
        self_test();
    }
    unsafe {
        let _single = CreateMutexW(null(), 1, wide(r"Local\BtBatteryWidget").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return; // already running
        }
        SetProcessDPIAware();

        let class = wide("BtBatteryWidget");
        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = GetModuleHandleW(null());
        wc.lpszClassName = class.as_ptr();
        wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        RegisterClassW(&wc);

        let screen = GetDC(null_mut());
        let dpi = GetDeviceCaps(screen, LOGPIXELSX as _);
        let app = App {
            cfg: Config::load(),
            devices: Vec::new(),
            status: "Refreshing...".into(),
            dpi,
            title: make_font(screen, 100, FW_SEMIBOLD, dpi),
            row: make_font(screen, 95, FW_NORMAL, dpi),
            pct: make_font(screen, 95, FW_SEMIBOLD, dpi),
            small: make_font(screen, 75, FW_NORMAL, dpi),
            refresh_rect: zeroed(),
            exit_requested: false,
        };
        ReleaseDC(null_mut(), screen);
        APP.with(|a| *a.borrow_mut() = Some(app));

        loop {
            // Wait for Explorer (it may not be up yet at sign-in, or may be restarting).
            while FindWindowW(wide("Progman").as_ptr(), null()).is_null() {
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
            let hwnd = create_widget(&class);
            refresh(hwnd);
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            stay_behind_apps(hwnd);
            SetTimer(hwnd, 1, 5 * 60 * 1000, None);
            let mut msg: MSG = zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if with_app(|a| a.exit_requested) {
                break;
            }
            // Otherwise Explorer restarted and took the window with it: make a new one.
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    }
}

// Prints what the widget would see and exits 0 if every entry looks sane.
fn self_test() -> ! {
    let list = match read_devices() {
        Ok(l) => l,
        Err(e) => {
            println!("SELF-TEST FAILED: {e}");
            std::process::exit(1);
        }
    };
    let mut bad = 0;
    for d in &list {
        let battery = d.battery.map_or("-".to_string(), |b| format!("{b}%"));
        println!("{:<28} {:>5} {:<4} {}", d.name, battery, if d.connected { "on" } else { "off" }, d.mac);
        if mac_of(&d.mac).as_deref() != Some(d.mac.as_str()) || d.name.is_empty() {
            bad += 1;
        }
    }
    let ok = !list.is_empty() && bad == 0;
    if ok {
        println!("SELF-TEST OK: {} devices, {} with battery", list.len(), list.iter().filter(|d| d.battery.is_some()).count());
    } else {
        println!("SELF-TEST FAILED");
    }
    std::process::exit(if ok { 0 } else { 1 });
}

#[cfg(test)]
mod tests {
    use super::mac_of;

    #[test]
    fn finds_the_address_at_the_end_of_device_ids() {
        assert_eq!(mac_of(r"BTHENUM\DEV_AC122F6A1B2C\7&2A5D3C&0&BLUETOOTHDEVICE_AC122F6A1B2C").as_deref(), Some("AC122F6A1B2C"));
        assert_eq!(mac_of(r"BTHLE\DEV_c8c6fe1b1234\7&1f&0&c8c6fe1b1234").as_deref(), Some("C8C6FE1B1234"));
        assert_eq!(
            mac_of(r"BTHENUM\{0000111E-0000-1000-8000-00805F9B34FB}_LOCALMFG&000A\7&1F&0&AC122F6A1B2C_C00000000").as_deref(),
            Some("AC122F6A1B2C")
        );
        assert_eq!(mac_of(r"BTH\MS_BTHPAN\7&1"), None);
        assert_eq!(mac_of("short"), None);
    }
}

