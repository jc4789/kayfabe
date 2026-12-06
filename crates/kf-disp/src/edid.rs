//! ★ The virtual monitor's EDID — authored by kayfabe, never captured from a real panel.
//!
//! The guest's NVKMS learns what a connector can show only from an EDID (`V3_DISPLAY.md` §4.7). The
//! monitor behind our virtual connector is ours, so its EDID is too: a VESA E-EDID 1.4 base block
//! whose first detailed timing is the preferred mode (the size the operator or the QEMU window
//! asked for) and whose range-limits descriptor bounds what NVKMS may validate against it.
//!
//! 優先モードの pixel clock か porch が detailed timing descriptor に収まらない時（高い拍）は、
//! DisplayID 2.x の拡張ブロック（タグ 70h）を一つ足し、優先モードをその Type VII の timing で申告する。
//! その時、基本ブロックの 1 番目の DTD は、同じ大きさで DTD に収まる最も高い拍のモードになる。
//!
//! Layout references: VESA E-EDID Release A, Revision 2 (the 1.4 base block); VESA DisplayID v2.1a
//! §2.1（EDID の拡張ブロックとしての DisplayID）、表 3-1（必須のデータブロック）、§4.2（Display
//! Parameters）、§4.3.1（Type VII）; VESA CVT v2.1 §2.3・§4.2（RB Timing v2）for the timings a size
//! that is not a CEA mode gets. Nothing here is NVIDIA-specific.

/// Bytes in the EDID base block (and in each extension block).
pub const EDID_BLOCK: usize = 128;

/// detailed timing descriptor が表せる pixel clock の上限（kHz）。E-EDID A.2 §3.10.2 の表 3.21：
/// 2 バイトに 10 kHz 単位で書き、範囲は 10 kHz から 655.35 MHz。
pub const DTD_MAX_PIXEL_KHZ: u32 = 0xffff * 10;

/// Type VII の timing が表せる pixel clock の上限（kHz）。DisplayID v2.1a の表 4-18：3 バイトに
/// 1 kHz 単位で「値 − 1」を書き、範囲は 0.001 から 16 777.216 MP/s。
pub const TYPE7_MAX_PIXEL_KHZ: u32 = 0x0100_0000;

/// range limits の記述子が表せる最も高い拍（Hz）と水平の周波数（kHz）。E-EDID A.2 の表 3.26：
/// 1 バイトに 1〜255、byte 4 の offset の旗を立てると 256〜510。
pub const RANGE_MAX: u32 = 510;

/// One display timing, in pixels / lines and kHz of pixel clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// Active width.
    pub h_active: u32,
    /// Horizontal front porch.
    pub h_front: u32,
    /// Horizontal sync width.
    pub h_sync: u32,
    /// Horizontal back porch.
    pub h_back: u32,
    /// Active height.
    pub v_active: u32,
    /// Vertical front porch.
    pub v_front: u32,
    /// Vertical sync width.
    pub v_sync: u32,
    /// Vertical back porch.
    pub v_back: u32,
    /// Pixel clock in kHz.
    pub pixel_khz: u32,
    /// Horizontal sync polarity positive.
    pub h_pos: bool,
    /// Vertical sync polarity positive.
    pub v_pos: bool,
}

impl Timing {
    /// Total width (active + blanking).
    #[must_use]
    pub fn h_total(&self) -> u32 {
        self.h_active + self.h_front + self.h_sync + self.h_back
    }
    /// Total height (active + blanking).
    #[must_use]
    pub fn v_total(&self) -> u32 {
        self.v_active + self.v_front + self.v_sync + self.v_back
    }
    /// Refresh rate in millihertz (the rate a vblank timer for this mode runs at).
    #[must_use]
    pub fn refresh_mhz(&self) -> u64 {
        let tot = u64::from(self.h_total()) * u64::from(self.v_total());
        if tot == 0 {
            return 0;
        }
        u64::from(self.pixel_khz) * 1_000_000 / tot
    }

    /// 水平の周波数（kHz）を整数に切り上げた値。range limits の上の端に使う。
    #[must_use]
    pub fn h_khz_ceil(&self) -> u32 {
        self.pixel_khz.div_ceil(self.h_total().max(1))
    }

    /// CEA-861 VIC 16: 1920×1080 @ 60 Hz, 148.5 MHz — the default preferred mode.
    #[must_use]
    pub fn cea_1080p60() -> Timing {
        Timing {
            h_active: 1920,
            h_front: 88,
            h_sync: 44,
            h_back: 148,
            v_active: 1080,
            v_front: 4,
            v_sync: 5,
            v_back: 36,
            pixel_khz: 148_500,
            h_pos: true,
            v_pos: true,
        }
    }

    /// ★ VESA CVT v2.1 の **RB Timing v2** の `w`×`h`・`hz` Hz のタイミング（§4.2 の式。video-optimized
    /// でなく、VBlank は既定の最小の 460 us）— CEA のモードでない大きさ（QEMU の窓、`xres`・`yres`）を
    /// これで申告する。
    ///
    /// - HBlank は 80 画素、HSync は 32 画素、横の front porch は 8 画素、back porch は 40 画素（§2.3 の 4・5）。
    /// - VBlank は 460 us を超える最初の整数の線数で、15 線（front porch 1、VSync 8、back porch 6）以上
    ///   （§4.2.2 の 5〜8）。VSync は 8 線、縦の back porch は 6 線、front porch は残り（§2.3 の 7）。
    /// - pixel clock は 0.001 MHz に切り下げる（§4.2.2 の 14）。
    ///
    /// 縦横が 64..=4095 の外（基本ブロックの DTD の 12 ビット）、`hz` が [`crate::pace::MIN_HZ`] 未満か、
    /// 1 周期が 460 us 以下、pixel clock が Type VII の上限を超える時は `None`。
    #[must_use]
    pub fn cvt_rb2(w: u32, h: u32, hz: u32) -> Option<Timing> {
        const H_BLANK: u32 = 80;
        const H_SYNC: u32 = 32;
        const H_FRONT: u32 = 8;
        const MIN_V_BLANK_US: u64 = 460;
        const V_SYNC: u32 = 8;
        const V_BACK: u32 = 6;
        const MIN_V_FRONT: u32 = 1;
        if !(64..=4095).contains(&w) || !(64..=4095).contains(&h) || hz < crate::pace::MIN_HZ {
            return None;
        }
        // H_PERIOD_EST = (1e6 / hz − 460) / h（us）。VBI_LINES = ROUNDUP(460 / H_PERIOD_EST)
        //              = ROUNDUP(460·h·hz / (1e6 − 460·hz))
        let den = 1_000_000u64.checked_sub(MIN_V_BLANK_US * u64::from(hz))?;
        if den == 0 {
            return None;
        }
        let vbi = (MIN_V_BLANK_US * u64::from(h) * u64::from(hz)).div_ceil(den);
        let v_blank = u32::try_from(vbi).ok()?.max(MIN_V_FRONT + V_SYNC + V_BACK);
        let v_total = u64::from(h + v_blank);
        let h_total = u64::from(w + H_BLANK);
        // ACT_PIXEL_FREQ = 0.001 × ROUNDDOWN(hz · TOTAL_V_LINES · TOTAL_PIXELS / 1e6 / 0.001) MHz
        let pixel_khz = u32::try_from(u64::from(hz) * v_total * h_total / 1000).ok()?;
        if pixel_khz == 0 || pixel_khz > TYPE7_MAX_PIXEL_KHZ {
            return None;
        }
        Some(Timing {
            h_active: w,
            h_front: H_FRONT,
            h_sync: H_SYNC,
            h_back: H_BLANK - H_FRONT - H_SYNC,
            v_active: h,
            v_front: v_blank - V_SYNC - V_BACK,
            v_sync: V_SYNC,
            v_back: V_BACK,
            pixel_khz,
            h_pos: true,
            v_pos: false,
        })
    }

    /// detailed timing descriptor に書けるか（[`dtd`] が受けるか）。
    #[must_use]
    pub fn fits_dtd(&self) -> bool {
        dtd(self, (0, 0)).is_ok()
    }
}

/// `w` x `h` の `hz` Hz のタイミング：1920x1080@60 は CEA のモード、それ以外は CVT の RB v2。
fn timing_at(w: u32, h: u32, hz: u32) -> Option<Timing> {
    if (w, h, hz) == (1920, 1080, 60) {
        Some(Timing::cea_1080p60())
    } else {
        Timing::cvt_rb2(w, h, hz)
    }
}

/// ★ EDID に書く形の `w` x `h`・`hz` Hz のタイミング：pixel clock を 10 kHz に切り下げて DTD に収まれば
/// その形（基本ブロックの DTD）、収まらなければ 1 kHz の形のまま（DisplayID の Type VII）。
fn authored(w: u32, h: u32, hz: u32) -> Option<Timing> {
    let t = timing_at(w, h, hz)?;
    let d = Timing {
        pixel_khz: t.pixel_khz / 10 * 10,
        ..t
    };
    Some(if d.fits_dtd() { d } else { t })
}

/// ★ 60 Hz を超える目標 `target` で、`w` x `h` が `max_pixel_khz` に収まる最も高い rate（`target` から
/// 61 まで）のタイミング。収まる rate が無ければ `None`。
fn fastest_fit(w: u32, h: u32, target: u32, max_pixel_khz: u32) -> Option<Timing> {
    (61..=target)
        .rev()
        .find_map(|hz| authored(w, h, hz).filter(|t| t.pixel_khz <= max_pixel_khz))
}

/// Which digital interface the EDID declares (E-EDID 1.4 byte 20, bits 3:0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interface {
    /// DVI (TMDS, no audio, no InfoFrames).
    Dvi,
    /// HDMI-a (TMDS).
    HdmiA,
    /// DisplayPort.
    DisplayPort,
}

/// ★ What the virtual monitor is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Monitor {
    /// The preferred timing：DTD に収まれば基本ブロックの 1 番目の DTD、収まらなければ DisplayID の
    /// Type VII の timing（[`Monitor::edid`]）。
    pub preferred: Timing,
    /// The interface the EDID declares.
    pub interface: Interface,
    /// The monitor name descriptor (≤ 13 ASCII bytes are used).
    pub name: String,
    /// Serial number (distinguishes several heads' monitors).
    pub serial: u32,
    /// 接続口の pixel clock の上限（kHz、[`crate::connector::ConnectorCaps::max_pixel_khz`]）。
    /// `GET_PCLK_LIMIT` の答えと EDID の range limits になり、優先モードはこれを超えない。
    pub max_pixel_khz: u32,
    /// ★ `display-max-fps` (`crate::pace`): the cap, in Hz — the range-limits descriptor's maximum
    /// vertical rate (75 unset, D5), and below 60 no 60 Hz mode is listed at all.
    pub cap_hz: u32,
}

/// ★ QEMU のデバイスのプロパティで決まる仮想モニターの設定。どれも 0 が未設定。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MonitorConfig {
    /// `display-max-fps`（Hz、[`crate::pace`]）：優先モードの拍で、垂直の空白の上限。
    pub max_fps: u32,
    /// `xres`：優先モードの幅。`yres` と組で与える。未設定は [`DEFAULT_SIZE`] の幅。
    pub xres: u32,
    /// `yres`：優先モードの高さ。
    pub yres: u32,
}

/// `xres`・`yres` を与えない時のモニターの大きさ。
pub const DEFAULT_SIZE: (u32, u32) = (1920, 1080);

impl MonitorConfig {
    /// 優先モードの大きさ：`xres`・`yres`、未設定なら [`DEFAULT_SIZE`]。
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        if (self.xres, self.yres) == (0, 0) {
            DEFAULT_SIZE
        } else {
            (self.xres, self.yres)
        }
    }

    /// ★ 接続口の上限に依らない断り。realize が何かを開く前に呼ぶ。`display` は `display=on` か。
    /// `display-max-fps` は [`crate::pace::check`] が断る。`xres`・`yres` は、片方だけの時、
    /// `display=on` が無い時、画素数がコンソールの受ける最大のフレーム（[`crate::scanout::MAX_PIXELS`]）を
    /// 超える時、その大きさと拍の CVT RB v2 のタイミングが作れない時（縦横が 4095 を超える時など）に断る。
    ///
    /// # Errors
    /// 断りの理由。プロパティの名前を含む。
    pub fn check(&self, display: bool) -> Result<(), String> {
        crate::pace::check(display, self.max_fps)?;
        let (x, y) = self.size();
        if (self.xres, self.yres) != (0, 0) {
            if self.xres == 0 || self.yres == 0 {
                return Err(format!(
                    "xres={} yres={}：二つとも与えるか、二つとも与えない（0 は未設定で {}x{}）",
                    self.xres, self.yres, DEFAULT_SIZE.0, DEFAULT_SIZE.1
                ));
            }
            if !display {
                return Err(format!(
                    "xres={x} yres={y} には display=on が要る（仮想モニターの優先モードの大きさ）"
                ));
            }
            if u64::from(x) * u64::from(y) > crate::scanout::MAX_PIXELS {
                return Err(format!(
                    "xres={x} yres={y}：画素数が、コンソールが受ける最大のフレーム \
                     （kf_disp::scanout::MAX_PIXELS = {} 画素、3840x2160）を超える",
                    crate::scanout::MAX_PIXELS
                ));
            }
        }
        let hz = crate::pace::preferred_hz(self.max_fps, 0);
        if authored(x, y, hz).is_none() {
            return Err(format!(
                "xres={x} yres={y} display-max-fps={}：この大きさと {hz} Hz の CVT RB v2 のタイミングが作れない \
                 （画素数は基本ブロックの detailed timing descriptor の 12 ビットまで、1 周期は CVT の最小の \
                 VBlank の 460 us より長い）",
                self.max_fps
            ));
        }
        Ok(())
    }
}

impl Monitor {
    /// ★ プロパティ（`display-max-fps`・`xres`・`yres`）と接続口の申告から作るモニター。表示モデルと
    /// GOP の `BootPlan` の両方がこれを読む。大きさも拍も指定どおりで、縮めも下げもしない。拍は
    /// [`crate::pace::preferred_hz`]（未設定なら 60）。
    ///
    /// # Errors
    /// [`MonitorConfig::check`] の断りと、優先モードの pixel clock が接続口の上限を超える時（その大きさで
    /// 収まる最も高い拍を添える）。
    pub fn configured(
        cfg: &MonitorConfig,
        caps: &crate::connector::ConnectorCaps,
    ) -> Result<Monitor, String> {
        cfg.check(true)?;
        let (w, h) = cfg.size();
        let target = crate::pace::preferred_hz(cfg.max_fps, 0);
        let timing = authored(w, h, target)
            .ok_or_else(|| format!("xres={w} yres={h}：{target} Hz のタイミングが作れない"))?;
        if timing.pixel_khz > caps.max_pixel_khz {
            let best = (crate::pace::MIN_HZ..target)
                .rev()
                .find(|hz| authored(w, h, *hz).is_some_and(|t| t.pixel_khz <= caps.max_pixel_khz));
            return Err(format!(
                "xres={w} yres={h} display-max-fps={}：{target} Hz のモードの pixel clock {} kHz が、接続口の上限 \
                 {} kHz（TMDS の link は {:?}）を超える。この大きさで収まる最も高い拍は {}",
                cfg.max_fps,
                timing.pixel_khz,
                caps.max_pixel_khz,
                caps.link,
                best.map_or_else(|| "無い".to_string(), |hz| format!("{hz} Hz"))
            ));
        }
        let m = Monitor {
            preferred: timing,
            interface: Interface::Dvi,
            name: "kayfabe".to_string(),
            serial: 1,
            max_pixel_khz: caps.max_pixel_khz,
            cap_hz: crate::pace::cap_hz(cfg.max_fps),
        };
        m.edid()?;
        Ok(m)
    }

    /// ★ Display step 3c: the monitor for a host window of `w` x `h` at `mhz` millihertz (0:
    /// unknown) behind a connector whose pixel clock is limited to `max_pixel_khz`
    /// ([`crate::connector::ConnectorCaps::max_pixel_khz`]), under the `display-max-fps` property
    /// `cfg_hz` (0 unset). The size is clamped to 640..=3840 x 480..=2160; the refresh is
    /// [`crate::pace::preferred_hz`] (60 with neither, never above the cap); 1920x1080@60 is the CEA
    /// mode, anything else CVT RB v2.
    ///
    /// ★ 60 Hz を超える目標では、大きさでなく rate を下げる：目標から 61 までで、その大きさが上限に
    /// 収まる最も高い rate を取る。収まる rate が無い時だけ、60 Hz で、上限に収まるまで縦横比を保って
    /// 縮める（残りは broker が拡大縮小する）。上限が 60 を許す時、EDID の 2 つ目のモードは 1920x1080@60。
    #[must_use]
    pub fn for_window(w: u32, h: u32, mhz: u32, max_pixel_khz: u32, cfg_hz: u32) -> Monitor {
        let target = crate::pace::preferred_hz(cfg_hz, mhz);
        let (w, h) = (w.clamp(640, 3840), h.clamp(480, 2160));
        let timing = match fastest_fit(w, h, target, max_pixel_khz) {
            Some(t) => t,
            None => {
                let hz = target.min(60);
                let (mut w, mut h) = (w, h);
                loop {
                    match authored(w, h, hz) {
                        Some(t) if t.pixel_khz <= max_pixel_khz || w <= 640 || h <= 480 => break t,
                        _ => {
                            // 15/16 per step keeps the aspect ratio within a pixel
                            w = (w * 15 / 16).max(640);
                            h = (h * 15 / 16).max(480);
                        }
                    }
                }
            }
        };
        Monitor {
            preferred: timing,
            interface: Interface::Dvi,
            name: "kayfabe".to_string(),
            serial: 1,
            max_pixel_khz,
            cap_hz: crate::pace::cap_hz(cfg_hz),
        }
    }

    /// ★ [`Monitor::edid`] の FNV-1a 64。realize とモニターを作り直すたびにログに出し、ゲストに渡した
    /// EDID をログだけで判定できるようにする（プロパティを与えない時の値は試験で固定してある）。EDID が
    /// 作れない時は `None`。
    #[must_use]
    pub fn edid_fnv(&self) -> Option<u64> {
        self.edid().ok().map(|e| {
            e.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
                (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
            })
        })
    }

    /// ★ 基本ブロックの 1 番目の DTD：優先モードが DTD に収まればそれ、収まらなければ同じ大きさで DTD に
    /// 収まる最も高い拍（優先モードの拍から [`crate::pace::MIN_HZ`] まで）のモード。NVKMS が好みのモードの
    /// 印を付けるのはこの DTD だけで（`nvkms-modepool.c:477-494`）、Nocturne の画面の級は好みの大きさで
    /// 最も高い拍のモードを選ぶ（DisplayID の Type VII の優先モード）。
    ///
    /// # Errors
    /// その大きさのモードが、どの拍でも DTD に収まらない時。
    pub fn base_timing(&self) -> Result<Timing, String> {
        let p = &self.preferred;
        if p.fits_dtd() {
            return Ok(*p);
        }
        let top = u32::try_from(p.refresh_mhz() / 1000).unwrap_or(u32::MAX);
        (crate::pace::MIN_HZ..=top)
            .rev()
            .find_map(|hz| authored(p.h_active, p.v_active, hz).filter(Timing::fits_dtd))
            .ok_or_else(|| {
                format!(
                    "{}x{}：どの拍のモードも detailed timing descriptor に収まらない",
                    p.h_active, p.v_active
                )
            })
    }

    /// ★ The EDID: the base block (128 bytes, checksummed), and — when the preferred timing does not
    /// fit a detailed timing descriptor — one DisplayID 2.x extension block carrying it as a Type VII
    /// timing (256 bytes in all).
    ///
    /// # Errors
    /// A size no detailed timing descriptor can carry at any rate.
    pub fn edid(&self) -> Result<Vec<u8>, String> {
        let base = self.base_timing()?;
        let extra = (base != self.preferred).then_some(self.preferred);
        let mut e = [0u8; EDID_BLOCK];
        e[0..8].copy_from_slice(&[0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00]);
        // Manufacturer "KFB": 5-bit letters, 'A' = 1, big-endian word.
        let id = |c: u8| u16::from(c - b'A' + 1);
        let mfg = (id(b'K') << 10) | (id(b'F') << 5) | id(b'B');
        e[8..10].copy_from_slice(&mfg.to_be_bytes());
        e[10..12].copy_from_slice(&0x0001u16.to_le_bytes()); // product code
        e[12..16].copy_from_slice(&self.serial.to_le_bytes());
        e[16] = 39; // week
        e[17] = 36; // year: 2026 - 1990
        e[18] = 1; // EDID 1.4
        e[19] = 4;
        let iface = match self.interface {
            Interface::Dvi => 0x1,
            Interface::HdmiA => 0x2,
            Interface::DisplayPort => 0x5,
        };
        e[20] = 0x80 | (0b010 << 4) | iface; // digital, 8 bpc
        // 画面の大きさ（cm）：96 DPI と見なした寸法を、cm の最も近い整数に丸めてから 1..=255 に切る
        // （E-EDID A.2 §3.6.2 の表 3.12：1 cm から 255 cm、最も近い cm に丸める）
        let cm = |px: u32| u8::try_from(((px * 254 + 4800) / 9600).clamp(1, 255)).unwrap_or(255);
        e[21] = cm(self.preferred.h_active);
        e[22] = cm(self.preferred.v_active);
        e[23] = 120; // gamma 2.2
        e[24] = 0x06; // RGB 4:4:4; sRGB default; preferred timing is native
        // sRGB chromaticity (E-EDID 1.4 §3.7, the standard sRGB encoding)
        e[25..35].copy_from_slice(&[0xee, 0x91, 0xa3, 0x54, 0x4c, 0x99, 0x26, 0x0f, 0x50, 0x54]);
        // ★ `display-max-fps` below 60: no 60 Hz mode is listed — NVKMS keeps an EDID-listed mode
        // even when the EDID's own range excludes it (`ogkm-580: nvkms-modepool.c:1472-1490`), so
        // the guest would believe it runs at 60 under a slower tick
        let sixty = self.cap_hz >= 60;
        if sixty {
            e[35] = 0x21; // established: 640x480@60, 800x600@60
            e[36] = 0x08; // 1024x768@60
        }
        e[37] = 0x00;
        // standard timings: 1280x1024@60, 1600x900@60, 1680x1050@60; rest unused
        let mut std_timings: [[u8; 2]; 8] = [[1, 1]; 8];
        if sixty {
            std_timings[..3].copy_from_slice(&[[0x81, 0x80], [0xa9, 0xc0], [0xb3, 0x00]]);
        }
        for (i, s) in std_timings.iter().enumerate() {
            e[38 + 2 * i..40 + 2 * i].copy_from_slice(s);
        }
        // DTD の像の大きさ（mm）は表示の大きさ：どのモードも画面いっぱいに出す（E-EDID A.2 の表 3.21 の
        // 注 18.1。byte 21・22 の cm と同じ寸法）
        let mm = (
            self.preferred.h_active * 254 / 960,
            self.preferred.v_active * 254 / 960,
        );
        // ★ 3c: a preferred mode other than 1080p60 keeps 1080p60 as the second detailed timing (a
        // compositor can always fall back to it)
        let cea = Timing::cea_1080p60();
        let second = (sixty && base != cea && cea.pixel_khz <= self.max_pixel_khz).then_some(cea);
        // range limits（E-EDID A.2 §3.10.3.3、表 3.26）：縦は 24 Hz から上限まで、横は 15 kHz から、
        // 申告する timing の最も高い水平の周波数まで。established と standard の timing（DMT の 60 Hz の
        // 6 つ、最も高い水平の周波数は 1680x1050 の 65.290 kHz、DMT v1r13）は、cap が 60 以上の時だけ
        // 載り、その時は CEA 1080p60（67.5 kHz）が DTD のどちらかにあるので、DTD と Type VII の timing
        // だけで上の端が決まる。表 3.26 の注 7 は、申告する全部の timing が範囲に入ることを求める：
        // 範囲が記述子で表せない時（510 Hz・510 kHz を超える時）は、記述子を置かない（E-EDID 1.4 では
        // 任意で、連続周波数の bit（byte 24 の bit 0）は 0）。連続周波数でないので byte 10 は 01h
        // （Range Limits Only、表 3.26 の注 3・4）
        let max_h = [Some(base), second, extra]
            .iter()
            .flatten()
            .map(Timing::h_khz_ceil)
            .max()
            .unwrap_or(0);
        let max_v = self.cap_hz.max(24);
        let max_10mhz = self.max_pixel_khz.div_ceil(10_000);
        let range = match (
            range_byte(max_v),
            range_byte(max_h),
            u8::try_from(max_10mhz),
        ) {
            (Some((v_flag, v)), Some((h_flag, hb)), Ok(clk)) => Some([
                0,
                0,
                0,
                0xfd,
                (v_flag << 1) | (h_flag << 3),
                24,
                v,
                15,
                hb,
                clk,
                0x01,
                0x0a,
                0x20,
                0x20,
                0x20,
                0x20,
                0x20,
                0x20,
            ]),
            _ => None,
        };
        let mut name = [0x20u8; 13];
        let n = self.name.as_bytes();
        let used = n.len().min(12);
        name[..used].copy_from_slice(&n[..used]);
        name[used] = 0x0a;
        let mut name_desc = [0u8; 18];
        name_desc[3] = 0xfc;
        name_desc[5..18].copy_from_slice(&name);
        // 18 バイトの記述子の順（E-EDID A.2 §3.10 の要件 3・4）：好みのモードの DTD、ほかの DTD、display
        // descriptor、残りは dummy descriptor
        let mut slots = vec![dtd(&base, mm)?];
        if let Some(t) = second {
            slots.push(dtd(&t, mm)?);
        }
        slots.extend(range);
        slots.push(name_desc);
        slots.resize(4, DUMMY_DESCRIPTOR);
        for (i, d) in slots.iter().enumerate() {
            e[54 + 18 * i..72 + 18 * i].copy_from_slice(d);
        }
        e[126] = u8::from(extra.is_some()); // extension blocks
        e[127] = checksum(&e[..127]);
        let mut out = e.to_vec();
        if let Some(t) = extra {
            out.extend_from_slice(&displayid_block(&t)?);
        }
        Ok(out)
    }
}

/// The dummy descriptor (E-EDID A.2 §3.10.3.11, tag 10h).
const DUMMY_DESCRIPTOR: [u8; 18] = [0, 0, 0, 0x10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// The byte that makes `bytes` sum to 0 modulo 256.
fn checksum(bytes: &[u8]) -> u8 {
    0u8.wrapping_sub(bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b)))
}

/// range limits の記述子の 1 つの値：`(offset の旗, バイト)`。1〜255 はそのまま、256〜510 は +255 の
/// offset の旗を立てて値 − 255（E-EDID A.2 の表 3.26 の byte 4〜8）。0 と 510 を超える値は `None`。
fn range_byte(v: u32) -> Option<(u8, u8)> {
    match v {
        1..=255 => Some((0, u8::try_from(v).ok()?)),
        256..=RANGE_MAX => Some((1, u8::try_from(v - 255).ok()?)),
        _ => None,
    }
}

/// An 18-byte detailed timing descriptor whose addressable image is `mm` (width, height) millimetres.
fn dtd(t: &Timing, mm: (u32, u32)) -> Result<[u8; 18], String> {
    let clk = t.pixel_khz / 10;
    let h_blank = t.h_front + t.h_sync + t.h_back;
    let v_blank = t.v_front + t.v_sync + t.v_back;
    let fits = clk > 0
        && t.pixel_khz % 10 == 0
        && clk <= DTD_MAX_PIXEL_KHZ / 10
        && t.h_active <= 0xfff
        && h_blank <= 0xfff
        && t.v_active <= 0xfff
        && v_blank <= 0xfff
        && t.h_front <= 0x3ff
        && t.h_sync <= 0x3ff
        && t.v_front <= 0x3f
        && t.v_sync <= 0x3f;
    if !fits {
        return Err(format!(
            "timing {t:?} does not fit a detailed timing descriptor"
        ));
    }
    let b = |v: u32| (v & 0xff) as u8;
    let mut d = [0u8; 18];
    d[0..2].copy_from_slice(&(clk as u16).to_le_bytes());
    d[2] = b(t.h_active);
    d[3] = b(h_blank);
    d[4] = (((t.h_active >> 8) & 0xf) << 4) as u8 | ((h_blank >> 8) & 0xf) as u8;
    d[5] = b(t.v_active);
    d[6] = b(v_blank);
    d[7] = (((t.v_active >> 8) & 0xf) << 4) as u8 | ((v_blank >> 8) & 0xf) as u8;
    d[8] = b(t.h_front);
    d[9] = b(t.h_sync);
    d[10] = (((t.v_front & 0xf) << 4) | (t.v_sync & 0xf)) as u8;
    d[11] = ((((t.h_front >> 8) & 3) << 6)
        | (((t.h_sync >> 8) & 3) << 4)
        | (((t.v_front >> 4) & 3) << 2)
        | ((t.v_sync >> 4) & 3)) as u8;
    let (hmm, vmm) = (mm.0.min(0xfff), mm.1.min(0xfff));
    d[12] = b(hmm);
    d[13] = b(vmm);
    d[14] = (((hmm >> 8) & 0xf) << 4) as u8 | ((vmm >> 8) & 0xf) as u8;
    // digital separate sync, polarities
    d[17] = 0x18 | if t.v_pos { 0x04 } else { 0 } | if t.h_pos { 0x02 } else { 0 };
    Ok(d)
}

/// The DisplayID 2.x extension block's Display Product Primary Use Case: 2h, "none of the listed
/// primary use cases; generic display" (DisplayID v2.1a 表 2-3、§2.1).
const DISPLAYID_USE_CASE_GENERIC: u8 = 0x02;

/// CIE 1931 の座標を、DisplayID の 12 ビットの 2 進の小数にする（DisplayID v2.1a §4.2.4.3：最上位の
/// bit が 2^-1、最下位の bit が 2^-12。表 4-12 の例 0.610 → 2499 は最も近い値への丸め）。座標は千分の一。
fn fraction12(milli: u32) -> u32 {
    (milli * 4096 + 500) / 1000
}

/// ★ DisplayID 2.x の EDID の拡張ブロック（128 バイト）：優先モード `t` を Type VII の timing で言う。
///
/// - 枠（DisplayID v2.1a §2.1）：タグ 70h、版 20h、section のバイト数 79h（121）、Primary Use Case 2h、
///   Extension Count 0、データブロック、残りは 0 で埋め、section の checksum、EDID の拡張ブロックの
///   checksum（タグの 70h だけが残るので 90h）。
/// - 必須のデータブロック（表 3-1、display device）：Display Parameters（21h、§4.2）と Type VII（22h、
///   §4.3.1）。音声も HDR も 4:2:0 も申告しないので、ほかは要らない。
fn displayid_block(t: &Timing) -> Result<[u8; EDID_BLOCK], String> {
    let le16 = |v: u32| -> Result<[u8; 2], String> {
        u16::try_from(v)
            .map(u16::to_le_bytes)
            .map_err(|_| format!("timing {t:?} does not fit a Type VII descriptor"))
    };
    // 1..=65 536 を「値 − 1」で書く欄（表 4-18）
    let minus1 = |v: u32| -> Result<[u8; 2], String> {
        v.checked_sub(1)
            .ok_or_else(|| format!("timing {t:?}: a zero field"))
            .and_then(le16)
    };
    let mut b = [0u8; EDID_BLOCK];
    b[0] = 0x70;
    b[1] = 0x20;
    b[2] = 121;
    b[3] = DISPLAYID_USE_CASE_GENERIC;
    b[4] = 0;
    let mut at = 5;
    // Display Parameters（表 4-7、Block Revision 0、Image Size Multiplier 0 で 0.1 mm 単位）
    let mut p = [0u8; 32];
    p[0] = 0x21;
    p[1] = 0x00;
    p[2] = 0x1d;
    // 画面の大きさ：基本ブロックの DTD と同じく 96 DPI と見なした寸法（0.1 mm、最も近い値）
    let tenth_mm = |px: u32| (px * 254 + 48) / 96;
    p[3..5].copy_from_slice(&le16(tenth_mm(t.h_active))?);
    p[5..7].copy_from_slice(&le16(tenth_mm(t.v_active))?);
    // native の画素数（表 4-9）
    p[7..9].copy_from_slice(&le16(t.h_active)?);
    p[9..11].copy_from_slice(&le16(t.v_active)?);
    // Feature Support Flags（表 4-10）：Scan Orientation 0、色は CIE 1931 の (x, y)、bit 7 = 1（表示に
    // 組み込みのスピーカーは無い）
    p[11] = 0x80;
    // sRGB の原色と白色点（基本ブロックの byte 25〜34 と同じ色）：R (0.640, 0.330)、G (0.300, 0.600)、
    // B (0.150, 0.060)、白 (0.3127, 0.3290)。座標の 3 バイト（表 4-11）：x[7:0]、x[11:8] | y[3:0] << 4、
    // y[11:4]
    for (i, (x, y)) in [(640, 330), (300, 600), (150, 60)]
        .into_iter()
        .map(|(x, y)| (fraction12(x), fraction12(y)))
        .chain(core::iter::once((
            (3127 * 4096 + 5000) / 10_000,
            (3290 * 4096 + 5000) / 10_000,
        )))
        .enumerate()
    {
        let o = 12 + 3 * i;
        p[o] = (x & 0xff) as u8;
        p[o + 1] = (((x >> 8) & 0xf) | ((y & 0xf) << 4)) as u8;
        p[o + 2] = ((y >> 4) & 0xff) as u8;
    }
    // 輝度の 3 つの欄は「情報なし」の −0（IEEE 754 の半精度の 8000h、表 4-13）
    for o in [24, 26, 28] {
        p[o..o + 2].copy_from_slice(&0x8000u16.to_le_bytes());
    }
    // Native Color Depth 8 bpc（010b）、技術は言わない（表 4-14）。基本ブロックの byte 20 と同じ深さ
    p[30] = 0x02;
    // Native Gamma EOTF：(2.2 × 100) − 100 = 120（表 4-15）。基本ブロックの byte 23 と同じ
    p[31] = 120;
    b[at..at + p.len()].copy_from_slice(&p);
    at += p.len();
    // Type VII（表 4-17、Block Revision 1：byte 3 の bit 7 が好みの timing の印。§4.3 の注は、少なくとも
    // 一つの timing を好みと示すことを求め、Revision 2 ではこの bit が 4:2:0 の印に替わる。1 つの記述子は
    // 20 バイト、DSC pass-through の bit は 0）
    let mut d = [0u8; 23];
    d[0] = 0x22;
    d[1] = 0x01;
    d[2] = 20;
    let clk = t
        .pixel_khz
        .checked_sub(1)
        .filter(|c| *c < TYPE7_MAX_PIXEL_KHZ)
        .ok_or_else(|| format!("timing {t:?} does not fit a Type VII descriptor"))?;
    d[3..6].copy_from_slice(&clk.to_le_bytes()[..3]);
    // Timing Options：縦横比（表 4-18 の byte 3 の 3:0）、順次走査、mono、bit 7 は好みの timing
    let (w, h) = (t.h_active, t.v_active);
    d[6] = 0x80 | [
        (1, 1, 0x0),
        (5, 4, 0x1),
        (4, 3, 0x2),
        (15, 9, 0x3),
        (16, 9, 0x4),
        (16, 10, 0x5),
        (64, 27, 0x6),
        (256, 135, 0x7),
    ]
    .into_iter()
    .find(|(a, c, _)| w * c == h * a)
    .map_or(0x8, |(_, _, code)| code);
    let h_blank = t.h_front + t.h_sync + t.h_back;
    let v_blank = t.v_front + t.v_sync + t.v_back;
    d[7..9].copy_from_slice(&minus1(w)?);
    d[9..11].copy_from_slice(&minus1(h_blank)?);
    // front porch は 15 ビット（1..=32 768）、byte の bit 7 は極性
    if t.h_front > 0x8000 || t.v_front > 0x8000 {
        return Err(format!("timing {t:?} does not fit a Type VII descriptor"));
    }
    d[11..13].copy_from_slice(&minus1(t.h_front)?);
    d[12] |= if t.h_pos { 0x80 } else { 0 };
    d[13..15].copy_from_slice(&minus1(t.h_sync)?);
    d[15..17].copy_from_slice(&minus1(h)?);
    d[17..19].copy_from_slice(&minus1(v_blank)?);
    d[19..21].copy_from_slice(&minus1(t.v_front)?);
    d[20] |= if t.v_pos { 0x80 } else { 0 };
    d[21..23].copy_from_slice(&minus1(t.v_sync)?);
    b[at..at + d.len()].copy_from_slice(&d);
    // section の checksum は版の byte（1）から checksum の前（125）まで、EDID の checksum はブロック全体
    b[126] = checksum(&b[1..126]);
    b[127] = checksum(&b[..127]);
    Ok(b)
}

/// 試験用：表のある版（615.78.08）の接続口で、プロパティを与えないモニター。
#[cfg(test)]
pub(crate) fn default_monitor() -> Monitor {
    let caps = crate::connector::ConnectorCaps::for_version("615.78.08").expect("caps");
    Monitor::configured(&MonitorConfig::default(), &caps).expect("default monitor")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connector::{ConnectorCaps, NVKMS_TMDS_SINGLE_LINK_MAX_KHZ, TmdsLink};

    /// 表のある版の接続口（dual link）。
    fn dual() -> ConnectorCaps {
        let c = ConnectorCaps::for_version("615.78.08").expect("caps");
        assert_eq!(c.link, TmdsLink::Dual);
        c
    }

    /// single link の接続口（表から dual の定数が引けない版の答え）。
    fn single() -> ConnectorCaps {
        ConnectorCaps::from_facts(TmdsLink::Single, 1_190_000, 600_000)
    }

    fn sized(xres: u32, yres: u32, max_fps: u32) -> MonitorConfig {
        MonitorConfig {
            max_fps,
            xres,
            yres,
        }
    }

    /// detailed timing descriptor の (幅, 高さ, pixel clock kHz, 横 mm, 縦 mm)。
    fn decode(d: &[u8]) -> (u32, u32, u32, u32, u32) {
        let clk = u32::from(u16::from_le_bytes([d[0], d[1]])) * 10;
        let ha = u32::from(d[2]) | (u32::from(d[4] >> 4) << 8);
        let va = u32::from(d[5]) | (u32::from(d[7] >> 4) << 8);
        let hmm = u32::from(d[12]) | (u32::from(d[14] >> 4) << 8);
        let vmm = u32::from(d[13]) | (u32::from(d[14] & 0xf) << 8);
        (ha, va, clk, hmm, vmm)
    }

    /// ★ The default EDID is a valid 1.4 base block: header, checksum, the preferred timing decodes
    /// back to CEA 1080p60, and the refresh the vblank timer will use is 60 Hz.
    #[test]
    fn the_default_edid_is_valid_and_its_preferred_timing_round_trips() {
        let m = default_monitor();
        let e = m.edid().expect("edid");
        assert_eq!(&e[0..8], &[0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00]);
        assert_eq!(e.iter().fold(0u8, |a, b| a.wrapping_add(*b)), 0, "checksum");
        assert_eq!((e[18], e[19]), (1, 4));
        assert_eq!(e[20] & 0x80, 0x80, "digital");
        // DTD 1 at 54: 148.5 MHz, 1920 + 280, 1080 + 45
        assert_eq!(u16::from_le_bytes([e[54], e[55]]), 14850);
        assert_eq!(u32::from(e[56]) | (u32::from(e[58] >> 4) << 8), 1920);
        assert_eq!(u32::from(e[57]) | (u32::from(e[58] & 0xf) << 8), 280);
        assert_eq!(u32::from(e[59]) | (u32::from(e[61] >> 4) << 8), 1080);
        assert_eq!(u32::from(e[60]) | (u32::from(e[61] & 0xf) << 8), 45);
        assert_eq!(m.preferred.refresh_mhz(), 60_000);
        assert_eq!(&e[95..102], b"kayfabe");
    }

    /// CVT-RB sizes for common window sizes are ~60 Hz, fit a descriptor, and are refused out of range.
    #[test]
    fn cvt_rb_timings_are_about_60hz_and_bounded() {
        for (w, h) in [
            (1280, 720),
            (1920, 1080),
            (2560, 1440),
            (1366, 768),
            (3840, 2160),
        ] {
            let t = Timing::cvt_rb(w, h, 60).expect("cvt");
            let r = t.refresh_mhz();
            assert!((59_000..=61_000).contains(&r), "{w}x{h}: {r} mHz");
            assert!(dtd(&t).is_ok(), "{w}x{h} fits a DTD");
            assert_eq!(t.h_active, w & !7);
        }
        assert!(Timing::cvt_rb(8192, 8192, 60).is_none());
        assert!(Timing::cvt_rb(1920, 1080, 500).is_none());
        // 2560x1440@60 の reduced blanking：h 計 2720、v 計 1481、241.5 MHz
        let t = Timing::cvt_rb(2560, 1440, 60).unwrap();
        assert_eq!(
            (t.h_total(), t.v_total(), t.pixel_khz),
            (2720, 1481, 241_500)
        );
    }

    /// ★ 3c: a window becomes a monitor — clamped, CVT-RB (or CEA at 1080p60), fitted under the
    /// connector's limit at the same aspect ratio, with 1080p60 as the second mode and a valid
    /// checksum. single link の上限の下では 2560x1440 は縮み、dual link の上限の下では縮まない。
    #[test]
    fn a_window_becomes_a_monitor_fitted_under_the_connector() {
        let one = single().max_pixel_khz;
        let two = dual().max_pixel_khz;
        let m = Monitor::for_window(1600, 900, 0, one, 0);
        assert_eq!((m.preferred.h_active, m.preferred.v_active), (1600, 900));
        assert!((59_000..=61_000).contains(&m.preferred.refresh_mhz()));
        let e = m.edid().unwrap();
        assert_eq!(e.iter().fold(0u8, |a, b| a.wrapping_add(*b)), 0, "checksum");
        assert_eq!(
            u16::from_le_bytes([e[108], e[109]]),
            14850,
            "the second DTD is CEA 1080p60"
        );
        assert_eq!(
            Monitor::for_window(1920, 1080, 60_000, one, 0).preferred,
            Timing::cea_1080p60()
        );
        let d = Monitor::for_window(1920, 1080, 60_000, one, 0)
            .edid()
            .unwrap();
        assert_eq!(d[111], 0x10, "1080p60 preferred: no duplicate second DTD");
        // too small and too large are clamped; the refresh is clamped to the EDID's range
        let s = Monitor::for_window(100, 100, 240_000, one, 0);
        assert_eq!((s.preferred.h_active, s.preferred.v_active), (640, 480));
        assert!(s.preferred.refresh_mhz() <= 76_000);
        // single link: 2560x1440 does not fit 165 MHz — scaled down at 16:9 until it does
        let b = Monitor::for_window(2560, 1440, 60_000, one, 0);
        assert!(b.preferred.pixel_khz <= one, "{:?}", b.preferred);
        let (w, h) = (b.preferred.h_active, b.preferred.v_active);
        assert!(w < 2560 && h < 1440);
        let aspect = f64::from(w) / f64::from(h);
        assert!((aspect - 16.0 / 9.0).abs() < 0.02, "{w}x{h}");
        assert!(b.edid().is_ok());
        // dual link: 2560x1440 も 3840x2160 も 60 Hz でそのまま
        for (w, h) in [(2560, 1440), (3840, 2160)] {
            let m = Monitor::for_window(w, h, 60_000, two, 0);
            assert_eq!((m.preferred.h_active, m.preferred.v_active), (w, h));
            assert!((59_000..=61_000).contains(&m.preferred.refresh_mhz()));
            assert_eq!(m.max_pixel_khz, two);
            assert!(m.edid().is_ok());
        }
    }

    /// FNV-1a 64 of an EDID (the fingerprint the golden block below pins).
    fn fnv(e: &[u8]) -> u64 {
        e.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
        })
    }

    /// ★ プロパティを与えない時の EDID のバイト列。21・22 バイト目は 51 cm・29 cm（1920x1080 を 96 DPI
    /// と見なした寸法を cm に丸めた値）、81 バイト目は range limits の最大 pixel clock の 66（660 MHz：
    /// 接続口の上限 655 350 kHz を 10 MHz 単位に切り上げた値）。`xres=1920,yres=1080` も同じモニター。
    #[test]
    fn the_default_edid_is_the_golden_block() {
        const GOLDEN: [u8; EDID_BLOCK] = [
            0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00, 0x2c, 0xc2, 0x01, 0x00, 0x01, 0x00,
            0x00, 0x00, 0x27, 0x24, 0x01, 0x04, 0xa1, 0x33, 0x1d, 0x78, 0x06, 0xee, 0x91, 0xa3,
            0x54, 0x4c, 0x99, 0x26, 0x0f, 0x50, 0x54, 0x21, 0x08, 0x00, 0x81, 0x80, 0xa9, 0xc0,
            0xb3, 0x00, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x02, 0x3a,
            0x80, 0x18, 0x71, 0x38, 0x2d, 0x40, 0x58, 0x2c, 0x45, 0x00, 0xfc, 0x1d, 0x11, 0x00,
            0x00, 0x1e, 0x00, 0x00, 0x00, 0xfd, 0x00, 0x18, 0x4b, 0x0f, 0xa0, 0x42, 0x00, 0x0a,
            0x20, 0x20, 0x20, 0x20, 0x20, 0x20, 0x00, 0x00, 0x00, 0xfc, 0x00, 0x6b, 0x61, 0x79,
            0x66, 0x61, 0x62, 0x65, 0x0a, 0x20, 0x20, 0x20, 0x20, 0x20, 0x00, 0x00, 0x00, 0x10,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x34,
        ];
        let m = default_monitor();
        assert_eq!(m.preferred, Timing::cea_1080p60());
        assert_eq!(m.cap_hz, crate::pace::UNSET_CAP_HZ);
        assert_eq!(m.max_pixel_khz, 655_350);
        assert_eq!(m.edid().unwrap(), GOLDEN);
        assert_eq!(fnv(&GOLDEN), 0xf54c_d5f0_1829_32f9);
        assert_eq!(m.edid_fnv(), Some(fnv(&GOLDEN)), "the logged value");
        assert_eq!(
            Monitor::configured(&sized(1920, 1080, 0), &dual()).unwrap(),
            m,
            "xres=1920,yres=1080 is the default monitor"
        );
        // 表のある全部の版で同じモニター
        for v in [
            "580.65.06",
            "580.94.02",
            "580.159.04",
            "590.48.01",
            "595.91.07",
        ] {
            let c = ConnectorCaps::for_version(v).unwrap();
            assert_eq!(
                Monitor::configured(&MonitorConfig::default(), &c).unwrap(),
                m,
                "{v}"
            );
        }
    }

    /// ★ `xres=2560,yres=1440`：優先モードは 2560x1440@60 の CVT reduced blanking（241.5 MHz）で、
    /// dual link の接続口の上限に収まる。EDID の DTD・画面の大きさ・range limits・2 つ目のモード
    /// （CEA 1080p60）を読み戻す。
    #[test]
    fn a_2560x1440_monitor_is_authored_at_60hz_on_the_dual_link() {
        let m = Monitor::configured(&sized(2560, 1440, 0), &dual()).unwrap();
        assert_eq!(m.preferred, Timing::cvt_rb(2560, 1440, 60).unwrap());
        assert_eq!(m.preferred.pixel_khz, 241_500);
        assert!((59_000..=61_000).contains(&m.preferred.refresh_mhz()));
        assert_eq!(m.cap_hz, crate::pace::UNSET_CAP_HZ);
        let e = m.edid().unwrap();
        assert_eq!(e.iter().fold(0u8, |a, b| a.wrapping_add(*b)), 0, "checksum");
        assert_eq!(decode(&e[54..72]), (2560, 1440, 241_500, 677, 381));
        assert_eq!((e[21], e[22]), (68, 38), "cm");
        assert_eq!(&e[75..79], &[0xfd, 0, 24, 75], "range limits: 24..75 Hz");
        assert_eq!(e[81], 66, "range limits: 660 MHz");
        assert_eq!(
            decode(&e[108..126]),
            (1920, 1080, 148_500, 508, 285),
            "second DTD: CEA 1080p60"
        );
        // single link の接続口では断る（縮めない）
        let err = Monitor::configured(&sized(2560, 1440, 0), &single()).unwrap_err();
        assert!(
            err.contains("xres=2560 yres=1440") && err.contains("241500") && err.contains("165000"),
            "{err}"
        );
        // 上限 75 Hz では、収まる最も高い rate（75 Hz）
        let f = Monitor::configured(&sized(2560, 1440, 75), &dual()).unwrap();
        assert_eq!((f.preferred.h_active, f.preferred.v_active), (2560, 1440));
        assert!(
            (74_000..=75_000).contains(&f.preferred.refresh_mhz()),
            "{:?}",
            f.preferred
        );
        assert_eq!(f.edid().unwrap()[78], 75);
    }

    /// ★ 受けられない値は名前を付けて断る：片方だけ、`display=on` なし、8 の倍数でない幅、DTD で
    /// 表せない大きさ。二つとも 0 と、二つとも与えた範囲内の値は通る。
    #[test]
    fn the_size_properties_are_refused_by_name() {
        for (x, y, display, word) in [
            (2560, 0, true, "二つとも与えるか"),
            (0, 1440, true, "二つとも与えるか"),
            (2560, 1440, false, "display=on"),
            (1366, 768, true, "8 の倍数でない"),
            (4096, 1024, true, "detailed"),
            (512, 4096, true, "detailed"),
            (4096, 2160, true, "MAX_PIXELS"),
            (3848, 2160, true, "MAX_PIXELS"),
        ] {
            let e = sized(x, y, 0).check(display).unwrap_err();
            assert!(
                e.contains(&format!("xres={x}")) && e.contains(word),
                "{x}x{y}: {e}"
            );
            if display {
                assert!(Monitor::configured(&sized(x, y, 0), &dual()).is_err());
            }
        }
        for (x, y) in [(0, 0), (2560, 1440), (1280, 720), (3840, 2160), (1360, 768)] {
            assert_eq!(sized(x, y, 0).check(true), Ok(()), "{x}x{y}");
            let m = Monitor::configured(&sized(x, y, 0), &dual()).unwrap();
            let want = if (x, y) == (0, 0) {
                DEFAULT_SIZE
            } else {
                (x, y)
            };
            assert_eq!((m.preferred.h_active, m.preferred.v_active), want);
        }
        assert_eq!(MonitorConfig::default().check(false), Ok(()));
        // display-max-fps の断りは pace のまま
        assert!(
            sized(0, 0, 30)
                .check(false)
                .unwrap_err()
                .contains("display-max-fps=30")
        );
    }

    /// ★ Below a 60 Hz cap NO 60 Hz mode is listed — no established timing (bytes 35-37), no
    /// standard timing, no second CEA DTD — and the range maximum (byte 78) is the cap; the
    /// preferred mode runs at the cap. (Mutation: keeping the extras lets NVKMS validate a 60 Hz
    /// mode the tick then runs at 30.)
    #[test]
    fn a_cap_below_60_lists_no_60hz_mode() {
        let m = Monitor::configured(&sized(0, 0, 30), &dual()).unwrap();
        let e = m.edid().unwrap();
        assert_eq!(&e[35..38], &[0, 0, 0]);
        assert!(e[38..54].chunks(2).all(|c| c == [1, 1]), "{:?}", &e[38..54]);
        assert_eq!(&e[108..112], &[0, 0, 0, 0x10], "the dummy descriptor");
        assert_eq!(e[77], 24);
        assert_eq!(e[78], 30, "the range maximum is the cap");
        assert_eq!(e.iter().fold(0u8, |a, b| a.wrapping_add(*b)), 0, "checksum");
        assert_eq!((m.preferred.h_active, m.preferred.v_active), (1920, 1080));
        assert_eq!(m.preferred.pixel_khz, 68_250);
        assert_eq!(m.preferred.refresh_mhz(), 29_938);
        // the period the engine will derive from it (F5: logged in ns, 33 401 904)
        let ns = u64::from(m.preferred.h_total()) * u64::from(m.preferred.v_total()) * 1_000_000
            / u64::from(m.preferred.pixel_khz);
        assert_eq!(ns, 33_401_904);
        // at a 60 Hz cap they are all there, and the preferred mode is CEA 1080p60
        let s = Monitor::configured(&sized(0, 0, 60), &dual()).unwrap();
        let e = s.edid().unwrap();
        assert_eq!(s.preferred, Timing::cea_1080p60());
        assert_eq!(&e[35..37], &[0x21, 0x08]);
        assert_eq!(e[78], 60);
        let mut g = default_monitor().edid().unwrap();
        g[78] = 60;
        g[127] = g[127].wrapping_add(15);
        assert_eq!(
            e, g,
            "only the range maximum and the checksum differ from the default"
        );
        assert_eq!(
            Monitor::configured(&sized(0, 0, 50), &dual())
                .unwrap()
                .preferred
                .pixel_khz,
            115_000
        );
    }

    /// ★ Above 60 Hz the RATE yields, never the size: under a single link's 165 MHz, 1920x1080 asked
    /// at 75 Hz is 71 Hz at 164 750 kHz (72 would be 167 250); 2560x1440 at 75 Hz fits no rate above
    /// 60, so it shrinks at 60 Hz. dual link の上限の下では、1920x1080 も 2560x1440 も 75 Hz のまま。
    #[test]
    fn above_60hz_the_rate_yields_not_the_size() {
        let one = single().max_pixel_khz;
        assert_eq!(one, NVKMS_TMDS_SINGLE_LINK_MAX_KHZ);
        assert_eq!(Timing::cvt_rb(1920, 1080, 71).unwrap().pixel_khz, 164_750);
        assert_eq!(Timing::cvt_rb(1920, 1080, 72).unwrap().pixel_khz, 167_250);
        for (mhz, cfg) in [(75_000, 0), (144_000, 0), (0, 75), (120_000, 72)] {
            let m = Monitor::for_window(1920, 1080, mhz, one, cfg);
            assert_eq!(
                (m.preferred.h_active, m.preferred.v_active),
                (1920, 1080),
                "{mhz} {cfg}"
            );
            assert_eq!(m.preferred.pixel_khz, 164_750, "{mhz} {cfg}");
            assert!((70_000..72_000).contains(&m.preferred.refresh_mhz()));
        }
        let b = Monitor::for_window(2560, 1440, 75_000, one, 0);
        assert_eq!(b, Monitor::for_window(2560, 1440, 60_000, one, 0));
        assert!(b.preferred.h_active < 2560);
        // a small window keeps its rate
        let s = Monitor::for_window(1280, 720, 75_000, one, 0);
        assert_eq!((s.preferred.h_active, s.preferred.v_active), (1280, 720));
        assert!((74_000..76_000).contains(&s.preferred.refresh_mhz()));
        let two = dual().max_pixel_khz;
        for (w, h) in [(1920, 1080), (2560, 1440)] {
            let m = Monitor::for_window(w, h, 75_000, two, 0);
            assert_eq!((m.preferred.h_active, m.preferred.v_active), (w, h));
            assert!(
                (74_000..76_000).contains(&m.preferred.refresh_mhz()),
                "{w}x{h}"
            );
        }
    }

    /// ★ Every EDID kayfabe authors honours its cap: swept over every property value and host rate
    /// at a few sizes and both links — the preferred mode runs at most at the cap, under the pixel
    /// clock, every DTD's refresh is at most the cap (the 1.01 tolerance NVKMS applies is not leaned
    /// on), the range maximum IS the cap and the checksum holds.
    #[test]
    fn every_authored_edid_honours_its_cap() {
        let dtd_mhz = |d: &[u8]| -> Option<u64> {
            let clk = u64::from(u16::from_le_bytes([d[0], d[1]])) * 10;
            if clk == 0 {
                return None;
            }
            let ha = u64::from(d[2]) | (u64::from(d[4] >> 4) << 8);
            let hb = u64::from(d[3]) | (u64::from(d[4] & 0xf) << 8);
            let va = u64::from(d[5]) | (u64::from(d[7] >> 4) << 8);
            let vb = u64::from(d[6]) | (u64::from(d[7] & 0xf) << 8);
            Some(clk * 1_000_000 / ((ha + hb) * (va + vb)))
        };
        let mut cfgs = vec![0];
        cfgs.extend(24..=75);
        for limit in [single().max_pixel_khz, dual().max_pixel_khz] {
            for &cfg in &cfgs {
                let cap = crate::pace::cap_hz(cfg);
                for host in [
                    0u32, 24_000, 30_000, 50_000, 59_940, 60_000, 75_000, 120_000, 240_000,
                ] {
                    for (w, h) in [(1920, 1080), (1280, 720), (2560, 1440), (640, 480)] {
                        let m = Monitor::for_window(w, h, host, limit, cfg);
                        let e = m.edid().unwrap();
                        let what = format!("limit {limit} cfg {cfg} host {host} {w}x{h}");
                        assert_eq!(e.iter().fold(0u8, |a, b| a.wrapping_add(*b)), 0, "{what}");
                        assert_eq!(u32::from(e[78]), cap, "{what}");
                        assert!(m.preferred.pixel_khz <= limit, "{what}");
                        // ⊘ only the HIGH end is the cap's: CVT's 250 kHz clock step puts a small
                        // mode asked at 24 Hz below 24 (640x480 at 23.45), and NVKMS keeps an
                        // EDID-listed mode against its own range anyway
                        // (`ogkm-580: nvkms-modepool.c:1472-1490`)
                        let r = m.preferred.refresh_mhz();
                        assert!(r > 23_000 && r <= u64::from(cap) * 1000, "{what}: {r}");
                        for at in [54, 108] {
                            if let Some(mhz) = dtd_mhz(&e[at..at + 18]) {
                                assert!(
                                    mhz <= u64::from(cap) * 1000,
                                    "{what}: DTD at {at} {mhz} mHz"
                                );
                            }
                        }
                        if cap < 60 {
                            assert_eq!(&e[35..38], &[0, 0, 0], "{what}");
                        }
                    }
                }
            }
        }
    }

    /// ★ 画面の大きさ（21・22 バイト目）は、cm に丸めてから 1..=255 に切る：横 965 画素以上でも
    /// 25 cm に張り付かない。
    #[test]
    fn the_screen_size_bytes_are_whole_centimetres() {
        for (w, h, cm) in [
            (640, 480, (17, 13)),
            (1920, 1080, (51, 29)),
            (2560, 1440, (68, 38)),
            (3840, 2160, (102, 57)),
        ] {
            let m = Monitor::for_window(w, h, 60_000, dual().max_pixel_khz, 0);
            let e = m.edid().unwrap();
            assert_eq!((e[21], e[22]), cm, "{w}x{h}");
        }
    }
}
