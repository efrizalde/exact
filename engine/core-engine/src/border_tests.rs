use super::*;

/// A host paints a border by the core's resolved row: a side in a written colour paints
/// its exact width and colours, a side the core leaves to a role is the scene's text
/// colour role beside the paint (refused where a platform carries no role), and a box
/// with no painted side and no selected paint paints nothing.
#[test]
fn a_border_paints_the_cores_side_and_its_role() {
    let style = ComputedStyle::default();
    let mut sides = exact_scene::Sides::default();
    let mut border = BorderPaint::default();
    border.widths[3] = 1.001f32.to_bits();
    border.colours[3] = (0x336699ff, 0x112233ff);
    let painted = paint::<true>(&mut sides, 7, border, &style, None, false, false);
    let painted = painted.unwrap().unwrap();
    let left = (painted.left, painted.left_light, painted.left_dark);
    assert_eq!((painted.node, left), (7, (1.001, 0x336699ff, 0x112233ff)));
    border.roles = 1 << 3;
    let role = paint::<true>(&mut sides, 7, border, &style, None, false, false);
    #[cfg(any(target_os = "ios", exact_no_scene_colours))]
    assert_eq!(
        role.err().as_deref(),
        Some("border needs a scene colour role")
    );
    #[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
    {
        use exact_scene::{ColourRole, ColourRoles, Side};
        assert_eq!(role.unwrap().map(|p| p.left), Some(1.001));
        let roles = ColourRoles::of(&sides).get(&7).map(|(r, _)| r.left);
        assert_eq!(roles, Some(ColourRole::CanvasText));
    }
    let none = paint::<true>(
        &mut sides,
        7,
        BorderPaint::default(),
        &style,
        None,
        false,
        false,
    );
    assert!(none.unwrap().is_none());
}
