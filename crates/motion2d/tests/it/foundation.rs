//! Cross-module behaviour of the Stage 1A foundation: time, geom, color and keyframe working together.

use luigi_motion2d::color::Rgba;
use luigi_motion2d::geom::{Mat3, Vec2};
use luigi_motion2d::keyframe::{Keyframe, Value, evaluate};
use luigi_motion2d::time::{FrameRate, TICKS_PER_SECOND, Tick, parse_timecode};

fn scalar(v: Option<Value>) -> f64 {
    match v {
        Some(Value::Scalar(s)) => s,
        other => panic!("expected a scalar, got {other:?}"),
    }
}

#[test]
fn frame_times_round_trip_through_ticks() {
    for rate in FrameRate::COMMON {
        for frame in [0, 1, 7, 100, 1_000] {
            assert_eq!(rate.frame_at(rate.tick_of(frame)), frame, "{rate:?} frame {frame}");
        }
        assert!(rate.frame_duration() > Tick::ZERO);
    }
}

#[test]
fn linear_keyframes_interpolate_between_their_keys_on_frame_times() {
    let rate = FrameRate::FPS_24;
    let keys = [Keyframe::new(rate.tick_of(0), Value::Scalar(0.0)), Keyframe::new(rate.tick_of(24), Value::Scalar(100.0))];
    let start = scalar(evaluate(&keys, rate.tick_of(0), false));
    let mid = scalar(evaluate(&keys, rate.tick_of(12), false));
    let end = scalar(evaluate(&keys, rate.tick_of(24), false));
    assert!(start < mid && mid < end, "{start} < {mid} < {end}");
    // Outside the keyed range the value is held at the nearest key.
    assert_eq!(scalar(evaluate(&keys, Tick(-TICKS_PER_SECOND), false)), start);
    assert_eq!(scalar(evaluate(&keys, Tick(10 * TICKS_PER_SECOND), false)), end);
}

#[test]
fn hold_keyframes_keep_their_value_until_the_next_key() {
    let keys = [Keyframe::new(Tick::ZERO, Value::Scalar(5.0)).hold(), Keyframe::new(Tick(TICKS_PER_SECOND), Value::Scalar(9.0))];
    let before_next = scalar(evaluate(&keys, Tick(TICKS_PER_SECOND - 1), false));
    let at_next = scalar(evaluate(&keys, Tick(TICKS_PER_SECOND), false));
    assert_eq!(before_next, 5.0);
    assert!(at_next > before_next);
}

#[test]
fn eased_keyframes_start_slower_than_linear_ones() {
    let t = |s: f64| Tick::from_seconds_f64(s);
    let linear = [Keyframe::new(t(0.0), Value::Scalar(0.0)), Keyframe::new(t(1.0), Value::Scalar(100.0))];
    let eased = [Keyframe::new(t(0.0), Value::Scalar(0.0)).eased(), Keyframe::new(t(1.0), Value::Scalar(100.0)).eased()];
    let l = scalar(evaluate(&linear, t(0.1), false));
    let e = scalar(evaluate(&eased, t(0.1), false));
    assert!(e < l, "easy ease {e} should lag linear {l} near the start");
}

#[test]
fn color_values_interpolate_between_hex_colours() {
    let (Some(a), Some(b)) = (Rgba::from_hex("#000000"), Rgba::from_hex("#ffffff")) else {
        panic!("valid hex colours must parse");
    };
    let key = |t: i64, c: Rgba| Keyframe::new(Tick(t), Value::Color([f64::from(c.r), f64::from(c.g), f64::from(c.b), f64::from(c.a)]));
    let keys = [key(0, a), key(TICKS_PER_SECOND, b)];
    let Some(Value::Color(mid)) = evaluate(&keys, Tick(TICKS_PER_SECOND / 2), false) else {
        panic!("a colour track evaluates to a colour");
    };
    assert!(mid[0] > 0.0 && mid[0] < 1.0, "mid red {}", mid[0]);
    assert!((mid[3] - 1.0).abs() < 1e-9, "alpha stays opaque");
    assert_eq!(Rgba::from_hex("not a colour"), None);
}

#[test]
fn keyframes_survive_a_json_round_trip() {
    let keys = vec![Keyframe::new(Tick::ZERO, Value::Vec2([0.0, 10.0])).eased(), Keyframe::new(Tick(TICKS_PER_SECOND), Value::Vec2([50.0, -4.0])).hold()];
    let json = serde_json::to_string(&keys).expect("keyframes serialize");
    let back: Vec<Keyframe> = serde_json::from_str(&json).expect("keyframes deserialize");
    assert_eq!(back.len(), keys.len());
    for (a, b) in keys.iter().zip(&back) {
        assert_eq!(a.time, b.time);
        assert_eq!(a.value, b.value);
        assert_eq!(a.in_interp, b.in_interp);
        assert_eq!(a.out_interp, b.out_interp);
    }
}

#[test]
fn layer_transform_matrices_invert_back_to_the_original_point() {
    let m = Mat3::translate(Vec2 { x: 30.0, y: -12.0 }) * Mat3::rotate_deg(37.0) * Mat3::scale(Vec2 { x: 2.0, y: 0.5 });
    let p = Vec2 { x: 4.0, y: 9.0 };
    let moved = m.apply(p);
    assert!(moved != p);
    let Some(inv) = m.inverse() else {
        panic!("a translate-rotate-scale matrix is invertible");
    };
    let back = inv.apply(moved);
    assert!((back.x - p.x).abs() < 1e-9 && (back.y - p.y).abs() < 1e-9, "{back:?} vs {p:?}");
}

#[test]
fn hostile_time_input_is_clamped_or_rejected_without_panicking() {
    for s in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e300, -1e300] {
        let t = Tick::from_seconds_f64(s);
        assert!(t >= Tick::MIN && t <= Tick::MAX, "{s} gave {t:?}");
    }
    for text in ["", "::::", "99:99:99:99:99", "abc", "-", "1:2:3:4:5:6:7:8", "9999999999999999999999"] {
        let _ = parse_timecode(text, FrameRate::FPS_30, false, 0);
    }
}
