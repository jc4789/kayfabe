use kf_disp::connector::ConnectorCaps;
use kf_disp::edid::{Monitor, MonitorConfig, Timing};
fn main() {
    let caps = ConnectorCaps::for_version("615.78.08").unwrap();
    println!("caps {:?}", caps);
    for (fps, x, y) in [(0,0,0),(0,2560,1440),(75,2560,1440),(165,2560,1440),(240,2560,1440),(280,2560,1440),(270,2560,1440),(144,0,0),(240,0,0),(360,0,0),(437,0,0),(438,0,0),(600,0,0),(30,0,0),(120,3840,2160)] {
        let cfg = MonitorConfig { max_fps: fps, xres: x, yres: y };
        match Monitor::configured(&cfg, &caps) {
            Ok(m) => {
                let e = m.edid().unwrap();
                let b = m.base_timing().unwrap();
                println!("{fps} {x}x{y}: pref {:?} {} mHz | base {}x{} {} kHz {} mHz | len {} fnv {:016x}", m.preferred, m.preferred.refresh_mhz(), b.h_active, b.v_active, b.pixel_khz, b.refresh_mhz(), e.len(), m.edid_fnv().unwrap());
                std::fs::write(format!("/tmp/claude-1000/-home-julia--claude-spares-spare-AumaNq/6c1c2bfa-7d53-4457-94c6-8d8b9f45f205/scratchpad/edid_{fps}_{x}x{y}.bin"), &e).unwrap();
            }
            Err(e) => println!("{fps} {x}x{y}: ERR {e}"),
        }
    }
    let t = Timing::cvt_rb2(2560,1440,60).unwrap(); println!("rb2 1440p60 {:?} {}", t, t.refresh_mhz());
}
