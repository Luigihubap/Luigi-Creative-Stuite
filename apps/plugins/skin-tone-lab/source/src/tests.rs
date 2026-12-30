use super::*;

fn params(extra: &str, x: u32, y: u32, cw: u32, ch: u32) -> String {
    format!("{{{extra}\"_image\":{{\"x\":{x},\"y\":{y},\"width\":1,\"height\":1,\"overlap\":40,\"canvasWidth\":{cw},\"canvasHeight\":{ch},\"mode\":\"rgb\",\"depth\":8,\"alpha\":true,\"channels\":4}}}}")
}

fn run(px: &mut [f32], w: usize, h: usize, extra: &str) -> i32 {
    process(px, w, h, 4, true, 8, &params(extra, 0, 0, w as u32, h as u32))
}

fn flat(w: usize, h: usize, c: [f32; 3]) -> Vec<f32> {
    (0..w * h).flat_map(|_| [c[0], c[1], c[2], 1.0]).collect()
}

const SKIN: [f32; 3] = [0.55, 0.34, 0.25];
const CUSTOM: &str = "\"preset\":\"Custom\",";

fn avg(px: &[f32]) -> [f32; 3] {
    let n = (px.len() / 4) as f32;
    let mut s = [0.0; 3];
    for p in px.chunks(4) {
        for k in 0..3 {
            s[k] += p[k];
        }
    }
    [s[0] / n, s[1] / n, s[2] / n]
}

#[test]
fn manifest_is_valid_and_every_parameter_is_read() {
    let m: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    assert_eq!(m["id"], "org.luigi.skin-tone-lab");
    let params = m["params"].as_object().unwrap();
    assert!(params.len() <= 64);
    let src = include_str!("lib.rs");
    for k in params.keys() {
        assert!(src.contains(&format!("\"{k}\"")), "parameter {k} is declared but never read");
    }
    for (k, v) in params {
        if v["type"] == "number" {
            let (lo, hi, d) = (v["min"].as_f64().unwrap(), v["max"].as_f64().unwrap(), v["default"].as_f64().unwrap());
            assert!(lo <= d && d <= hi, "{k} default out of range");
        }
    }
}

#[test]
fn neutral_custom_preset_changes_nothing() {
    let mut px = flat(24, 24, SKIN);
    for (i, p) in px.chunks_mut(4).enumerate() {
        p[0] += ((i * 7) % 13) as f32 * 0.004;
    }
    let before = px.clone();
    assert_eq!(run(&mut px, 24, 24, CUSTOM), 0);
    for (a, b) in px.iter().zip(&before) {
        assert!((a - b).abs() < 2e-3, "{a} vs {b}");
    }
}

#[test]
fn strength_zero_and_before_view_leave_pixels_alone() {
    let mut px = flat(16, 16, SKIN);
    let before = px.clone();
    run(&mut px, 16, 16, "\"strength\":0,");
    assert_eq!(px, before);
    run(&mut px, 16, 16, "\"view\":\"Before only\",\"warmth\":100,");
    assert_eq!(px, before);
}

#[test]
fn colour_controls_move_the_right_way() {
    let base = avg(&{ let mut p = flat(24, 24, SKIN); run(&mut p, 24, 24, CUSTOM); p });
    let t = |extra: &str| { let mut p = flat(24, 24, SKIN); run(&mut p, 24, 24, &format!("{CUSTOM}{extra}")); avg(&p) };
    let warm = t("\"warmth\":100,");
    assert!(warm[0] / warm[2] > base[0] / base[2] * 1.1, "warmth raises red/blue");
    let cool = t("\"warmth\":-100,");
    assert!(cool[0] / cool[2] < base[0] / base[2], "negative warmth cools");
    let red = t("\"redness\":100,");
    assert!(red[0] - red[1] > base[0] - base[1] + 0.02, "redness raises red over green");
    let gold = t("\"golden\":100,");
    assert!(gold[2] < base[2] - 0.01 && gold[1] / gold[0] > base[1] / base[0], "golden: yellower");
    let light = t("\"lightness\":100,");
    let dark = t("\"lightness\":-100,");
    assert!(luma(light) > luma(base) + 0.03 && luma(dark) < luma(base) - 0.03);
    let sat = t("\"saturation\":100,");
    assert!(sat[0] - sat[2] > base[0] - base[2] + 0.03);
    let hue = t("\"hueShift\":100,");
    assert!(hue[1] / hue[0] > base[1] / base[0] + 0.02, "positive hue shift moves toward yellow");
    assert!((luma(hue) - luma(base)).abs() < 0.02, "hue shift keeps lightness");
}

#[test]
fn shadows_highlights_contrast_act_on_the_right_tones() {
    let dark = [0.20, 0.11, 0.08];
    let bright = [0.85, 0.62, 0.50];
    let one = |c: [f32; 3], extra: &str| { let mut p = flat(20, 20, c); run(&mut p, 20, 20, &format!("{CUSTOM}{extra}")); luma(avg(&p)) };
    assert!(one(dark, "\"shadowDepth\":100,") < one(dark, "") - 0.01, "deeper shadows");
    assert!(one(dark, "\"shadowDepth\":-100,") > one(dark, "") + 0.01, "lifted shadows");
    assert!((one(bright, "\"shadowDepth\":100,") - one(bright, "")).abs() < 0.005, "shadow control leaves lights alone");
    assert!(one(bright, "\"highlights\":100,") > one(bright, "") + 0.015, "brighter highlights");
    assert!(one(bright, "\"contrast\":100,") > one(bright, "") && one(dark, "\"contrast\":100,") < one(dark, ""));
    let sw = |c: [f32; 3], v: &str| { let mut p = flat(20, 20, c); run(&mut p, 20, 20, &format!("{CUSTOM}\"shadowWarmth\":{v},")); avg(&p) };
    let (w, k) = (sw(dark, "100"), sw(dark, "-100"));
    assert!(w[0] / w[2] > k[0] / k[2] * 1.3, "warm vs cool shadows");
}

#[test]
fn oil_finish_controls_work() {
    // texture and grain add variation; sheen lifts the lights; blend melts strokes
    let mut a = flat(96, 96, SKIN);
    run(&mut a, 96, 96, CUSTOM);
    let mut b = flat(96, 96, SKIN);
    run(&mut b, 96, 96, &format!("{CUSTOM}\"brushTexture\":100,"));
    let sd = |p: &[f32]| { let m = luma(avg(p)); (p.chunks(4).map(|q| (luma([q[0], q[1], q[2]]) - m).powi(2)).sum::<f32>() / (p.len() / 4) as f32).sqrt() };
    assert!(sd(&a) < 1e-4 && sd(&b) > 0.005, "brush texture adds stroke variation");
    let mut g = flat(96, 96, SKIN);
    run(&mut g, 96, 96, &format!("{CUSTOM}\"canvasGrain\":100,"));
    assert!(sd(&g) > 0.003, "canvas grain adds weave");
    let hl = [0.85, 0.62, 0.50];
    let mut s0 = flat(16, 16, hl);
    run(&mut s0, 16, 16, CUSTOM);
    let mut s1 = flat(16, 16, hl);
    run(&mut s1, 16, 16, &format!("{CUSTOM}\"oilSheen\":100,"));
    assert!(luma(avg(&s1)) > luma(avg(&s0)) + 0.01, "sheen glazes the lights");
    // blend: a hard stroke edge between two skin tones gets softer
    let edge = |extra: &str| {
        let mut p: Vec<f32> = (0..40 * 40).flat_map(|i| if i % 40 < 20 { [0.45, 0.28, 0.2, 1.0] } else { [0.62, 0.4, 0.3, 1.0] }).collect();
        run(&mut p, 40, 40, &format!("{CUSTOM}\"detailKeep\":0,{extra}"));
        (p[(20 * 40 + 22) * 4] - p[(20 * 40 + 17) * 4]).abs()
    };
    assert!(edge("\"oilBlend\":100,\"detailRadius\":4,") < edge("") * 0.9, "paint blending softens the stroke edge");
}

#[test]
fn tone_family_changes_hue_and_keeps_lightness() {
    let mut base = flat(16, 16, SKIN);
    run(&mut base, 16, 16, CUSTOM);
    for fam in ["Rosy", "Peach", "Golden", "Olive", "Caramel", "Chestnut", "Mahogany"] {
        let mut p = flat(16, 16, SKIN);
        run(&mut p, 16, 16, &format!("{CUSTOM}\"toneFamily\":\"{fam}\",\"toneAmount\":100,"));
        let (a, b) = (avg(&base), avg(&p));
        assert!((luma(a) - luma(b)).abs() < 0.03, "{fam} keeps lightness: {} {}", luma(a), luma(b));
        assert!((a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs() > 0.004 || fam == "Peach", "{fam} changes colour");
    }
    let mut g = flat(16, 16, SKIN);
    run(&mut g, 16, 16, &format!("{CUSTOM}\"toneFamily\":\"Golden\",\"toneAmount\":100,"));
    let mut m = flat(16, 16, SKIN);
    run(&mut m, 16, 16, &format!("{CUSTOM}\"toneFamily\":\"Mahogany\",\"toneAmount\":100,"));
    assert!(avg(&g)[1] / avg(&g)[0] > avg(&m)[1] / avg(&m)[0], "golden is yellower than mahogany");
}

#[test]
fn detail_is_preserved_and_adjustable() {
    let (w, h) = (48, 48);
    let mut p = flat(w, h, SKIN);
    for (i, q) in p.chunks_mut(4).enumerate() {
        let n = (((i * 2654435761usize) >> 7) % 100) as f32 / 100.0 - 0.5;
        q[0] += n * 0.08;
        q[1] += n * 0.06;
        q[2] += n * 0.05;
    }
    let sd = |p: &[f32]| { let m = luma(avg(p)); (p.chunks(4).map(|q| (luma([q[0], q[1], q[2]]) - m).powi(2)).sum::<f32>() / (p.len() / 4) as f32).sqrt() };
    let s0 = sd(&p);
    let mut keep = p.clone();
    run(&mut keep, w, h, &format!("{CUSTOM}\"lightness\":40,\"warmth\":60,\"detailKeep\":100,"));
    let mut lose = p.clone();
    run(&mut lose, w, h, &format!("{CUSTOM}\"lightness\":40,\"warmth\":60,\"detailKeep\":0,"));
    let mut more = p.clone();
    run(&mut more, w, h, &format!("{CUSTOM}\"detailKeep\":150,"));
    assert!(sd(&keep) > s0 * 0.9, "texture kept: {} of {}", sd(&keep), s0);
    assert!(sd(&lose) < s0 * 0.35, "texture removed on request: {} of {}", sd(&lose), s0);
    assert!(sd(&more) > s0 * 1.3, "texture boosted");
}

#[test]
fn skin_detection_separates_skin_from_the_rest() {
    let mk = MaskCfg { hue: 20.0, range: 30.0, dark: 0.10, bright: 0.92, vivid: 0.55 };
    let m = |r: f32, g: f32, b: f32| skin_mask(r / 255.0, g / 255.0, b / 255.0, &mk);
    for (name, c) in [("deep shadow", (62, 32, 22)), ("deep mid", (110, 62, 42)), ("deep light", (170, 100, 70)), ("warm brown", (140, 82, 55)), ("medium", (200, 140, 105)), ("light", (232, 190, 160)), ("cheek", (150, 70, 55))] {
        assert!(m(c.0 as f32, c.1 as f32, c.2 as f32) > 0.6, "{name} should be skin");
    }
    for (name, c) in [("white blouse", (235, 238, 250)), ("blue", (60, 120, 200)), ("red bead", (200, 30, 50)), ("orange scarf", (240, 170, 30)), ("yellow", (230, 210, 40)), ("teal", (30, 160, 150)), ("black hair", (30, 22, 18)), ("green", (60, 160, 70)), ("grey", (128, 128, 128))] {
        assert!(m(c.0 as f32, c.1 as f32, c.2 as f32) < 0.2, "{name} should not be skin");
    }
}

#[test]
fn skin_only_protects_other_colours_and_off_treats_everything() {
    let (w, h) = (40, 20);
    let mut p: Vec<f32> = (0..w * h).flat_map(|i| if i % w < 20 { [0.55, 0.34, 0.25, 1.0] } else { [0.20, 0.35, 0.80, 1.0] }).collect();
    let before = p.clone();
    run(&mut p, w, h, &format!("{CUSTOM}\"warmth\":100,\"redness\":100,\"edgeSoftness\":0,"));
    let blue = (10 * w + 35) * 4;
    assert_eq!(&p[blue..blue + 3], &before[blue..blue + 3], "blue cloth untouched");
    assert!(p[(10 * w + 5) * 4] != before[(10 * w + 5) * 4], "skin treated");
    let mut q = before.clone();
    run(&mut q, w, h, &format!("{CUSTOM}\"warmth\":100,\"skinOnly\":false,"));
    assert!(q[blue] != before[blue], "with auto-detect off the cloth is treated too");
}

#[test]
fn alpha_is_untouched_and_transparent_pixels_are_skipped() {
    let mut p = flat(12, 12, SKIN);
    for (i, q) in p.chunks_mut(4).enumerate() {
        q[3] = if i < 12 { 0.0 } else { 0.8 };
    }
    let before = p.clone();
    run(&mut p, 12, 12, "\"warmth\":100,\"strength\":100,");
    for (i, (a, b)) in p.chunks(4).zip(before.chunks(4)).enumerate() {
        assert_eq!(a[3], b[3], "alpha");
        if i < 12 {
            assert_eq!(a, b, "transparent pixel");
        }
    }
}

#[test]
fn strength_scales_the_treatment_linearly() {
    let full = { let mut p = flat(16, 16, SKIN); run(&mut p, 16, 16, "\"preset\":\"Warm Portrait\","); avg(&p) };
    let half = { let mut p = flat(16, 16, SKIN); run(&mut p, 16, 16, "\"preset\":\"Warm Portrait\",\"strength\":50,"); avg(&p) };
    for k in 0..3 {
        assert!((half[k] - (SKIN[k] + full[k]) / 2.0).abs() < 2e-3, "channel {k}");
    }
}

#[test]
fn presets_are_distinct() {
    let one = |name: &str| { let mut p = flat(16, 16, SKIN); run(&mut p, 16, 16, &format!("\"preset\":\"{name}\",")); avg(&p) };
    let all = ["Natural Oil", "Warm Portrait", "Rich Deep Skin", "Classic Oil"].map(one);
    for i in 0..4 {
        for j in i + 1..4 {
            let d: f32 = (0..3).map(|k| (all[i][k] - all[j][k]).abs()).sum();
            assert!(d > 0.005, "presets {i} and {j} look the same");
        }
    }
}

#[test]
fn views_work() {
    let (w, h) = (40, 10);
    let mut p = flat(w, h, SKIN);
    let before = p.clone();
    process(&mut p, w, h, 4, true, 8, &params("\"view\":\"Before and after split\",\"splitPosition\":50,\"warmth\":100,", 0, 0, 40, 10));
    assert_eq!(&p[(5 * w + 3) * 4..(5 * w + 3) * 4 + 3], &before[(5 * w + 3) * 4..(5 * w + 3) * 4 + 3], "left of the split is the original");
    assert_ne!(p[(5 * w + 35) * 4], before[(5 * w + 35) * 4], "right of the split is treated");
    let mut m = flat(w, h, SKIN);
    run(&mut m, w, h, "\"view\":\"Skin mask preview\",");
    assert!(m[(5 * w + 5) * 4 + 1] > before[(5 * w + 5) * 4 + 1] + 0.3, "skin shows the mask tint");
}

#[test]
fn bands_match_whole_image_so_no_seams() {
    // A band with the manifest's 40 px overlap must equal the same pixels of a whole-image run.
    let (w, h) = (80usize, 300usize);
    let mut img = flat(w, h, SKIN);
    for (i, q) in img.chunks_mut(4).enumerate() {
        let (x, y) = (i % w, i / w);
        q[0] += (((x * 7 + y * 13) % 17) as f32 - 8.0) * 0.004 + (y as f32 / h as f32) * 0.2;
        q[1] += (((x * 3 + y * 5) % 11) as f32 - 5.0) * 0.003;
    }
    let extra = "\"preset\":\"Classic Oil\",\"detailRadius\":10,\"oilBlend\":60,\"brushTexture\":50,\"canvasGrain\":50,";
    let mut whole = img.clone();
    process(&mut whole, w, h, 4, true, 8, &params(extra, 0, 0, w as u32, h as u32));
    let (inner0, inner1, ov) = (100usize, 200usize, 40usize);
    let (b0, b1) = (inner0 - ov, inner1 + ov);
    let mut band = img[b0 * w * 4..b1 * w * 4].to_vec();
    process(&mut band, w, b1 - b0, 4, true, 8, &params(extra, 0, b0 as u32, w as u32, h as u32));
    for y in inner0..inner1 {
        for x in 0..w * 4 {
            let a = whole[y * w * 4 + x];
            let b = band[(y - b0) * w * 4 + x];
            assert!((a - b).abs() < 1e-4, "seam at row {y}: {a} vs {b}");
        }
    }
}

#[test]
fn abi_rejects_bad_input_without_panicking() {
    let json = params("", 0, 0, 4, 4);
    let mut px = vec![0.5f32; 4 * 4 * 3];
    // CMYK (mode 4) is refused, grayscale too
    let fmt = |mode: u32, alpha: u32| 8 | alpha << 8 | mode << 16;
    unsafe {
        assert_eq!(pc_filter(px.as_mut_ptr(), (px.len() * 4) as u32, 4, 4, 3, fmt(4, 0), json.as_ptr(), json.len() as u32), 2);
        assert_eq!(pc_filter(px.as_mut_ptr(), 12, 4, 4, 3, fmt(3, 0), json.as_ptr(), json.len() as u32), 1);
        assert_eq!(pc_filter(px.as_mut_ptr(), (px.len() * 4) as u32, 4, 4, 3, fmt(3, 0), json.as_ptr(), json.len() as u32), 0);
        assert_eq!(pc_filter(px.as_mut_ptr(), (px.len() * 4) as u32, 4, 4, 3, fmt(3, 0), b"\xff\xfe".as_ptr(), 2), 3);
    }
    // garbage parameters fall back to defaults
    let mut q = vec![0.5f32; 16 * 4];
    assert_eq!(process(&mut q, 4, 4, 4, true, 8, "not json"), 0);
}

#[test]
fn dialog_defaults_are_neutral_so_reset_shows_the_original() {
    // The manifest defaults, exactly as a freshly opened (or Reset) dialog sends them, change nothing.
    let m: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    let mut p = serde_json::Map::new();
    for (k, v) in m["params"].as_object().unwrap() {
        p.insert(k.clone(), v["default"].clone());
    }
    let json = serde_json::to_string(&p).unwrap();
    let mut px: Vec<f32> = (0..32 * 32).flat_map(|i| [0.3 + (i % 9) as f32 * 0.03, 0.2 + (i % 5) as f32 * 0.02, 0.15, 1.0]).collect();
    let before = px.clone();
    assert_eq!(process(&mut px, 32, 32, 4, true, 8, &json), 0);
    for (a, b) in px.iter().zip(&before) {
        assert!((a - b).abs() < 2e-3, "default dialog values must not change the image: {a} vs {b}");
    }
    assert_eq!(m["params"]["preset"]["default"], "Custom");
}
