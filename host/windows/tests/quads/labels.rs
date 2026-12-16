//! The same authored frames are replayed on the CPU and on a D3D11 target.
use exact_windows::{Frame, Host, Quad};

pub fn frames(mut check: impl FnMut(&Frame, &[Quad])) {
    let clipped = r##"component App:
  view:
    column(width=137, height=53, background-color="#665544", position="relative", overflow="hidden"):
      text("Wg ?🦊", position="absolute", left=-7, top=-11, font-size=32, color="#ffd432")
      text("word wrap over a line", position="absolute", left=18, top=19, width=103, text-align="right", color="#44ffff")
      box(position="absolute", left=14, top=4, width=8, height=12, border-radius=3, background-color="#883344")
"##;
    let mut ascii = String::new();
    for (i, ch) in ('!'..='~').enumerate() {
        if i % 12 == 0 {
            ascii.push(' ');
        }
        ascii.push(ch);
    }
    let strike = format!("component App:\n  view:\n    text({ascii:?}, width=340, font-size=16)\n");
    for (source, path) in [
        (include_str!("../../../../apps/hello/app.contract"), "/"),
        (include_str!("../tally.contract"), "/"),
        (include_str!("../reading-list.contract"), "/read/navigation"),
        (clipped, "/"),
        (strike.as_str(), "/"),
    ] {
        let plan = contract::compile(source).unwrap();
        for size in [(361, 267), (640, 480)] {
            let host = Host::boot(plan.clone(), path, (), (), size).unwrap();
            let expected = host.stage();
            let mut batch = Vec::new();
            let out = host.stage_static_layers::<true>(Vec::new(), &mut batch);
            assert!(!batch.is_empty(), "uploaded the CPU image for {source}");
            assert_eq!(out.frame.pixels.capacity(), 0);
            if source == strike {
                let indices = batch.iter().filter_map(|q| q.glyph);
                assert!(indices.eq(1..=94), "expected every non-space character");
            }
            assert_eq!(out.controls, expected.controls);
            assert!(expected.frame.pixels.iter().any(|&p| p != 0xffffffff));
            check(&expected.frame, &batch);
        }
    }
}
