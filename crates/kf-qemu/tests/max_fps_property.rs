//! ★ `display-max-fps` (`docs/design/V3_DISPLAY.md` §8.16, `OWNER_RULINGS.md` §M): the property is
//! refused BY NAME at realize — before anything is opened, so these run with no GPU — when it is set
//! without the display, below 24 Hz, or above 75 Hz (owner decision D3). `Device::realize` is called
//! for real: a realize that skipped `Config::check` would go on to open `/dev` and fail on something
//! else, and the assertion on the property's name would fail (that is the mutation it catches).
//!
//! `xres`・`yres` も同じ所で断る：片方だけ、`display=on` なし、8 の倍数でない幅、DTD で表せない大きさ、
//! コンソールの最大のフレームを超える画素数。
//! 接続口の上限を超える大きさは、ゲストのドライバーの版を決めた後で断る（`kf_rm::display::monitors`
//! の試験が受け持つ）。

use kf_qemu::device::{Config, Device};

fn config(display: bool, display_max_fps: u32) -> Config {
    Config {
        gpu_minor: 0,
        fb_mb: 64,
        bar1_bytes: 256 << 20,
        bar2_bytes: 32 << 20,
        guest_driver: None,
        display,
        x11_dispsw: false,
        display_broker: false,
        display_broker_vram: kf_broker::gpucopy::VramMode::default(),
        gop: false,
        gop_efi: None,
        display_max_fps,
        xres: 0,
        yres: 0,
        gpu_uuid: None,
        vm_id: None,
        pci_devfn: 0,
        channel_budget: 0,
    }
}

fn refused(c: &Config) -> String {
    match Device::realize(c) {
        Ok(_) => panic!("realize accepted {c:?}"),
        Err(e) => e,
    }
}

#[test]
fn realize_refuses_the_property_by_name() {
    for (display, fps, word) in [
        (false, 30, "needs display=on"),
        (true, 23, "below 24 Hz"),
        (true, 76, "above 75 Hz"),
        (true, 240, "above 75 Hz"),
    ] {
        let e = refused(&config(display, fps));
        assert!(
            e.contains(&format!("display-max-fps={fps}")) && e.contains(word),
            "display={display} display-max-fps={fps}: {e}"
        );
    }
    // the broker's own rule moved into the same check, unchanged
    let mut c = config(false, 0);
    c.display_broker = true;
    assert!(refused(&c).contains("display-broker needs display=on"));
}

#[test]
fn config_check_accepts_every_value_in_range_and_unset() {
    for fps in [0, 24, 30, 50, 60, 75] {
        assert_eq!(config(true, fps).check(), Ok(()), "{fps}");
    }
    assert_eq!(config(false, 0).check(), Ok(()), "unset needs no display");
}

#[test]
fn realize_refuses_the_size_properties_by_name() {
    for (display, x, y, word) in [
        (true, 2560, 0, "二つとも与えるか"),
        (true, 0, 1440, "二つとも与えるか"),
        (false, 2560, 1440, "display=on"),
        (true, 1366, 768, "8 の倍数でない"),
        (true, 4096, 1024, "detailed"),
        (true, 4096, 2160, "MAX_PIXELS"),
    ] {
        let mut c = config(display, 0);
        (c.xres, c.yres) = (x, y);
        let e = refused(&c);
        assert!(
            e.contains(&format!("xres={x}")) && e.contains(word),
            "display={display} xres={x} yres={y}: {e}"
        );
    }
    for (x, y) in [(0, 0), (2560, 1440), (3840, 2160)] {
        let mut c = config(true, 0);
        (c.xres, c.yres) = (x, y);
        assert_eq!(c.check(), Ok(()), "{x}x{y}");
    }
}

/// ★ realize が読むのと同じ `kf_rm::display::monitors`：`xres=2560,yres=1440` は表のある版で
/// 2560x1440@60 になり、Config の `monitor()` がプロパティをそのまま渡す。
#[test]
fn the_configured_size_reaches_the_monitor() {
    let mut c = config(true, 0);
    (c.xres, c.yres) = (2560, 1440);
    let table = kf_abi::versions::table_for(kf_abi::versions::BENCH_DRIVER).expect("bench");
    let m = kf_rm::display::monitors(&c.monitor(), table)
        .expect("monitor")
        .remove(0);
    assert_eq!((m.preferred.h_active, m.preferred.v_active), (2560, 1440));
    assert_eq!(m.preferred.pixel_khz, 241_500);
    let d = kf_rm::display::monitors(&config(true, 0).monitor(), table)
        .expect("monitor")
        .remove(0);
    assert_eq!((d.preferred.h_active, d.preferred.v_active), (1920, 1080));
}
