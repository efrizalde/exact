//! The last three constructs that needed degrade: a virtualized
//! list with `scroll-start="end"`, percentage insets inside its
//! rows, and a textarea's decoration spans. All three admit
//! plainly now, and each paints or places as authored.

use super::*;

fn plan() -> Plan {
    contract::compile(
        "decoration file color=\"#0160bd\" background-color=\"rgba(1, 105, 204, 0.10)\"\n\
         component App\n\
         \x20 state rows = range(80)\n\
         \x20 state draft = \"see @file.txt now\"\n\
         \x20 derive marks = TextDecorations(value=draft, spans=[TextDecorationSpan(name=\"file\", start=4, end=13)])\n\
         \x20 action editDraft(v: string)\n\
         \x20   draft = v\n\
         \x20 action grow\n\
         \x20   rows = range(90)\n\
         \x20 view\n\
         \x20   column\n\
         \x20     list virtualized=true listStyle=\"none\" width=\"100%\" height=200 \
         estimated-item-height=40 scroll-start=\"end\" scrollFollowEnd=true testId=\"list\"\n\
         \x20       for i in rows key=i\n\
         \x20         view width=\"100%\" padding-top=\"10%\" testId=`row-${i}`\n\
         \x20           view height=40\n\
         \x20             text `row ${i}`\n\
         \x20     textarea value=draft decorations=marks input=editDraft testId=\"composer\" \
         aria-label=\"Message\" height=60\n\
         \x20     button press=grow testId=\"grow\" height=32\n\
         \x20       text \"Grow\"\n",
    )
    .unwrap()
}

fn settle(display: &mut Display) {
    let mut show = |frame: Frame, _pixels: (u32, u32)| Ok(frame);
    for _ in 0..4 {
        display.dispatch(Input::Expose, &mut show).unwrap();
        display.dispatch(Input::Tick, &mut show).unwrap();
    }
}

#[test]
fn end_list_percentage_insets_and_decorations() {
    let program = Program::admit_with(plan(), "/", false).expect("plan admits plainly");
    let mut display = Display::open(&program, (400, 480), 96, || {}).unwrap();
    settle(&mut display);

    // The list opens at its end: the offset is the whole
    // scrollable range, the last row is mounted, the first is
    // not, and the mounted row's height carries its percentage
    // inset resolved against the list's width (10% of 400 = 40
    // over the 40px body).
    let painted = display.host.presented().expect("frame presented");
    let [scroller] = painted.scrollers.as_slice() else {
        panic!("one scroller, got {:?}", painted.scrollers);
    };
    assert_eq!(
        scroller.offset,
        (scroller.content - scroller.port.h as f32).max(0.0),
        "list opens at its end"
    );
    assert!(display.host.find("row-0").is_none(), "first row unmounted");
    let last = display.host.find("row-79").expect("last row mounted");
    let row = display.host.snapshot().item(last).unwrap().node;
    assert_eq!(row.height, 80.0, "row height includes the resolved inset");

    // The decoration span paints: its background wash and its
    // coloured text are both in the frame.
    let pixels = &painted.frame.pixels;
    assert!(pixels.contains(&0xffe5_f0fa), "span background painted");
    assert!(pixels.contains(&0xff01_60bd), "span text colour painted");
    let composer = display.host.find("composer").expect("composer field");
    let spans = &display.host.companion().nodes[&composer].decorations;
    assert_eq!(spans.len(), 1, "one decoration span resolved");
    assert_eq!((spans[0].start, spans[0].end), (4, 13));

    // Growth while sitting at the end is followed: ten more
    // rows land and the list stays at its end.
    let grow = display.host.find("grow").expect("grow button");
    let rect = display
        .host
        .presented()
        .and_then(|painted| {
            painted
                .controls
                .iter()
                .find(|control| control.node == grow)
                .map(|control| control.rect)
        })
        .expect("grow button painted");
    let mut show = |frame: Frame, _pixels: (u32, u32)| Ok(frame);
    display
        .dispatch(Input::Down(rect.x + 4, rect.y + 4), &mut show)
        .unwrap();
    display
        .dispatch(Input::Up(rect.x + 4, rect.y + 4), &mut show)
        .unwrap();
    settle(&mut display);
    assert!(
        display.host.find("row-89").is_some(),
        "new last row mounted after growth"
    );
    let painted = display.host.presented().expect("frame presented");
    let [scroller] = painted.scrollers.as_slice() else {
        panic!("one scroller, got {:?}", painted.scrollers);
    };
    assert_eq!(
        scroller.offset,
        (scroller.content - scroller.port.h as f32).max(0.0),
        "list follows growth at its end"
    );
}

