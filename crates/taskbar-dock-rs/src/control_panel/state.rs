use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use super::system::{LiveSnapshot, LocalDateTime, SystemBackend};
use super::theme::{spring_android, GlassTheme, Skin};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Controls,
    Today,
    GlassLive,
    Wifi,
    Bluetooth,
    Display,
    Sound,
    Battery,
    Hardware,
    Devices,
    Notifications,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerMode {
    Efficiency,
    Balanced,
    Performance,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoverId {
    None,
    Tab(View),
    WifiRow,
    WifiSwitch,
    BtRow,
    BtSwitch,
    BrightnessSlider,
    BrightnessRow,
    VolumeSlider,
    VolumeMute,
    SoundRow,
    Quick(usize),
    ReadingBattery,
    ReadingCpu,
    ReadingMem,
    ReadingGpu,
    DevicesRow,
    SettingsBtn,
    NotifBtn,
    PhoneBtn,
    BackBtn,
    SubItem(usize),
    SkinChoice(usize),
    ThemeChoice(usize),
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    ProjectBtn,
    AccessibilityBtn,
}

#[derive(Clone, Copy, Debug)]
pub struct AnimVal {
    pub current: f32,
    pub target: f32,
    pub start: f32,
    pub started_at: Instant,
    pub duration_s: f32,
}

impl AnimVal {
    pub fn new(v: f32, duration_s: f32) -> Self {
        Self {
            current: v,
            target: v,
            start: v,
            started_at: Instant::now(),
            duration_s,
        }
    }

    pub fn set_target(&mut self, next: f32) {
        if (self.target - next).abs() > 0.0005 {
            self.start = self.current;
            self.target = next;
            self.started_at = Instant::now();
        }
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        if (self.current - self.target).abs() <= 0.0005 {
            self.current = self.target;
            return false;
        }
        let elapsed = now.duration_since(self.started_at).as_secs_f32();
        let t = (elapsed / self.duration_s.max(0.001)).clamp(0.0, 1.0);
        let e = spring_android(t);
        self.current = self.start + (self.target - self.start) * e;
        if t >= 1.0 {
            self.current = self.target;
            false
        } else {
            true
        }
    }
}

/// One-shot impulse triggered whenever a function toggles ON or OFF.
/// Drives Android Material You circular ripples, tactile squash-and-bounce,
/// and per-function icon micro-motion without costing CPU when idle.
#[derive(Clone, Copy, Debug)]
pub struct TogglePulse {
    pub started_at: Instant,
    pub turning_on: bool,
    pub duration_s: f32,
}

impl TogglePulse {
    pub fn idle(now: Instant) -> Self {
        Self {
            started_at: now - Duration::from_secs(5),
            turning_on: false,
            duration_s: 0.42,
        }
    }

    pub fn fire(&mut self, turning_on: bool) {
        self.started_at = Instant::now();
        self.turning_on = turning_on;
    }

    pub fn settle(&mut self, now: Instant) {
        self.started_at = now - Duration::from_secs(5);
    }

    /// Returns `Some((progress_0_to_1, turning_on))` while animating, else `None`.
    #[inline]
    pub fn progress(&self, now: Instant) -> Option<(f32, bool)> {
        let elapsed = now.duration_since(self.started_at).as_secs_f32();
        if elapsed < 0.0 || elapsed >= self.duration_s {
            None
        } else {
            Some(((elapsed / self.duration_s).clamp(0.0, 1.0), self.turning_on))
        }
    }

    #[inline]
    pub fn is_active(&self, now: Instant) -> bool {
        now.duration_since(self.started_at).as_secs_f32() < self.duration_s
    }
}

pub struct AppState {
    pub view: View,
    pub skin: Skin,
    pub theme: GlassTheme,
    pub open_at: Instant,
    pub view_changed_at: Instant,
    pub hovered: HoverId,

    // Real-time synced radios & levels (NO fake hardcoded devices!)
    pub wifi_on: bool,
    pub wifi_name: String,
    pub wifi_networks: Vec<String>,
    pub bt_on: bool,
    pub bt_devices: Vec<String>,
    pub drives: Vec<(String, String)>,
    pub local_time: LocalDateTime,
    pub sync_ready: bool,

    pub brightness: f32, // 0..100
    pub volume: f32,     // 0..100
    pub muted: bool,
    pub mic_volume: f32,
    pub app_vol_media: f32,
    pub app_vol_sys: f32,
    pub output_idx: usize,

    // 7 Quick switches matching Glassline
    pub dnd: bool,
    pub dark_mode: bool,
    pub keep_awake: bool,
    pub airplane: bool,
    pub hotspot: bool,
    pub night_light: bool,
    pub live_captions: bool,
    /// Ordered list of quick-toggle IDs shown in the Control Center row (0..=7).
    pub quick_slots: Vec<usize>,

    // Animated switch positions (0.0 = off, 1.0 = on)
    pub anim_wifi: AnimVal,
    pub anim_bt: AnimVal,
    pub anim_dark: AnimVal,
    pub anim_meter_b_hover: AnimVal,
    pub anim_meter_v_hover: AnimVal,
    pub anim_quick: [AnimVal; 8],
    pub anim_mute: AnimVal,
    pub anim_brightness: AnimVal,
    pub anim_volume: AnimVal,

    // One-shot Android Material You ripple/bounce impulses on ON/OFF toggles
    pub pulse_wifi: TogglePulse,
    pub pulse_bt: TogglePulse,
    pub pulse_mute: TogglePulse,
    pub pulse_quick: [TogglePulse; 8],

    // Sub-view state
    pub power_mode: PowerMode,
    pub notifications: Vec<(String, String)>,

    // Dragging
    pub dragging_brightness: bool,
    pub dragging_volume: bool,
    pub dragging_dial: bool,
    pub dragging_mic: bool,
    pub dragging_app1: bool,
    pub dragging_app2: bool,

    // Throttling & background live sync
    last_brightness_write: Instant,
    last_audio_sync: Instant,
    last_full_sync: Instant,
    radio_busy_until: Instant,
    sync_rx: Option<Receiver<LiveSnapshot>>,
    pub last_telemetry: Instant,

    // Telemetry + chart history
    pub sys: SystemBackend,
    pub cpu_hist: VecDeque<f32>,
    pub mem_hist: VecDeque<f32>,
    pub gpu_hist: VecDeque<f32>,

    // Pointer position
    pub mouse_x: f32,
    pub mouse_y: f32,
}

impl AppState {
    pub fn new(force_dark: Option<bool>) -> Self {
        let now = Instant::now();
        let (saved_skin, saved_theme, saved_slots) = load_config();
        let theme = match force_dark {
            Some(true) => {
                if saved_theme.is_dark() {
                    saved_theme
                } else {
                    GlassTheme::AlaskanAurora
                }
            }
            Some(false) => {
                if saved_theme.is_dark() {
                    GlassTheme::Daylight
                } else {
                    saved_theme
                }
            }
            None => saved_theme,
        };
        let dark_mode = theme.is_dark();

        let sys = SystemBackend::new();
        let mut cpu_hist = VecDeque::with_capacity(60);
        let mut mem_hist = VecDeque::with_capacity(60);
        let mut gpu_hist = VecDeque::with_capacity(60);
        for _ in 0..24 {
            cpu_hist.push_back(sys.telemetry.cpu_pct as f32);
            mem_hist.push_back(sys.telemetry.mem_pct as f32);
            gpu_hist.push_back(sys.telemetry.gpu_pct as f32);
        }

        let local_time = SystemBackend::read_local_time();

        let mut state = Self {
            view: View::Controls,
            skin: saved_skin,
            theme,
            open_at: now,
            view_changed_at: now,
            hovered: HoverId::None,
            wifi_on: false,
            wifi_name: "Checking...".into(),
            wifi_networks: Vec::new(),
            bt_on: false,
            bt_devices: Vec::new(),
            drives: Vec::new(),
            local_time,
            sync_ready: false,
            brightness: 75.0,
            volume: 50.0,
            muted: false,
            mic_volume: 100.0,
            app_vol_media: 80.0,
            app_vol_sys: 45.0,
            output_idx: 0,
            dnd: false,
            dark_mode,
            keep_awake: false,
            airplane: false,
            hotspot: false,
            night_light: false,
            live_captions: false,
            quick_slots: saved_slots,
            anim_wifi: AnimVal::new(0.0, 0.34),
            anim_bt: AnimVal::new(0.0, 0.34),
            anim_dark: AnimVal::new(if dark_mode { 1.0 } else { 0.0 }, 0.34),
            anim_meter_b_hover: AnimVal::new(0.0, 0.22),
            anim_meter_v_hover: AnimVal::new(0.0, 0.22),
            anim_quick: [
                AnimVal::new(0.0, 0.34),
                AnimVal::new(if dark_mode { 1.0 } else { 0.0 }, 0.34),
                AnimVal::new(0.0, 0.34),
                AnimVal::new(0.0, 0.34),
                AnimVal::new(0.0, 0.34),
                AnimVal::new(0.0, 0.34),
                AnimVal::new(0.0, 0.34),
                AnimVal::new(0.0, 0.34),
            ],
            anim_mute: AnimVal::new(0.0, 0.28),
            anim_brightness: AnimVal::new(75.0, 0.18),
            anim_volume: AnimVal::new(50.0, 0.18),
            pulse_wifi: TogglePulse::idle(now),
            pulse_bt: TogglePulse::idle(now),
            pulse_mute: TogglePulse::idle(now),
            pulse_quick: [TogglePulse::idle(now); 8],
            power_mode: PowerMode::Balanced,
            notifications: Vec::new(),
            dragging_brightness: false,
            dragging_volume: false,
            dragging_dial: false,
            dragging_mic: false,
            dragging_app1: false,
            dragging_app2: false,
            last_brightness_write: now - Duration::from_secs(1),
            last_audio_sync: now,
            last_full_sync: now - Duration::from_secs(10),
            radio_busy_until: now - Duration::from_secs(1),
            sync_rx: None,
            last_telemetry: now,
            sys,
            cpu_hist,
            mem_hist,
            gpu_hist,
            mouse_x: -1.0,
            mouse_y: -1.0,
        };
        state.trigger_background_sync();
        state
    }

    /// Spawn a zero-blocking background fetch for real Wi-Fi, Bluetooth, Drives, Brightness, Audio, and Time.
    pub fn trigger_background_sync(&mut self) {
        if self.sync_rx.is_some() {
            return;
        }
        self.last_full_sync = Instant::now();
        let (tx, rx) = mpsc::channel();
        self.sync_rx = Some(rx);
        std::thread::spawn(move || {
            let snap = SystemBackend::collect_live_snapshot();
            let _ = tx.send(snap);
        });
    }

    pub fn poll_background_sync(&mut self, now: Instant) -> bool {
        let mut changed = false;
        if let Some(rx) = &self.sync_rx {
            if let Ok(snap) = rx.try_recv() {
                self.sync_rx = None;
                self.sync_ready = true;
                changed = true;

                if let Some(t) = snap.local_time {
                    self.local_time = t;
                }
                if !self.dragging_volume {
                    if let Some((v, m)) = snap.audio {
                        self.volume = v as f32;
                        self.anim_volume.set_target(v as f32);
                        self.muted = m;
                        self.anim_mute.set_target(if m { 1.0 } else { 0.0 });
                    }
                }
                if !self.dragging_brightness && !self.dragging_dial {
                    if let Some(b) = snap.brightness {
                        self.brightness = b as f32;
                        self.anim_brightness.set_target(b as f32);
                    }
                }
                let radio_settled = now >= self.radio_busy_until;
                if radio_settled {
                    if let Some(won) = snap.wifi_on {
                        self.wifi_on = won;
                        self.anim_wifi.set_target(if won { 1.0 } else { 0.0 });
                    }
                    if let Some(ssid) = snap.wifi_ssid {
                        self.wifi_name = ssid;
                    } else {
                        self.wifi_name = if self.wifi_on {
                            "Not connected".into()
                        } else {
                            "Off".into()
                        };
                    }
                    if let Some(bon) = snap.bt_on {
                        self.bt_on = bon;
                        self.anim_bt.set_target(if bon { 1.0 } else { 0.0 });
                    }
                }
                self.wifi_networks = snap.wifi_networks;
                self.bt_devices = snap.bt_devices;
                self.drives = snap.drives;
                if let Some(is_dark) = snap.dark_mode {
                    if is_dark != self.dark_mode {
                        self.dark_mode = is_dark;
                        let t = if is_dark { 1.0 } else { 0.0 };
                        self.anim_dark.set_target(t);
                        self.anim_quick[1].set_target(t);
                    }
                }
            }
        } else if now.duration_since(self.last_full_sync) >= Duration::from_secs(4) {
            self.trigger_background_sync();
        }
        changed
    }

    pub fn bt_subtitle(&self) -> String {
        if !self.sync_ready && self.bt_devices.is_empty() && !self.bt_on {
            return "Checking...".into();
        }
        if !self.bt_on && self.bt_devices.is_empty() {
            return "Off".into();
        }
        match self.bt_devices.len() {
            0 => "Not connected".into(),
            1 => "1 connected".into(),
            n => format!("{} connected", n),
        }
    }

    pub fn settle_animations(&mut self) {
        let past = Instant::now() - Duration::from_secs(5);
        self.open_at = past;
        self.view_changed_at = past;
        self.anim_wifi.current = self.anim_wifi.target;
        self.anim_bt.current = self.anim_bt.target;
        self.anim_dark.current = self.anim_dark.target;
        self.anim_meter_b_hover.current = self.anim_meter_b_hover.target;
        self.anim_meter_v_hover.current = self.anim_meter_v_hover.target;
        for a in &mut self.anim_quick {
            a.current = a.target;
        }
        self.anim_mute.current = self.anim_mute.target;
        self.anim_brightness.current = self.anim_brightness.target;
        self.anim_volume.current = self.anim_volume.target;
        let now = Instant::now();
        self.pulse_wifi.settle(now);
        self.pulse_bt.settle(now);
        self.pulse_mute.settle(now);
        for p in &mut self.pulse_quick {
            p.settle(now);
        }
    }

    pub fn set_view(&mut self, next: View) {
        if self.view != next {
            self.view = next;
            self.view_changed_at = Instant::now();
            self.hovered = HoverId::None;
            // Trigger fresh sync whenever entering Wi-Fi, Bluetooth, Devices, or Display
            if matches!(
                next,
                View::Wifi | View::Bluetooth | View::Devices | View::Display
            ) {
                self.trigger_background_sync();
            }
        }
    }

    pub fn set_skin(&mut self, skin: Skin) {
        if self.skin != skin {
            self.skin = skin;
            self.view_changed_at = Instant::now();
            save_config(self.skin, self.theme, &self.quick_slots);
        }
    }

    pub fn set_theme(&mut self, theme: GlassTheme) {
        self.theme = theme;
        self.dark_mode = theme.is_dark();
        let t = if self.dark_mode { 1.0 } else { 0.0 };
        self.anim_dark.set_target(t);
        self.anim_quick[1].set_target(t);
        save_config(self.skin, self.theme, &self.quick_slots);
    }

    pub fn toggle_quick_slot(&mut self, id: usize) {
        if id > 7 {
            return;
        }
        if let Some(pos) = self.quick_slots.iter().position(|&x| x == id) {
            if self.quick_slots.len() > 1 {
                self.quick_slots.remove(pos);
            }
        } else {
            self.quick_slots.push(id);
        }
        save_config(self.skin, self.theme, &self.quick_slots);
    }

    pub fn toggle_wifi(&mut self) {
        self.wifi_on = !self.wifi_on;
        self.anim_wifi
            .set_target(if self.wifi_on { 1.0 } else { 0.0 });
        self.pulse_wifi.fire(self.wifi_on);
        if self.wifi_on && self.airplane {
            self.airplane = false;
            self.anim_quick[3].set_target(0.0);
            self.pulse_quick[3].fire(false);
        }
        self.wifi_name = if self.wifi_on {
            "Connecting...".into()
        } else {
            "Off".into()
        };
        // Hold off background overwrite while Windows toggles the Wi-Fi radio (~2.8s).
        self.radio_busy_until = Instant::now() + Duration::from_millis(2800);
        SystemBackend::set_wifi(self.wifi_on);
    }

    pub fn toggle_bt(&mut self) {
        self.bt_on = !self.bt_on;
        self.anim_bt.set_target(if self.bt_on { 1.0 } else { 0.0 });
        self.pulse_bt.fire(self.bt_on);
        if self.bt_on && self.airplane {
            self.airplane = false;
            self.anim_quick[3].set_target(0.0);
            self.pulse_quick[3].fire(false);
        }
        self.radio_busy_until = Instant::now() + Duration::from_millis(2500);
        SystemBackend::set_bluetooth(self.bt_on);
    }

    pub fn toggle_quick(&mut self, idx: usize) {
        match idx {
            0 => {
                self.dnd = !self.dnd;
                SystemBackend::open_quiet_mode();
            }
            1 => {
                let target_dark = !self.dark_mode;
                let next_theme = if self.theme.is_liquid_glass() {
                    if target_dark {
                        GlassTheme::OriginMist
                    } else {
                        GlassTheme::OriginDew
                    }
                } else if target_dark {
                    GlassTheme::RainPane
                } else {
                    GlassTheme::Daylight
                };
                self.set_theme(next_theme);
                SystemBackend::set_dark_mode(target_dark);
            }
            2 => {
                self.keep_awake = !self.keep_awake;
                SystemBackend::set_keep_awake(self.keep_awake);
            }
            3 => {
                self.airplane = !self.airplane;
                if self.airplane {
                    let had_wifi = self.wifi_on;
                    let had_bt = self.bt_on;
                    self.wifi_on = false;
                    self.bt_on = false;
                    self.wifi_name = "Off".into();
                    self.anim_wifi.set_target(0.0);
                    self.anim_bt.set_target(0.0);
                    if had_wifi {
                        self.pulse_wifi.fire(false);
                    }
                    if had_bt {
                        self.pulse_bt.fire(false);
                    }
                    self.radio_busy_until = Instant::now() + Duration::from_millis(2800);
                    SystemBackend::set_wifi(false);
                    SystemBackend::set_bluetooth(false);
                } else {
                    self.wifi_on = true;
                    self.bt_on = true;
                    self.anim_wifi.set_target(1.0);
                    self.anim_bt.set_target(1.0);
                    self.pulse_wifi.fire(true);
                    self.pulse_bt.fire(true);
                    self.radio_busy_until = Instant::now() + Duration::from_millis(2800);
                    SystemBackend::set_wifi(true);
                    SystemBackend::set_bluetooth(true);
                }
            }
            4 => {
                self.hotspot = !self.hotspot;
                SystemBackend::open_hotspot();
            }
            5 => {
                self.night_light = !self.night_light;
                SystemBackend::open_night_light();
            }
            6 => {
                self.live_captions = !self.live_captions;
                if self.live_captions {
                    SystemBackend::open_live_captions();
                }
            }
            7 => SystemBackend::open_accessibility(),
            _ => {}
        }
        if idx < 8 {
            let on = self.quick_state(idx);
            self.anim_quick[idx].set_target(if on { 1.0 } else { 0.0 });
            self.pulse_quick[idx].fire(if idx == 7 { true } else { on });
        }
    }

    pub fn quick_state(&self, idx: usize) -> bool {
        match idx {
            0 => self.dnd,
            1 => self.dark_mode,
            2 => self.keep_awake,
            3 => self.airplane,
            4 => self.hotspot,
            5 => self.night_light,
            6 => self.live_captions,
            _ => false,
        }
    }

    pub fn set_brightness(&mut self, val: f32) {
        let clamped = val.clamp(5.0, 100.0).round();
        let changed = (self.brightness - clamped).abs() >= 1.0;
        self.brightness = clamped;
        if self.dragging_brightness || self.dragging_dial {
            self.anim_brightness.current = clamped;
            self.anim_brightness.target = clamped;
        } else {
            self.anim_brightness.set_target(clamped);
        }
        if changed && self.last_brightness_write.elapsed() >= Duration::from_millis(10) {
            self.last_brightness_write = Instant::now();
            SystemBackend::set_brightness(clamped as u8);
        }
    }

    pub fn flush_brightness(&mut self) {
        self.last_brightness_write = Instant::now();
        SystemBackend::set_brightness(self.brightness.round() as u8);
    }

    pub fn set_volume(&mut self, val: f32) {
        let clamped = val.clamp(0.0, 100.0).round();
        self.volume = clamped;
        if self.dragging_volume {
            self.anim_volume.current = clamped;
            self.anim_volume.target = clamped;
        } else {
            self.anim_volume.set_target(clamped);
        }
        if clamped > 0.0 && self.muted {
            self.muted = false;
            self.anim_mute.set_target(0.0);
            SystemBackend::set_muted(false);
        }
        SystemBackend::set_volume(clamped as u8);
    }

    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        self.anim_mute
            .set_target(if self.muted { 1.0 } else { 0.0 });
        self.pulse_mute.fire(self.muted);
        SystemBackend::set_muted(self.muted);
    }

    pub fn sync_audio_if_due(&mut self, now: Instant) -> bool {
        if self.dragging_volume
            || now.duration_since(self.last_audio_sync) < Duration::from_millis(150)
        {
            return false;
        }
        self.last_audio_sync = now;
        if let Some((vol, muted)) = SystemBackend::read_audio() {
            let changed = (self.volume.round() as u8 != vol) || (self.muted != muted);
            if changed {
                self.volume = vol as f32;
                self.anim_volume.set_target(vol as f32);
                self.muted = muted;
                self.anim_mute.set_target(if muted { 1.0 } else { 0.0 });
                return true;
            }
        }
        false
    }

    /// Mirror `sync_audio_if_due` so keyboard Fn keys & Windows brightness changes reflect instantly.
    pub fn sync_brightness_if_due(&mut self, now: Instant) -> bool {
        if self.dragging_brightness
            || self.dragging_dial
            || now.duration_since(self.last_brightness_write) < Duration::from_millis(220)
        {
            return false;
        }
        if let Some(b) = SystemBackend::read_brightness_cached() {
            if self.brightness.round() as u8 != b {
                self.brightness = b as f32;
                self.anim_brightness.set_target(b as f32);
                return true;
            }
        }
        false
    }

    pub fn refresh_telemetry(&mut self) {
        self.sys.refresh();
        self.local_time = SystemBackend::read_local_time();
        self.last_telemetry = Instant::now();
        self.cpu_hist.push_back(self.sys.telemetry.cpu_pct as f32);
        self.mem_hist.push_back(self.sys.telemetry.mem_pct as f32);
        self.gpu_hist.push_back(self.sys.telemetry.gpu_pct as f32);
        if self.cpu_hist.len() > 60 {
            self.cpu_hist.pop_front();
        }
        if self.mem_hist.len() > 60 {
            self.mem_hist.pop_front();
        }
        if self.gpu_hist.len() > 60 {
            self.gpu_hist.pop_front();
        }
    }

    pub fn tick_animations(&mut self, now: Instant) -> bool {
        self.anim_meter_b_hover.set_target(
            if self.hovered == HoverId::BrightnessSlider || self.dragging_brightness {
                1.0
            } else {
                0.0
            },
        );
        self.anim_meter_v_hover.set_target(
            if self.hovered == HoverId::VolumeSlider || self.dragging_volume {
                1.0
            } else {
                0.0
            },
        );

        let mut active = false;
        active |= self.anim_wifi.tick(now);
        active |= self.anim_bt.tick(now);
        active |= self.anim_dark.tick(now);
        active |= self.anim_meter_b_hover.tick(now);
        active |= self.anim_meter_v_hover.tick(now);
        active |= self.anim_mute.tick(now);
        active |= self.anim_brightness.tick(now);
        active |= self.anim_volume.tick(now);
        for a in &mut self.anim_quick {
            active |= a.tick(now);
        }
        active |= self.pulse_wifi.is_active(now);
        active |= self.pulse_bt.is_active(now);
        active |= self.pulse_mute.is_active(now);
        for p in &self.pulse_quick {
            active |= p.is_active(now);
        }

        if now.duration_since(self.open_at).as_secs_f32() < 0.80 {
            active = true;
        }
        if now.duration_since(self.view_changed_at).as_secs_f32() < 0.25 {
            active = true;
        }
        active
    }
}

fn config_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA")
            .map(|p| PathBuf::from(p).join("control-panel-rs").join("config.txt"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::env::var_os("HOME").map(|p| {
            PathBuf::from(p)
                .join(".config")
                .join("control-panel-rs")
                .join("config.txt")
        })
    }
}

const CONFIG_UI_REV: &str = "2";

fn parse_config_str(content: &str) -> (Skin, GlassTheme, Vec<usize>, bool) {
    let mut skin = Skin::Horizon;
    let mut theme = GlassTheme::OriginMist;
    let mut slots: Vec<usize> = vec![0, 1, 2, 3, 4, 5];
    let mut current_rev = false;
    for line in content.lines() {
        if let Some(v) = line.strip_prefix("skin=") {
            let Ok(parsed) = v.trim().parse();
            skin = parsed;
        } else if let Some(v) = line.strip_prefix("theme=") {
            let Ok(parsed) = v.trim().parse();
            theme = parsed;
        } else if let Some(v) = line.strip_prefix("quick_slots=") {
            let parsed: Vec<usize> = v
                .split(',')
                .filter_map(|s| s.trim().parse::<usize>().ok())
                .filter(|&id| id <= 7)
                .collect();
            if !parsed.is_empty() {
                slots = parsed;
            }
        } else if let Some(v) = line.strip_prefix("ui_rev=") {
            current_rev = v.trim() == CONFIG_UI_REV;
        }
    }
    if !current_rev {
        // One-time upgrade so users on legacy skin=deck immediately see the
        // Liquid Glass bento layout while still being free to switch afterwards.
        skin = Skin::Horizon;
        theme = GlassTheme::OriginMist;
    }
    (skin, theme, slots, !current_rev)
}

fn load_config() -> (Skin, GlassTheme, Vec<usize>) {
    if let Some(path) = config_path() {
        if let Ok(content) = std::fs::read_to_string(&path) {
            let (skin, theme, slots, migrated) = parse_config_str(&content);
            if migrated {
                save_config(skin, theme, &slots);
            }
            return (skin, theme, slots);
        }
    }
    (
        Skin::Horizon,
        GlassTheme::OriginMist,
        vec![0, 1, 2, 3, 4, 5],
    )
}

fn save_config(skin: Skin, theme: GlassTheme, quick_slots: &[usize]) {
    if let Some(path) = config_path() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let slots_str = quick_slots
            .iter()
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let data = format!(
            "ui_rev={CONFIG_UI_REV}\nskin={}\ntheme={}\nquick_slots={}\n",
            skin.name(),
            theme.name(),
            slots_str
        );
        let _ = std::fs::write(path, data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_config_migrates_once_to_horizon_and_origin_mist() {
        let old = "skin=deck\ntheme=rainpane\nquick_slots=2,0,1\n";
        let (skin, theme, slots, migrated) = parse_config_str(old);
        assert!(migrated);
        assert_eq!(skin, Skin::Horizon);
        assert_eq!(theme, GlassTheme::OriginMist);
        assert_eq!(slots, vec![2, 0, 1]);

        let current = "ui_rev=2\nskin=deck\ntheme=midnight\nquick_slots=0,3,5\n";
        let (skin2, theme2, slots2, migrated2) = parse_config_str(current);
        assert!(!migrated2);
        assert_eq!(skin2, Skin::Deck);
        assert_eq!(theme2, GlassTheme::Midnight);
        assert_eq!(slots2, vec![0, 3, 5]);
    }
}
