//! Curved mouse strokes: corners are rounded for a mouse only, and only when asked.

use super::*;
use crate::brush::Smoothing;

fn brush(mouse_curve: bool, amount: f32) -> BrushSettings {
    BrushSettings {
        size: 6.0,
        smoothing: Smoothing { amount, mouse_curve, catch_up_on_end: true, ..Default::default() },
        ..BrushSettings::default()
    }
}

/// A right-angle drag: right along y = 0, then down x = 40.
fn corner(pen: bool) -> Vec<StrokePoint> {
    [(0.0, 0.0), (40.0, 0.0), (40.0, 40.0)]
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| StrokePoint { pressure_present: pen, time: i as f64 * 200.0, ..StrokePoint::new(x, y, 1.0) })
        .collect()
}

fn centres(b: &BrushSettings, pts: &[StrokePoint], chunk: usize) -> Vec<(f64, f64)> {
    let mut s = dynamics::DabGenerator::new(b, 1.0);
    let (mut dabs, mut dual) = (Vec::new(), Vec::new());
    for part in pts.chunks(chunk) {
        s.push(part, &mut dabs, &mut dual);
    }
    s.finish(&mut dabs, &mut dual);
    dabs.iter().map(|d| (d.center.x, d.center.y)).collect()
}

/// How close the stroke comes to the corner itself.
fn corner_gap(dabs: &[(f64, f64)]) -> f64 {
    dabs.iter().map(|&(x, y)| (x - 40.0).hypot(y)).fold(f64::INFINITY, f64::min)
}

#[test]
fn a_mouse_corner_is_rounded_and_both_ends_are_kept() {
    let sharp = centres(&brush(false, 0.01), &corner(false), 1);
    let round = centres(&brush(true, 0.01), &corner(false), 1);
    assert!(corner_gap(&sharp) < 1.0, "{}", corner_gap(&sharp));
    assert!(corner_gap(&round) > 4.0, "{}", corner_gap(&round));
    let (first, last) = (round[0], round[round.len() - 1]);
    assert!(first.0.hypot(first.1) < 1.0, "{first:?}");
    assert!((last.0 - 40.0).hypot(last.1 - 40.0) < 2.0, "{last:?}");
}

#[test]
fn a_pen_stroke_is_never_curved() {
    assert_eq!(centres(&brush(true, 0.3), &corner(true), 1), centres(&brush(false, 0.3), &corner(true), 1));
}

#[test]
fn no_stabilizer_means_no_curve() {
    assert_eq!(centres(&brush(true, 0.0), &corner(false), 1), centres(&brush(false, 0.0), &corner(false), 1));
}

#[test]
fn chunking_does_not_change_the_curve() {
    let b = brush(true, 0.3);
    assert_eq!(centres(&b, &corner(false), 1), centres(&b, &corner(false), 3));
}

#[test]
fn a_held_mouse_reaches_the_pointer() {
    let b = brush(true, 0.01);
    let mut s = dynamics::DabGenerator::new(&b, 1.0);
    let (mut dabs, mut dual) = (Vec::new(), Vec::new());
    let mut pts = corner(false);
    s.push(&pts, &mut dabs, &mut dual);
    assert!(s.wants_time());
    let mut held = pts.pop().unwrap();
    held.time += 200.0;
    s.push(&[held], &mut dabs, &mut dual);
    assert!(!s.wants_time());
    let last = dabs[dabs.len() - 1].center;
    assert!((last.x - 40.0).hypot(last.y - 40.0) < 2.0, "{last:?}");
}
