#![windows_subsystem = "windows"]

mod autostart;
mod config;
mod i18n;
mod elevate;
mod fmt;
mod instance;
mod render;
mod sensors;
mod setup;
mod taskbar;

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, ScreenToClient, MONITORINFO, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::POWERBROADCAST_SETTING;
use windows::Win32::System::SystemServices::GUID_SESSION_DISPLAY_STATUS;
use windows::Win32::System::Threading::{
    GetCurrentProcess, ProcessPowerThrottling, SetProcessInformation, SetProcessWorkingSetSize,
    PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    PROCESS_POWER_THROTTLING_STATE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, ShellExecuteW, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use config::{Config, Style};
use render::{BarData, CardData, Metric, Renderer, Surface, Theme};
use sensors::cputemp::{CpuTemp, State as TempState};
use i18n::{t, Lang};
use sensors::{cpu::CpuLoad, disk::Disk, gpu::Gpu, mem, net::Net, History, Snapshot};

const TIMER_SAMPLE: usize = 1;
const TIMER_PLACE: usize = 2;
/// Hover delay before the card opens, so passing over the strip doesn't flash it.
const TIMER_HOVER: usize = 3;
const HOVER_MS: u32 = 350;
/// One early sample shortly after start, so the strip doesn't show dashes for a whole interval.
const TIMER_FIRST: usize = 4;
/// After starting the admin task from the menu: if we're still here when it fires, it didn't take over.
const TIMER_TAKEOVER: usize = 5;
const TAKEOVER_MS: u32 = 8000;
const PLACE_MS: u32 = 3000;
const WM_APP_MENU: u32 = instance::WM_APP_MENU;
/// The taskbar scan found a new result.
const WM_APP_SCANNED: u32 = WM_APP + 2;
/// Offer CPU temperature setup once the strip is visible.
const WM_APP_OFFER_SETUP: u32 = WM_APP + 3;
/// The admin task didn't take over: offer setup (repair) instead.
const WM_APP_TAKEOVER_FAILED: u32 = WM_APP + 4;
/// Result of the background setup start (wParam: code for `setup::report`).
const WM_APP_SETUP_DONE: u32 = WM_APP + 5;
/// Result of the background removal (wParam: `Removal` as a number).
const WM_APP_REMOVED: u32 = WM_APP + 6;
const HSHELL_WINDOWCREATED: usize = 1;
const HSHELL_WINDOWDESTROYED: usize = 2;
const REPO_URL: &str = "https://github.com/febroine/nabiz";
/// windows 0.58 doesn't export this constant.
const MSG_MOUSELEAVE: u32 = 0x02A3;

// Menu commands
const ID_STYLE_TWO: usize = 101;
const ID_STYLE_PLAIN: usize = 102;
const ID_STYLE_GRAPHS: usize = 103;
const ID_SHOW_CPU: usize = 201;
const ID_SHOW_GPU: usize = 202;
const ID_SHOW_RAM: usize = 203;
const ID_SHOW_NET: usize = 204;
const ID_SHOW_SSD: usize = 205;
const ID_LANG_AUTO: usize = 501;
const ID_LANG_TR: usize = 502;
const ID_LANG_EN: usize = 503;
const ID_INT_1: usize = 301;
const ID_INT_2: usize = 302;
const ID_INT_5: usize = 303;
const ID_AUTOSTART: usize = 401;
const ID_ALL_DISPLAYS: usize = 405;
const ID_CPUTEMP: usize = 402;
const ID_TASKMGR: usize = 403;
const ID_UNINSTALL: usize = 404;
const ID_ABOUT: usize = 601;
const ID_GITHUB: usize = 602;
const ID_EXIT: usize = 499;

/// An app window opened or closed: the centered icons may have grown.
static TASKBAR_DIRTY: AtomicBool = AtomicBool::new(true);

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static TASKBAR_CREATED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static SHELLHOOK: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Accesses the app state. `None` if it's already borrowed (e.g. a synchronous message from SetWindowPos).
fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

/// Writes to %TEMP%\\nabiz.log if the NABIZ_LOG environment variable is set (debugging).
fn log(s: &str) {
    if std::env::var_os("NABIZ_LOG").is_none() {
        return;
    }
    use std::io::Write;
    let p = std::env::temp_dir().join("nabiz.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() % 100_000).unwrap_or(0);
        let _ = writeln!(f, "{ms:>6} {s}");
    }
}

fn wide(s: &str) -> HSTRING {
    HSTRING::from(s)
}

fn is_admin() -> bool {
    elevate::is_admin()
}

fn message(owner: HWND, text: &str, flags: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    unsafe { MessageBoxW(owner, &wide(text), w!("Nabiz"), flags | setup::ON_TOP) }
}

/// The strip on one taskbar.
struct Strip {
    /// The taskbar; invalid while Explorer isn't running.
    tb: HWND,
    bar: HWND,
    child: bool,
    surf: Surface,
    last_pos: RECT,
    last_sig: String,
}

impl Strip {
    /// Called while holding `UI_LOCK`.
    fn create(inst: HINSTANCE, tb: HWND) -> Self {
        let mut child = false;
        let bar = unsafe {
            let bar = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("NabizBar"),
                w!("Nabiz"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                inst,
                None,
            )
            .unwrap_or_default();
            if !tb.is_invalid() {
                // As a child of the taskbar we hide/show with it and stay on top of it.
                SetWindowLongPtrW(bar, GWL_STYLE, (WS_CHILD | WS_CLIPSIBLINGS).0 as isize);
                if SetParent(bar, tb).is_ok() {
                    child = true;
                } else {
                    SetWindowLongPtrW(bar, GWL_STYLE, WS_POPUP.0 as isize);
                    SetWindowLongPtrW(bar, GWL_EXSTYLE, (WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST).0 as isize);
                }
            }
            bar
        };
        Self { tb, bar, child, surf: Surface::new(), last_pos: RECT::default(), last_sig: String::new() }
    }

    /// Does the window exist, and is it on this taskbar?
    fn is_on(&self, tb: HWND) -> bool {
        unsafe { tb == self.tb && IsWindow(self.bar).as_bool() && (!self.child || GetParent(self.bar).ok() == Some(tb)) }
    }

    /// Called while holding `UI_LOCK`.
    fn destroy(&self) {
        unsafe {
            if IsWindow(self.bar).as_bool() {
                let _ = DestroyWindow(self.bar);
            }
        }
    }

    fn scale(&self) -> f32 {
        let dpi = if self.tb.is_invalid() { 96 } else { unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(self.tb) } };
        dpi.max(96) as f32 / 96.0
    }

    fn tb_height(&self) -> i32 {
        let mut r = RECT::default();
        unsafe {
            if self.tb.is_invalid() || GetWindowRect(self.tb, &mut r).is_err() {
                return 48;
            }
        }
        (r.bottom - r.top).min(r.right - r.left)
    }

    /// Called while holding `UI_LOCK`.
    fn place(&mut self) {
        if self.tb.is_invalid() {
            return;
        }
        let obstacles = taskbar::obstacles(self.tb);
        let w = self.surf.w;
        let Some(spot) = taskbar::spot(self.tb, &obstacles, w) else {
            log("spot: none");
            unsafe {
                let _ = ShowWindow(self.bar, SW_HIDE);
            }
            return;
        };
        let (mut x, mut y) = (spot.x, spot.y);
        if spot.max_w < w {
            // No room on the left (many open apps): move to the left of the notification area.
            let tray_left = taskbar::tray_left(self.tb, &spot.tb_rect, &obstacles, self.scale());
            x = tray_left - (12.0 * self.scale()) as i32 - w;
            // The centered app group reaches as far right of the center as it does left of it: only
            // move there if the strip fits between the group and the tray, otherwise stay hidden
            // rather than cover app buttons.
            let gap = (12.0 * self.scale()) as i32;
            let center = (spot.tb_rect.left + spot.tb_rect.right) / 2;
            let fits = obstacles.apps_left.is_some_and(|l| x >= 2 * center - l + gap);
            if !fits {
                unsafe {
                    let _ = ShowWindow(self.bar, SW_HIDE);
                }
                self.last_pos = RECT::default();
                return;
            }
        }
        if self.child {
            let mut p = POINT { x, y };
            unsafe {
                let _ = ScreenToClient(self.tb, &mut p);
            }
            x = p.x;
            y = p.y;
        }
        let want = RECT { left: x, top: y, right: x + w, bottom: y + spot.height };
        let visible = unsafe { IsWindowVisible(self.bar).as_bool() };
        unsafe {
            if want != self.last_pos || !visible {
                let after = if self.child { HWND_TOP } else { HWND_TOPMOST };
                let r = SetWindowPos(self.bar, after, x, y, w, spot.height, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                log(&format!("place x={x} y={y} w={w} h={} child={} obs={:?}/{:?} -> {r:?}", spot.height, self.child, obstacles.widgets_right, obstacles.apps_left));
                self.last_pos = want;
            } else if !self.child {
                let _ = SetWindowPos(self.bar, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
    }
}

struct App {
    inst: HINSTANCE,
    main: HWND,
    card: HWND,
    /// The main taskbar's strip first, then those of the other displays.
    strips: Vec<Strip>,
    cfg: Config,
    cpu: CpuLoad,
    net: Net,
    gpu: Gpu,
    ctemp: CpuTemp,
    disk: Option<Disk>,
    cpu_name: String,
    snap: Snapshot,
    hist: History,
    renderer: Renderer,
    card_surf: Surface,
    theme: Theme,
    scanner: taskbar::Scanner,
    obstacles_at: Option<Instant>,
    hover: bool,
    /// The strip the mouse is on.
    hover_bar: HWND,
    /// The mouse is on the strip and the hover timer is running.
    hover_wait: bool,
    paused: bool,
    /// Drawing deferred because a scan is running.
    pending: bool,
    /// CPU temperature preference before a menu-started task takeover, restored if it fails.
    takeover_prev: Option<bool>,
    /// An uninstall is running in the background: Exit and Uninstall wait for it.
    removing: bool,
    /// Sampling skipped because a full-screen app runs.
    fs_paused: bool,
}

impl App {
    fn new(inst: HINSTANCE, main: HWND, card: HWND) -> windows::core::Result<Self> {
        let cpu_name = sensors::cpu::brand();
        let app = Self {
            inst,
            main,
            card,
            strips: Vec::new(),
            cfg: Config::load(),
            cpu: CpuLoad::new(),
            net: Net::new(),
            gpu: Gpu::new(),
            ctemp: CpuTemp::open(&cpu_name),
            disk: Disk::open(),
            cpu_name,
            snap: Snapshot::default(),
            hist: History::default(),
            renderer: Renderer::new()?,
            card_surf: Surface::new(),
            theme: if taskbar::light_theme() { Theme::light() } else { Theme::dark() },
            scanner: taskbar::Scanner::start(main, WM_APP_SCANNED),
            obstacles_at: None,
            hover: false,
            hover_bar: HWND::default(),
            hover_wait: false,
            paused: false,
            pending: false,
            takeover_prev: None,
            removing: false,
            fs_paused: false,
        };
        Ok(app)
    }

    fn temp_on(&self) -> bool {
        self.cfg.cpu_temp && self.ctemp.state == TempState::Ok
    }

    fn sample(&mut self) {
        let m = mem::sample();
        let g = if self.cfg.show_gpu || self.hover { self.gpu.read(self.hover) } else { Default::default() };
        let (down, up) = match self.net.sample() {
            Some((d, u)) => (Some(d), Some(u)),
            None => (None, None),
        };
        self.snap = Snapshot {
            cpu: self.cpu.sample(),
            cpu_temp: if self.temp_on() { self.ctemp.read() } else { None },
            gpu: g.usage,
            gpu_temp: g.temp,
            vram: g.vram,
            ssd_temp: if self.cfg.show_ssd || self.hover { self.disk.as_mut().and_then(|d| d.read()) } else { None },
            ram_pct: m.as_ref().map(|m| m.pct),
            ram_used: m.as_ref().map(|m| m.used).unwrap_or(0),
            ram_total: m.as_ref().map(|m| m.total).unwrap_or(0),
            down,
            up,
        };
        self.hist.push_sampled(&self.snap, self.cfg.show_gpu || self.hover, self.cfg.show_ssd || self.hover);
    }

    // ── Strip windows ──

    /// One strip per taskbar we should be on. `false`: they couldn't be (re)created right now (a
    /// taskbar scan holds the lock).
    fn ensure_strips(&mut self) -> bool {
        let mut want = vec![taskbar::find().unwrap_or_default()];
        if self.cfg.all_displays {
            want.extend(taskbar::find_secondary());
        }
        if self.strips.len() == want.len() && self.strips.iter().zip(&want).all(|(s, tb)| s.is_on(*tb)) {
            return true;
        }
        // Creating and reparenting a window into Explorer's taskbar while the scan thread talks to
        // Explorer through UI Automation can deadlock: wait for the scan to finish.
        let Ok(_guard) = taskbar::UI_LOCK.try_lock() else {
            self.pending = true;
            return false;
        };
        let mut old = std::mem::take(&mut self.strips);
        for tb in want {
            let s = match old.iter().position(|s| s.is_on(tb)) {
                Some(i) => old.swap_remove(i),
                None => Strip::create(self.inst, tb),
            };
            self.strips.push(s);
        }
        for s in &old {
            s.destroy();
        }
        self.obstacles_at = None;
        // The strip under the mouse is gone, and with it the message that would close the card.
        if (self.hover || self.hover_wait) && !self.hover_bar.is_invalid() && !self.strips.iter().any(|s| s.bar == self.hover_bar) {
            self.hide_card();
        }
        true
    }

    fn redraw(&mut self, force: bool) {
        if !self.ensure_strips() {
            return;
        }
        let temp_on = self.temp_on();
        let ssd_present = self.disk.as_ref().is_some_and(|d| d.present());
        let ssd_label = self.disk.as_ref().map(|d| d.label()).unwrap_or("SSD");
        let App { cfg, snap, hist, theme, renderer, strips, gpu, .. } = self;
        let mut metrics = Vec::new();
        if cfg.show_cpu {
            metrics.push(Metric { label: "CPU", val: snap.cpu, temp_slot: temp_on, temp: snap.cpu_temp, accent: theme.cpu, hist: &hist.cpu, temp_only: false, limits: (80.0, 90.0) });
        }
        if cfg.show_gpu && gpu.present() {
            let ts = gpu.has_temp();
            metrics.push(Metric { label: "GPU", val: snap.gpu, temp_slot: ts, temp: snap.gpu_temp, accent: theme.gpu, hist: &hist.gpu, temp_only: false, limits: (80.0, 90.0) });
        }
        if cfg.show_ram {
            metrics.push(Metric { label: "RAM", val: snap.ram_pct, temp_slot: false, temp: None, accent: theme.ram, hist: &hist.ram, temp_only: false, limits: (f32::MAX, f32::MAX) });
        }
        if cfg.show_ssd && ssd_present {
            // Typical NVMe thresholds: warm above 65°, throttling zone above 75°.
            metrics.push(Metric { label: ssd_label, val: None, temp_slot: true, temp: snap.ssd_temp, accent: theme.ssd, hist: &hist.ssd, temp_only: true, limits: (65.0, 75.0) });
        }
        if metrics.is_empty() && !cfg.show_net {
            // Everything selected became unreadable (e.g. only the disk was shown): never draw an empty strip.
            metrics.push(Metric { label: "CPU", val: snap.cpu, temp_slot: temp_on, temp: snap.cpu_temp, accent: theme.cpu, hist: &hist.cpu, temp_only: false, limits: (80.0, 90.0) });
        }
        let net = cfg.show_net.then(|| (fmt::rate(snap.down), fmt::rate(snap.up), &hist.down, &hist.up));
        // No need to redraw if the visible text didn't change (except the graph style: it scrolls every tick).
        let mut text = format!("{:?}|", cfg.style);
        for m in &metrics {
            // The warning color comes from the exact value, which the rounded text can hide (79.9° and 80.0°).
            let level = m.temp.map_or(0, |t| (t >= m.limits.0) as u8 + (t >= m.limits.1) as u8);
            text += &format!("{}{}{}{}|", m.label, fmt::pct(m.val), fmt::temp(m.temp), level);
        }
        if let Some((d, u, _, _)) = &net {
            text += d;
            text += u;
        }
        let data = BarData { metrics, net };
        let style = cfg.style;
        let mut drawn = Vec::new();
        for (i, s) in strips.iter_mut().enumerate() {
            let scale = s.scale();
            let sig = format!("{scale}|{text}");
            if !force && style != Style::Graphs && sig == s.last_sig {
                continue;
            }
            let h = s.tb_height() as f32 / scale;
            renderer.paint(&mut s.surf, scale, Some(h), |p| render::draw_bar(p, style, &data, theme, h));
            drawn.push((i, sig));
        }
        if !drawn.is_empty() {
            let Ok(_guard) = taskbar::UI_LOCK.try_lock() else {
                log("redraw: scan busy, deferred");
                self.pending = true;
                return;
            };
            self.pending = false;
            for (i, sig) in drawn {
                let s = &mut self.strips[i];
                s.surf.present(s.bar, None);
                s.last_sig = sig;
            }
            self.place_locked();
        }
        // Even if the strip text is unchanged, the card shows more (graphs, memory) and keeps moving.
        if self.hover {
            self.draw_card();
        }
    }

    fn place(&mut self) {
        match taskbar::UI_LOCK.try_lock() {
            Ok(_guard) => self.place_locked(),
            Err(_) => self.pending = true,
        }
    }

    /// Called while holding `UI_LOCK`.
    fn place_locked(&mut self) {
        let stale = self.obstacles_at.map(|t| t.elapsed() > Duration::from_secs(30)).unwrap_or(true);
        if stale || TASKBAR_DIRTY.swap(false, Ordering::Relaxed) {
            // We re-place on WM_APP_SCANNED when the result arrives; no waiting here.
            self.scanner.request(self.strips.iter().map(|s| s.tb).filter(|tb| !tb.is_invalid()));
            self.obstacles_at = Some(Instant::now());
        }
        for s in &mut self.strips {
            s.place();
        }
    }

    // ── Card ──

    fn draw_card(&mut self) {
        let Some(s) = self.strips.iter().find(|s| s.bar == self.hover_bar).or(self.strips.first()) else { return };
        let (bar, tb, scale) = (s.bar, s.tb, s.scale());
        let ssd_present = self.disk.as_ref().is_some_and(|d| d.present());
        let mut br = RECT::default();
        let mut tr = RECT::default();
        unsafe {
            let _ = GetWindowRect(bar, &mut br);
            let _ = GetWindowRect(tb, &mut tr);
        }
        let App { cfg, snap, hist, theme, renderer, card_surf, gpu, ctemp, cpu_name, disk, .. } = self;
        let d = CardData {
            snap,
            hist,
            cfg,
            cpu_name,
            gpu_name: &gpu.name,
            gpu_present: gpu.present(),
            temp_state: ctemp.state,
            ssd_model: disk.as_ref().map(|d| d.model.as_str()).unwrap_or(""),
            ssd_present,
            width: (br.right - br.left) as f32 / scale,
        };
        renderer.paint(card_surf, scale, None, |p| render::draw_card(p, &d, theme));
        let (cw, ch) = (self.card_surf.w, self.card_surf.h);
        let gap = (8.0 * scale) as i32;
        // Aligned with the strip; kept on screen if the strip is near an edge.
        let x = br.left.clamp(tr.left, (tr.right - cw).max(tr.left));
        // Other displays can start anywhere, also at negative coordinates.
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let top = if unsafe { GetMonitorInfoW(MonitorFromWindow(tb, MONITOR_DEFAULTTOPRIMARY), &mut mi) }.as_bool() { mi.rcMonitor.top } else { 0 };
        let taskbar_on_top = tr.top <= top && tr.bottom - top < 200;
        // A very high display scale can make the card taller than the space above the taskbar:
        // keep its top on the screen.
        let y = if taskbar_on_top { tr.bottom + gap } else { (tr.top - ch - gap).max(top) };
        self.card_surf.present(self.card, Some(POINT { x, y }));
        unsafe {
            let _ = SetWindowPos(self.card, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }

    fn hide_card(&mut self) {
        self.hover = false;
        self.hover_wait = false;
        unsafe {
            let _ = KillTimer(self.main, TIMER_HOVER);
            let _ = ShowWindow(self.card, SW_HIDE);
        }
        // The card's pixel buffer is only needed while it's visible.
        self.card_surf.release();
    }

    // ── Timers ──

    fn start_timers(&self) {
        // Coalescable: Windows may batch our wake-ups with others, which saves power.
        unsafe {
            SetCoalescableTimer(self.main, TIMER_SAMPLE, self.cfg.interval_ms, None, 50);
            SetCoalescableTimer(self.main, TIMER_PLACE, PLACE_MS, None, 500);
        }
    }

    /// How many metrics the strip shows; the last one can't be turned off (the strip would vanish).
    fn visible_count(&self) -> usize {
        let c = &self.cfg;
        [
            c.show_cpu,
            c.show_gpu && self.gpu.present(),
            c.show_ram,
            c.show_ssd && self.disk.as_ref().is_some_and(|d| d.present()),
            c.show_net,
        ]
        .iter()
        .filter(|v| **v)
        .count()
    }

    fn set_paused(&mut self, paused: bool) {
        if paused == self.paused {
            return;
        }
        self.paused = paused;
        unsafe {
            if paused {
                let _ = KillTimer(self.main, TIMER_SAMPLE);
                let _ = KillTimer(self.main, TIMER_PLACE);
                // Otherwise the first reading after the pause would average over the whole pause.
                self.cpu.reset();
                self.net.reset();
            } else {
                self.sample();
                self.start_timers();
                // The baselines were reset: a real reading follows shortly instead of after a full interval.
                SetTimer(self.main, TIMER_FIRST, 300, None);
            }
        }
        if !paused {
            self.redraw(true);
        }
    }

    // ── Menu ──

    fn build_menu(&self) -> Option<HMENU> {
        unsafe {
            let m = CreatePopupMenu().ok()?;
            let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
            let item = |menu: HMENU, flags: MENU_ITEM_FLAGS, id: usize, text: &str| {
                let _ = AppendMenuW(menu, MF_STRING | flags, id, &wide(text));
            };

            let style = CreatePopupMenu().ok()?;
            item(style, check(self.cfg.style == Style::TwoRow), ID_STYLE_TWO, t("İki satır + çubuk", "Two rows + bar"));
            item(style, check(self.cfg.style == Style::Plain), ID_STYLE_PLAIN, t("Sade metin", "Plain text"));
            item(style, check(self.cfg.style == Style::Graphs), ID_STYLE_GRAPHS, t("Mikro grafikler", "Sparklines"));
            let _ = AppendMenuW(m, MF_POPUP, style.0 as usize, &wide(t("Görünüm", "Style")));

            let show = CreatePopupMenu().ok()?;
            // The only visible metric is greyed out: turning it off would leave an empty strip.
            let last = self.visible_count() <= 1;
            let shown = |on: bool| if on && last { MF_CHECKED | MF_GRAYED } else { check(on) };
            item(show, shown(self.cfg.show_cpu), ID_SHOW_CPU, t("İşlemci", "Processor"));
            if self.gpu.present() {
                item(show, shown(self.cfg.show_gpu), ID_SHOW_GPU, t("Ekran kartı", "Graphics card"));
            } else {
                item(show, MF_GRAYED, ID_SHOW_GPU, t("Ekran kartı (bulunamadı)", "Graphics card (not found)"));
            }
            item(show, shown(self.cfg.show_ram), ID_SHOW_RAM, t("Bellek", "Memory"));
            match &self.disk {
                Some(d) if d.present() => {
                    let text = if d.solid_state { t("SSD sıcaklığı", "SSD temperature") } else { t("Disk sıcaklığı", "Disk temperature") };
                    item(show, shown(self.cfg.show_ssd), ID_SHOW_SSD, text);
                }
                _ => item(show, MF_GRAYED, ID_SHOW_SSD, t("Disk sıcaklığı (okunamıyor)", "Disk temperature (unavailable)")),
            }
            item(show, shown(self.cfg.show_net), ID_SHOW_NET, t("Ağ hızı", "Network speed"));
            let _ = AppendMenuW(m, MF_POPUP, show.0 as usize, &wide(t("Göster", "Show")));

            let int = CreatePopupMenu().ok()?;
            item(int, check(self.cfg.interval_ms == 1000), ID_INT_1, t("1 saniye", "1 second"));
            item(int, check(self.cfg.interval_ms == 2000), ID_INT_2, t("2 saniye", "2 seconds"));
            item(int, check(self.cfg.interval_ms == 5000), ID_INT_5, t("5 saniye", "5 seconds"));
            let _ = AppendMenuW(m, MF_POPUP, int.0 as usize, &wide(t("Güncelleme aralığı", "Update interval")));

            let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
            // While an uninstall runs, setup would fight it.
            let temp_busy = if self.removing { MF_GRAYED } else { MENU_ITEM_FLAGS(0) };
            match self.ctemp.state {
                TempState::Ok => item(m, check(self.cfg.cpu_temp), ID_CPUTEMP, t("CPU sıcaklığını göster", "Show CPU temperature")),
                TempState::NoAdmin | TempState::NoDriver => item(m, MF_UNCHECKED | temp_busy, ID_CPUTEMP, t("CPU sıcaklığını etkinleştir…", "Enable CPU temperature…")),
                TempState::Unsupported => item(m, MF_GRAYED, ID_CPUTEMP, t("CPU sıcaklığı bu işlemcide desteklenmiyor", "CPU temperature not supported on this processor")),
                TempState::Failed => item(m, MF_UNCHECKED | temp_busy, ID_CPUTEMP, t("CPU sıcaklığı okunamadı, onar…", "CPU temperature unavailable, repair…")),
            }
            item(m, check(autostart::run_key_set()), ID_AUTOSTART, t("Windows ile başlat", "Start with Windows"));
            item(m, check(self.cfg.all_displays), ID_ALL_DISPLAYS, t("Tüm ekranlarda göster", "Show on all displays"));
            let lang = CreatePopupMenu().ok()?;
            item(lang, check(self.cfg.lang == Lang::Auto), ID_LANG_AUTO, t("Otomatik (Windows dili)", "Automatic (Windows language)"));
            item(lang, check(self.cfg.lang == Lang::Tr), ID_LANG_TR, "Türkçe");
            item(lang, check(self.cfg.lang == Lang::En), ID_LANG_EN, "English");
            let _ = AppendMenuW(m, MF_POPUP, lang.0 as usize, &wide(t("Dil / Language", "Language / Dil")));
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
            item(m, MF_UNCHECKED, ID_TASKMGR, t("Görev Yöneticisi'ni aç", "Open Task Manager"));
            let busy = if self.removing { MF_GRAYED } else { MF_UNCHECKED };
            item(m, busy, ID_UNINSTALL, t("Kaldır…", "Uninstall…"));
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
            item(m, MF_GRAYED, ID_ABOUT, &format!("Nabiz v{}", env!("CARGO_PKG_VERSION")));
            item(m, MF_UNCHECKED, ID_GITHUB, t("GitHub sayfası…", "GitHub page…"));
            item(m, busy, ID_EXIT, t("Çıkış", "Exit"));
            Some(m)
        }
    }

    fn command(&mut self, id: usize) {
        match id {
            ID_STYLE_TWO => self.cfg.style = Style::TwoRow,
            ID_STYLE_PLAIN => self.cfg.style = Style::Plain,
            ID_STYLE_GRAPHS => self.cfg.style = Style::Graphs,
            ID_SHOW_CPU | ID_SHOW_GPU | ID_SHOW_RAM | ID_SHOW_NET | ID_SHOW_SSD => {
                let c = &mut self.cfg;
                let v = match id {
                    ID_SHOW_CPU => &mut c.show_cpu,
                    ID_SHOW_GPU => &mut c.show_gpu,
                    ID_SHOW_RAM => &mut c.show_ram,
                    ID_SHOW_NET => &mut c.show_net,
                    _ => &mut c.show_ssd,
                };
                *v ^= true;
                if self.visible_count() == 0 {
                    // Never leave an empty strip.
                    self.cfg.show_cpu = true;
                }
            }
            ID_LANG_AUTO | ID_LANG_TR | ID_LANG_EN => {
                self.cfg.lang = match id {
                    ID_LANG_TR => Lang::Tr,
                    ID_LANG_EN => Lang::En,
                    _ => Lang::Auto,
                };
                i18n::apply(self.cfg.lang);
            }
            ID_INT_1 | ID_INT_2 | ID_INT_5 => {
                self.cfg.interval_ms = match id {
                    ID_INT_1 => 1000,
                    ID_INT_2 => 2000,
                    _ => 5000,
                };
                unsafe {
                    SetCoalescableTimer(self.main, TIMER_SAMPLE, self.cfg.interval_ms, None, 50);
                }
            }
            // `redraw` below adds or removes the other strips.
            ID_ALL_DISPLAYS => self.cfg.all_displays ^= true,
            ID_CPUTEMP if self.removing => return,
            ID_CPUTEMP => return self.cpu_temp_command(),
            ID_AUTOSTART => return self.autostart_command(),
            ID_TASKMGR => open_task_manager(),
            ID_GITHUB => unsafe {
                ShellExecuteW(None, w!("open"), &wide(REPO_URL), None, None, SW_SHOWNORMAL);
                return;
            },
            ID_UNINSTALL => return self.uninstall(),
            // Exiting mid-uninstall would skip the Run key and settings cleanup that follows it.
            ID_EXIT if self.removing => return,
            ID_EXIT => unsafe {
                let _ = DestroyWindow(self.main);
                return;
            },
            _ => return,
        }
        self.cfg.save();
        self.redraw(true);
    }

    fn cpu_temp_command(&mut self) {
        if self.ctemp.state == TempState::Ok {
            self.cfg.cpu_temp ^= true;
            self.cfg.save();
            self.sample();
            self.redraw(true);
            return;
        }
        // Setup done before: the task starts an elevated Nabiz without a prompt, which replaces us.
        // If that doesn't work (task disabled or broken), fall through to setup, which repairs it.
        // Not waited for here: the elevated instance closes us through this thread's message loop.
        if self.takeover_prev.is_some() {
            // A takeover is already under way.
            return;
        }
        if self.ctemp.state == TempState::NoAdmin && instance::task_ready() {
            let prev = self.cfg.cpu_temp;
            self.cfg.cpu_temp = true;
            self.cfg.save();
            if autostart::run_task() {
                self.takeover_prev = Some(prev);
                unsafe {
                    SetTimer(self.main, TIMER_TAKEOVER, TAKEOVER_MS, None);
                }
                return;
            }
            self.cfg.cpu_temp = prev;
            self.cfg.save();
        }
        if !setup::ask(self.main) {
            return;
        }
        // On success the installed copy saves the preference itself; WM_APP_SETUP_DONE reports the rest.
        setup::start_async(self.main, WM_APP_SETUP_DONE, true);
    }

    fn autostart_command(&mut self) {
        if autostart::run_key_set() {
            autostart::remove_run_key();
        } else if let Some(exe) = autostart::startup_exe() {
            autostart::set_run_key(&exe);
        }
    }

    fn uninstall(&mut self) {
        if self.removing {
            return;
        }
        let r = message(
            self.main,
            t(
                "Nabiz'in otomatik başlatması, yönetici görevi, Program Files'taki kopyası ve ayarları silinecek, sonra Nabiz kapanacak.\n\n\
                 PawnIO sürücüsü ayrı bir programdır; başka bir şey kullanmıyorsa Ayarlar > Uygulamalar'dan kaldırabilirsin.\n\n\
                 Devam edilsin mi?",
                "Nabiz's autostart entry, admin task, Program Files copy and settings will be removed, then Nabiz will close.\n\n\
                 PawnIO is a separate program; if nothing else uses it, you can remove it from Settings > Apps.\n\n\
                 Continue?",
            ),
            MB_YESNO | MB_ICONQUESTION,
        );
        if r != IDYES {
            return;
        }
        if autostart::setup_busy() {
            message(
                self.main,
                t("Şu anda bir Nabiz kurulumu sürüyor. Bitince tekrar dene.", "A Nabiz setup is running right now. Try again when it's done."),
                MB_ICONINFORMATION,
            );
            return;
        }
        // The UAC prompt and the removal run on a worker thread; WM_APP_REMOVED finishes up.
        self.removing = true;
        let target = self.main.0 as isize;
        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            let code = match autostart::remove_installed() {
                autostart::Removal::Done => 0,
                autostart::Removal::AfterExit => 1,
                autostart::Removal::Declined => 2,
                autostart::Removal::Failed => 3,
            };
            unsafe {
                let _ = PostMessageW(HWND(target as _), WM_APP_REMOVED, WPARAM(code), LPARAM(0));
            }
        });
    }

    fn removal_done(&mut self, code: usize) {
        self.removing = false;
        match code {
            2 => {
                message(self.main, t("Kaldırma iptal edildi; hiçbir şey silinmedi.", "Uninstall was cancelled; nothing was removed."), MB_ICONINFORMATION);
                return;
            }
            3 => {
                message(
                    self.main,
                    t(
                        "Yönetici görevi ya da Program Files\\Nabiz klasörü silinemedi. Nabiz'i kapatıp tekrar dene.",
                        "Couldn't remove the admin task or the Program Files\\Nabiz folder. Close Nabiz and try again.",
                    ),
                    MB_ICONWARNING,
                );
                return;
            }
            _ => {}
        }
        autostart::remove_run_key();
        config::wipe();
        if code == 0 {
            message(self.main, t("Nabiz kaldırıldı. İndirdiğin exe dosyasını da silebilirsin.", "Nabiz has been removed. You can delete the exe you downloaded as well."), MB_ICONINFORMATION);
        }
        // AfterExit: the folder is deleted as soon as this process is gone.
        unsafe {
            let _ = DestroyWindow(self.main);
        }
    }
}

fn open_task_manager() {
    unsafe {
        ShellExecuteW(None, w!("open"), w!("taskmgr.exe"), None, None, SW_SHOWNORMAL);
    }
}

/// Is the screen taken by a full-screen app (game, video, presentation)? The taskbar is hidden then.
fn fullscreen() -> bool {
    matches!(unsafe { SHQueryUserNotificationState() }, Ok(s) if s == QUNS_BUSY || s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE)
}

/// WM_SETTINGCHANGE that can affect us: theme colors, taskbar settings, work area.
fn relevant_setting(wp: WPARAM, lp: LPARAM) -> bool {
    if wp.0 as u32 == SPI_SETWORKAREA.0 {
        return true;
    }
    if lp.0 == 0 {
        return false;
    }
    let s = unsafe { PCWSTR(lp.0 as *const u16).to_string() }.unwrap_or_default();
    matches!(s.as_str(), "ImmersiveColorSet" | "TraySettings" | "WindowsThemeElement")
}

// ───────────────────────── Window procedures ─────────────────────────

extern "system" fn main_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let handled = match msg {
        WM_TIMER => with(|a| {
            if wp.0 == TIMER_SAMPLE || wp.0 == TIMER_FIRST {
                if wp.0 == TIMER_FIRST {
                    unsafe {
                        let _ = KillTimer(a.main, TIMER_FIRST);
                    }
                } else if a.strips.len() < 2 && fullscreen() {
                    // (With strips on several displays, those beside the full-screen app are still visible.)
                    if !a.fs_paused {
                        // Like a display-off pause: the first reading afterwards mustn't average over it.
                        a.fs_paused = true;
                        a.cpu.reset();
                        a.net.reset();
                    }
                    return;
                } else if a.fs_paused {
                    a.fs_paused = false;
                    a.sample();
                    unsafe {
                        SetTimer(a.main, TIMER_FIRST, 300, None);
                    }
                    return;
                }
                a.sample();
                a.redraw(wp.0 == TIMER_FIRST);
            } else if wp.0 == TIMER_TAKEOVER {
                unsafe {
                    let _ = KillTimer(a.main, TIMER_TAKEOVER);
                }
                if let Some(prev) = a.takeover_prev.take() {
                    a.cfg.cpu_temp = prev;
                    a.cfg.save();
                    unsafe {
                        let _ = PostMessageW(a.main, WM_APP_TAKEOVER_FAILED, WPARAM(0), LPARAM(0));
                    }
                }
            } else if wp.0 == TIMER_HOVER {
                unsafe {
                    let _ = KillTimer(a.main, TIMER_HOVER);
                }
                if a.hover_wait {
                    a.hover_wait = false;
                    a.hover = true;
                    // VRAM is only read while the card is open: read it now so it isn't empty.
                    a.snap.vram = a.gpu.vram();
                    // Sensors hidden from the strip aren't sampled: read them now so the card isn't empty.
                    if !a.cfg.show_gpu {
                        // Usage after a long pause would be an average over the whole pause: start a
                        // fresh interval and show it from the next tick (hovering keeps it sampled).
                        let g = a.gpu.read(false);
                        a.snap.gpu = None;
                        a.snap.gpu_temp = g.temp;
                    }
                    if !a.cfg.show_ssd {
                        a.snap.ssd_temp = a.disk.as_mut().and_then(|d| d.read());
                    }
                    a.draw_card();
                }
            } else if wp.0 == TIMER_PLACE {
                a.ensure_strips();
                if a.strips.iter().any(|s| s.last_sig.is_empty()) {
                    a.redraw(true);
                } else {
                    a.place();
                }
            }
        }),
        WM_APP_MENU => {
            // The menu runs its own message loop; don't keep the app state borrowed meanwhile.
            let Some(Some(menu)) = with(|a| a.build_menu()) else { return LRESULT(0) };
            let mut pt = POINT::default();
            let id = unsafe {
                let _ = GetCursorPos(&mut pt);
                let _ = SetForegroundWindow(hwnd);
                let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, None);
                let _ = DestroyMenu(menu);
                let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
                id.0 as usize
            };
            if id != 0 {
                with(|a| a.command(id));
            }
            Some(())
        }
        WM_APP_TAKEOVER_FAILED => {
            // Task disabled or broken: setup recreates it.
            if setup::ask(hwnd) {
                setup::start_async(hwnd, WM_APP_SETUP_DONE, true);
            }
            Some(())
        }
        WM_APP_SETUP_DONE => {
            if let setup::Outcome::Failed = setup::report(hwnd, wp.0) {
                // Offer again at the next start.
                with(|a| {
                    a.cfg.setup_asked = 0;
                    a.cfg.save();
                });
            }
            Some(())
        }
        WM_APP_REMOVED => {
            // Arrives inside a dialog's modal loop while the app state is borrowed: try again later
            // rather than lose it.
            if with(|a| a.removal_done(wp.0)).is_none() {
                unsafe {
                    let _ = PostMessageW(hwnd, WM_APP_REMOVED, wp, lp);
                }
            }
            Some(())
        }
        WM_APP_OFFER_SETUP => {
            // Show the dialog without holding the app state, so the strip keeps updating meanwhile.
            let Some(main) = with(|a| {
                a.cfg.setup_asked = autostart::exe_stamp();
                a.cfg.save();
                a.main
            }) else {
                return LRESULT(0);
            };
            let update = setup::is_update();
            if setup::ask(main) {
                setup::start_async(main, WM_APP_SETUP_DONE, false);
            } else if !update {
                // Declined: don't ask again; the menu still offers it.
                with(|a| {
                    a.cfg.cpu_temp = false;
                    a.cfg.save();
                });
            }
            Some(())
        }
        WM_APP_SCANNED => with(|a| {
            if a.pending || wp.0 != 0 {
                a.redraw(true);
            }
        }),
        WM_SETTINGCHANGE if !relevant_setting(wp, lp) => None,
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE | WM_DPICHANGED => with(|a| {
            a.theme = if taskbar::light_theme() { Theme::light() } else { Theme::dark() };
            a.obstacles_at = None;
            a.redraw(true);
        }),
        WM_POWERBROADCAST if wp.0 as u32 == PBT_POWERSETTINGCHANGE => {
            let s = unsafe { &*(lp.0 as *const POWERBROADCAST_SETTING) };
            if s.PowerSetting == GUID_SESSION_DISPLAY_STATUS {
                let off = s.Data[0] == 0;
                with(|a| a.set_paused(off));
            }
            return LRESULT(1);
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            Some(())
        }
        _ if msg != 0 && msg == SHELLHOOK.with(|c| c.get()) => {
            // A top-level window appeared or went away: the centered taskbar icons may have moved.
            if matches!(wp.0 & 0x7FFF, HSHELL_WINDOWCREATED | HSHELL_WINDOWDESTROYED) {
                TASKBAR_DIRTY.store(true, Ordering::Relaxed);
            }
            Some(())
        }
        _ if msg != 0 && msg == TASKBAR_CREATED.with(|c| c.get()) => with(|a| {
            // Explorer restarted: the old taskbar is gone, and our strip with it.
            a.ensure_strips();
            a.redraw(true);
        }),
        _ => None,
    };
    if handled.is_some() {
        LRESULT(0)
    } else {
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }
}

extern "system" fn bar_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            with(|a| {
                // Straight from another strip, before that one reported the mouse leaving.
                if (a.hover || a.hover_wait) && a.hover_bar != hwnd {
                    a.hide_card();
                }
                if !a.hover && !a.hover_wait {
                    a.hover_wait = true;
                    a.hover_bar = hwnd;
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut t);
                        SetTimer(a.main, TIMER_HOVER, HOVER_MS, None);
                    }
                }
            });
            LRESULT(0)
        }
        MSG_MOUSELEAVE => {
            with(|a| {
                // Not if the mouse is already on another strip.
                if a.hover_bar == hwnd {
                    a.hide_card();
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            open_task_manager();
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            with(|a| {
                a.hide_card();
                unsafe {
                    let _ = PostMessageW(a.main, WM_APP_MENU, WPARAM(0), LPARAM(0));
                }
            });
            LRESULT(0)
        }
        WM_SETCURSOR => {
            unsafe {
                SetCursor(LoadCursorW(None, IDC_ARROW).unwrap_or_default());
            }
            LRESULT(1)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

// ───────────────────────── Entry point ─────────────────────────

fn eco_mode() {
    // Tell Windows this process may run in the background on efficient cores at low clocks (EcoQoS).
    let s = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    };
    unsafe {
        let _ = SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            &s as *const _ as *const _,
            std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let has = |a: &str| args.iter().any(|x| x.eq_ignore_ascii_case(a));

    log("start");
    let mut cfg = Config::load();
    i18n::apply(cfg.lang);
    // Elevated setup from the installed copy. Before taking over, so the running strip stays
    // visible while PawnIO installs.
    // Held until this instance has taken over (see below).
    let mut setup_lock = None;
    if is_admin() && has("/setup") {
        let Some(lock) = setup::run_elevated(&mut cfg, &args) else { return };
        setup_lock = Some(lock);
        // The running instance may have changed settings during the download.
        cfg = Config::load();
        i18n::apply(cfg.lang);
    }
    // Started unelevated with CPU temperature wanted and setup done: the task starts the elevated copy.
    let mut open_menu = true;
    if !is_admin() && cfg.cpu_temp && !has("/from-task") {
        match instance::hand_over_to_task() {
            instance::HandOver::Done => {
                log("handed over to task");
                return;
            }
            instance::HandOver::TimedOut => open_menu = false,
            instance::HandOver::No => {}
        }
    }
    let Some(_mutex) = instance::acquire(is_admin() && has("/setup"), open_menu) else { log("already running"); return };
    log("mutex ok");
    drop(setup_lock);
    // Not while another account's setup runs: it may need its moved-aside copy for a rollback.
    if is_admin() && autostart::running_installed() && !autostart::setup_busy() {
        autostart::cleanup_old_copies();
    }
    // A portable build replaced another one: keep "Start with Windows" pointing at an exe that exists
    // and is current (an old copy started by hand doesn't take it over).
    if autostart::run_key_set() && !autostart::running_installed() {
        let target = autostart::run_key_path();
        let stale = target.as_ref().is_none_or(|p| !p.exists());
        // A different, older build (e.g. "nabiz.exe" while this is a newer "nabiz (1).exe").
        let mtime = |p: &std::path::Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        let newer = match (&target, std::env::current_exe().ok()) {
            (Some(t), Some(me)) => !autostart::same_contents(t, &me) && mtime(&me) > mtime(t),
            _ => false,
        };
        if stale || newer || instance::REPLACED_OTHER_BUILD.load(Ordering::Relaxed) {
            if let Some(exe) = autostart::startup_exe() {
                autostart::set_run_key(&exe);
            }
        }
    }

    eco_mode();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let inst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        for (name, proc_) in [
            (w!("NabizMain"), Some(main_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT)),
            (w!("NabizBar"), Some(bar_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT)),
            (w!("NabizCard"), Some(DefWindowProcW_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT)),
        ] {
            let wc = WNDCLASSW { lpfnWndProc: proc_, hInstance: inst, lpszClassName: name, hCursor: cursor, ..Default::default() };
            RegisterClassW(&wc);
        }
        let Ok(main) = CreateWindowExW(WS_EX_TOOLWINDOW, w!("NabizMain"), w!("Nabiz"), WS_POPUP, 0, 0, 0, 0, None, None, inst, None) else {
            return;
        };
        let Ok(card) = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
            w!("NabizCard"),
            w!(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            inst,
            None,
        ) else {
            return;
        };

        let tc = RegisterWindowMessageW(w!("TaskbarCreated"));
        TASKBAR_CREATED.with(|c| c.set(tc));
        // While elevated, let Explorer's (lower-integrity) broadcasts reach us.
        // WM_CLOSE: so a restarted (possibly lower-integrity) instance can close us.
        // Window created/destroyed notifications from the shell (cheaper than a system-wide event hook).
        let sh = RegisterWindowMessageW(w!("SHELLHOOK"));
        SHELLHOOK.with(|c| c.set(sh));
        let _ = RegisterShellHookWindow(main);
        // WM_APP_MENU: a second start (possibly unelevated) opens our menu.
        for m in [tc, sh, WM_SETTINGCHANGE, WM_DISPLAYCHANGE, WM_CLOSE, WM_APP_MENU] {
            let _ = ChangeWindowMessageFilterEx(main, m, MSGFLT_ALLOW, None);
        }
        let _ = windows::Win32::System::Power::RegisterPowerSettingNotification(
            HANDLE(main.0),
            &GUID_SESSION_DISPLAY_STATUS,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        );

        log("windows created");
        let app = match App::new(inst, main, card) {
            Ok(a) => a,
            Err(e) => {
                message(main, &format!("{}: {e}", t("Başlatılamadı", "Couldn't start")), MB_ICONERROR);
                return;
            }
        };
        log("app ok");
        APP.with(|a| *a.borrow_mut() = Some(app));
        with(|a| {
            a.sample();
            log("sampled");
            a.redraw(true);
            for s in &a.strips {
                log(&format!("drawn {}x{}", s.surf.w, s.surf.h));
            }
            a.start_timers();
            SetTimer(a.main, TIMER_FIRST, 300, None);
            // First setup when CPU temperature is wanted; an update of the installed copy in any case.
            let offer = (a.cfg.cpu_temp && setup::needed(a.ctemp.state)) || setup::is_update();
            if !is_admin() && a.cfg.setup_asked != autostart::exe_stamp() && offer {
                let _ = PostMessageW(a.main, WM_APP_OFFER_SETUP, WPARAM(0), LPARAM(0));
            }
            if std::env::var_os("NABIZ_SHOW_CARD").is_some() {
                // Testing: show the card without the mouse.
                a.hover = true;
                a.draw_card();
            }
        });
        // Give back pages that were only needed at startup.
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        APP.with(|a| a.borrow_mut().take());
    }
}

#[allow(non_snake_case)]
extern "system" fn DefWindowProcW_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}
