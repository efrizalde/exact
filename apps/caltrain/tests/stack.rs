//! Compare card motion to placements captured from the original stack surface.

use caltrain::stack::{Card, Focus};
use std::time::Duration;

fn near(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 0.0005, "{actual} vs {expected}");
}

#[test]
fn changing_selection_in_flight_preserves_velocity() {
    let mut card = Card::new(3);
    let initial = card.placement([560., 460.], [560., 92.]).unwrap();
    near(initial.depth, -138.);
    near(initial.homography[5], 71.26667);
    card.retarget(Some(3), 92., true, Focus::None);
    assert!(card.advance(Duration::from_millis(150)));
    let opening = card.placement([560., 460.], [560., 92.]).unwrap();
    near(opening.depth, -116.16852);
    near(opening.homography[5], 141.06952);
    assert!(!card.advance(Duration::from_millis(1850)));
    card.retarget(Some(3), 92., true, Focus::This);
    assert!(card.advance(Duration::from_millis(75)));
    near(
        card.placement([560., 460.], [560., 92.]).unwrap().depth,
        -67.17451,
    );

    card.retarget(Some(3), 92., true, Focus::Other);
    assert!(card.advance(Duration::from_millis(62)));
    for (width, skew, left) in [(560., 0.06254451, 12.631313), (320., 0.03573972, 7.21788)] {
        let p = card.placement([width, 460.], [width, 92.]).unwrap();
        near(p.depth, -61.883232);
        let expected = [
            1.0133722,
            skew,
            left,
            0.,
            1.0446068,
            176.32262,
            0.,
            0.00022337325,
            1.058484,
        ];
        near(92. * p.homography[7], 92. * expected[7]);
        for (actual, expected) in p.homography.into_iter().zip(expected) {
            near(actual, expected);
        }
    }
    assert!(!card.advance(Duration::from_millis(1963)));
    let settled = card.placement([560., 460.], [560., 92.]).unwrap();
    near(settled.depth, -101.99996);
    near(settled.opacity, 0.82);
    card.retarget(Some(1), 92., true, Focus::None);
    assert!(card.advance(Duration::from_millis(150)));
    near(
        card.placement([560., 460.], [560., 92.]).unwrap().depth,
        -60.762768,
    );
}

#[test]
fn a_departure_leaves_room_for_the_next_card() {
    let mut card = Card::new(6);
    let visible = |card: &Card| card.placement([320., 460.], [320., 92.]);
    let settle = Duration::from_secs(2);
    assert!(visible(&card).is_none());
    card.retarget(Some(6), 92., true, Focus::None);
    assert!(!card.advance(settle));
    near(visible(&card).unwrap().depth, -204.);
    card.retarget(None, 92., true, Focus::None);
    assert!(card.advance(Duration::from_millis(150)));
    let fading = visible(&card).unwrap();
    assert!((0.0..1.0).contains(&fading.opacity));
    assert!(!card.advance(settle));
    assert!(visible(&card).is_none());
    card.retarget(Some(0), 92., false, Focus::None);
    assert!(!card.advance(settle));
    near(visible(&card).unwrap().depth, 0.);
    card.retarget(Some(7), 92., true, Focus::This);
    assert!(!card.advance(settle));
    assert!(visible(&card).is_none());
}

#[test]
fn seeded_focused_card_stays_inside_the_linux_canvas() {
    let mut card = Card::new(0);
    let canvas = [320., 460.];
    let size = [320., 116.];
    card.retarget(Some(0), size[1], true, Focus::This);
    assert!(!card.advance(Duration::from_secs(2)));

    let inside = |m: [f32; 9]| {
        [0., size[0]].into_iter().all(|x| {
            [0., size[1]].into_iter().all(|y| {
                let d = m[6] * x + m[7] * y + m[8];
                (0..2).all(|i| {
                    let j = 3 * i;
                    let p = (m[j] * x + m[j + 1] * y + m[j + 2]) / d;
                    (3.999..=canvas[i] - 3.999).contains(&p)
                })
            })
        })
    };
    let raw = card.placement(canvas, size).unwrap();
    assert!(!inside(raw.homography));
    let fitted = card.fitted(canvas, size).unwrap();
    assert!(inside(fitted.homography));
    near(fitted.depth, raw.depth);
    assert!(card.fitted([8., 460.], size).is_none());
}
