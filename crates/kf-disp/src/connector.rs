//! ★ 仮想の接続口（DVI-D、SOR `i`）がゲストへ申告する TMDS の link の種類と、そこから決まる pixel
//! clock の上限。
//!
//! 上限は、kayfabe がゲストへ申告している値だけから決める：capability の頁の head の `PCLK_MAX` と
//! SOR の `TMDS_MAX`（`crate::caps`）、`OR_GET_INFO` と `DFP_GET_INFO` で答える link の種類。ゲストの
//! NVKMS は、この上限を `GET_PCLK_LIMIT` の答えと EDID の range limits で受け取る。EDID の detailed
//! timing descriptor が表せる pixel clock（[`crate::edid::DTD_MAX_PIXEL_KHZ`]）は接続口の上限ではなく
//! 記述子の上限で、それを超えるモードは DisplayID の Type VII の timing で申告する（`crate::edid`）。
//!
//! ゲストの NVKMS（615.78.08）が dual link の DVI のモードに課す検査は、head の上限
//! （`nvkms-evo.c:9851`）だけである。DVI の規格の 2 x 165 MHz（`TMDS_DUAL_LINK_PCLK_MAX`、
//! `nvkms-dpy.c:59`）は `maxPixelClockKHz` に入るが（`nvkms-dpy.c:1026-1028`。KAPI は
//! `allowDVISpecPClkOverride` を立てない、`nvkms-kapi.c` の `GetDynamicDisplayInfo`）、その値は
//! 答えに載るだけで、モードの検査には使われない。

use crate::layout::Layouts;

/// 接続口の TMDS の link の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TmdsLink {
    /// single link：`OR_GET_INFO` の protocol は `SOR_SINGLE_TMDS_A`、`DFP_GET_INFO` の LINK は
    /// `SINGLE`。
    Single,
    /// dual link：protocol は `SOR_DUAL_TMDS`、LINK は `DUAL`。NVKMS は、single link の上限を超える
    /// モードで protocol を `SOR_DUAL_TMDS` に替え、それ以外を `SOR_SINGLE_TMDS_A` で出す
    /// （`nvkms-evo.c:6765-6779`）。
    Dual,
}

impl TmdsLink {
    /// ゲストのドライバーの版の表に、dual link の答えに要る二つの定数
    /// （`NV0073_CTRL_SPECIFIC_OR_PROTOCOL_SOR_DUAL_TMDS`・`NV0073_CTRL_DFP_FLAGS_LINK_DUAL`）が両方ある
    /// 時は dual link、どちらかが無い時は single link。`OR_GET_INFO`・`DFP_GET_INFO`・上限は、どれも
    /// この関数の答えを読む。
    #[must_use]
    pub fn of(l: &Layouts) -> TmdsLink {
        let has = |n: &str| l.konst(n).is_some();
        if has("NV0073_CTRL_SPECIFIC_OR_PROTOCOL_SOR_DUAL_TMDS")
            && has("NV0073_CTRL_DFP_FLAGS_LINK_DUAL")
        {
            TmdsLink::Dual
        } else {
            TmdsLink::Single
        }
    }
}

/// HDMI でない TMDS の dpy に、NVKMS が決め打ちする single link の pixel clock の上限（kHz）。
/// `TMDS_SINGLE_LINK_PCLK_MAX`（ogkm `src/nvidia-modeset/src/nvkms-dpy.c:58`）が
/// `maxSingleLinkPixelClockKHz` になり（同 :1030）、protocol が `SOR_SINGLE_TMDS_A/B` の時は、これを
/// 超えるモードを `GetDfpProtocol` が断る（`nvkms-evo.c:6765-6778`）。single link の接続口が、ゲストの
/// 断るモードを EDID に載せないための値。
pub const NVKMS_TMDS_SINGLE_LINK_MAX_KHZ: u32 = 165_000;

/// 接続口の申告。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectorCaps {
    /// link の種類。
    pub link: TmdsLink,
    /// pixel clock の上限（kHz）。`GET_PCLK_LIMIT` の答えと、モニターの EDID の range limits になる。
    pub max_pixel_khz: u32,
}

impl ConnectorCaps {
    /// ゲストのドライバーの版 `version` の表（layouts・classes・regs）から作る。
    ///
    /// # Errors
    /// その版の表が無い時と、表に要る値が無い時。名前を付けて断る。
    pub fn for_version(version: &str) -> Result<ConnectorCaps, String> {
        let l = crate::layout::for_version(version)
            .ok_or_else(|| format!("no derived display layouts for driver {version}"))?;
        let classes = crate::class::for_version(version)
            .ok_or_else(|| format!("no derived display classes for driver {version}"))?;
        let regs = crate::regs::table_for(version)
            .ok_or_else(|| format!("no derived display registers for driver {version}"))?;
        let head = crate::caps::head_pclk_max_khz(regs)
            .map_err(|e| format!("driver {version}: head pixel clock: {}", e.0))?;
        let tmds = crate::caps::tmds_max_khz(classes)
            .map_err(|e| format!("driver {version}: SOR TMDS clock: {}", e.0))?;
        Ok(ConnectorCaps::from_facts(TmdsLink::of(l), head, tmds))
    }

    /// link の種類、頁が head に書く pixel clock の上限 `head_khz`、SOR に書く TMDS clock の上限
    /// `tmds_khz` から上限を決める：
    /// - link が運べる pixel clock：dual link は `tmds_khz` の 2 倍（NVKMS が SOR の上限から dual link
    ///   の上限を出す式、`nvkms-dpy.c:1032-1036`）、single link は `tmds_khz` と
    ///   [`NVKMS_TMDS_SINGLE_LINK_MAX_KHZ`] の小さい方。
    /// - head の上限（NVKMS は、これを超えるモードを断る、`nvkms-evo.c:9851`）。
    ///
    /// この二つの小さい方。
    #[must_use]
    pub fn from_facts(link: TmdsLink, head_khz: u32, tmds_khz: u32) -> ConnectorCaps {
        let link_khz = match link {
            TmdsLink::Dual => tmds_khz.saturating_mul(2),
            TmdsLink::Single => tmds_khz.min(NVKMS_TMDS_SINGLE_LINK_MAX_KHZ),
        };
        ConnectorCaps {
            link,
            max_pixel_khz: link_khz.min(head_khz),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 表のある全部の版：二つの定数があるので dual link。上限は頁の head（1.19 GHz）と SOR の 2 倍
    /// （1.2 GHz）の小さい方の 1.19 GHz で、DTD の上限（655.35 MHz）に縛られない。
    #[test]
    fn every_derived_version_is_dual_link_at_the_head_limit() {
        for v in [
            "580.65.06",
            "580.94.02",
            "580.159.04",
            "590.48.01",
            "595.91.07",
            "615.78.08",
        ] {
            let c = ConnectorCaps::for_version(v).expect(v);
            assert_eq!(c.link, TmdsLink::Dual, "{v}");
            assert_eq!(c.max_pixel_khz, 1_190_000, "{v}");
            let regs = crate::regs::table_for(v).unwrap();
            assert_eq!(crate::caps::head_pclk_max_khz(regs), Ok(1_190_000), "{v}");
            let classes = crate::class::for_version(v).unwrap();
            assert_eq!(crate::caps::tmds_max_khz(classes), Ok(600_000), "{v}");
        }
        assert!(ConnectorCaps::for_version("1.2.3").is_err());
    }

    /// 二つの定数のどちらかが無い表は single link で、上限は NVKMS の single link の上限。
    #[test]
    fn a_table_without_either_dual_constant_is_single_link() {
        let tsv = include_str!("../data/layouts-615.78.08.tsv");
        for drop in [
            "NV0073_CTRL_SPECIFIC_OR_PROTOCOL_SOR_DUAL_TMDS",
            "NV0073_CTRL_DFP_FLAGS_LINK_DUAL",
        ] {
            let cut: String = tsv
                .lines()
                .filter(|l| !l.contains(&format!("\t{drop}\t")))
                .map(|l| format!("{l}\n"))
                .collect();
            assert_ne!(cut.len(), tsv.len(), "{drop} is in the table");
            let l = Layouts::parse(&cut);
            assert_eq!(TmdsLink::of(&l), TmdsLink::Single, "{drop}");
            let c = ConnectorCaps::from_facts(TmdsLink::of(&l), 1_190_000, 600_000);
            assert_eq!(c.max_pixel_khz, NVKMS_TMDS_SINGLE_LINK_MAX_KHZ);
        }
        // 頁の値が小さければ、そちらが上限になる
        assert_eq!(
            ConnectorCaps::from_facts(TmdsLink::Dual, 300_000, 600_000).max_pixel_khz,
            300_000
        );
        assert_eq!(
            ConnectorCaps::from_facts(TmdsLink::Dual, 1_190_000, 120_000).max_pixel_khz,
            240_000
        );
        assert_eq!(
            ConnectorCaps::from_facts(TmdsLink::Single, 1_190_000, 100_000).max_pixel_khz,
            100_000
        );
    }
}
