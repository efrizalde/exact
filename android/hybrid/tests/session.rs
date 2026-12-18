use exact_android::{launch_urls, FixedMeasure, Session};
use exact_engine_api::{SafeAreaInsets, Viewport};
use exact_scene::flag;

mod wire;

const LIST_APP: &str = r##"
type Row = {
  id: string,
  title: string,
}

source fetchRows() -> Row[200]:
  url "http://127.0.0.1:8787/rows"

component App:
  resource rows = fetchRows() as shape Row[200] else empty()
  state taps = 0

  action bump:
    taps = taps + 1

  view:
    column width="100%" height="100%" background-color="#ffffff":
      button press=bump testId="bump-btn":
        text `Taps: ${taps}` testId="tap-count"
      list virtualized=true flex=1 min-height=0 width="100%" estimated-item-height=48 testId="main-list":
        for row in rows key=row.id:
          column width="100%" height=48 padding=8 testId=`row-${row.id}`:
            text row.title font-size=14 color="#0f172a"
"##;

fn compile_plan(source: &str) -> Vec<u8> {
    contract::compile(source)
        .expect("compile contract")
        .encode()
}

fn read_u32(bytes: &[u8], off: &mut usize) -> u32 {
    let v = u32::from_le_bytes(bytes[*off..*off + 4].try_into().unwrap());
    *off += 4;
    v
}

fn read_u64(bytes: &[u8], off: &mut usize) -> u64 {
    let v = u64::from_le_bytes(bytes[*off..*off + 8].try_into().unwrap());
    *off += 8;
    v
}

#[test]
fn single_line_labels_select_android_typography_without_a_font_or_line_height() {
    for style in [r#"white-space="nowrap""#, "line-clamp=1"] {
        let source = format!("component App:\n  view:\n    text \"a label\" {style}\n");
        assert!(
            exact_core_link::plan_uses_android_typography(&contract::compile(&source).unwrap()),
            "{style}"
        );
    }
}

#[cfg(exact_typography)]
#[test]
fn line_limits_set_the_frame_and_keep_the_full_label() {
    let source = r#"component App:
  view:
    column:
      text "A line with enough words to wrap over several rows." width=160 font-size=16 line-height="24px" white-space="nowrap" text-overflow="ellipsis" overflow="hidden" testId="nowrap"
      text "A line with enough words to wrap over several rows." width=160 font-size=16 line-height="24px" testId="normal"
      text "A line with enough words to wrap over several rows." width=160 font-size=16 line-height="24px" line-clamp=1 testId="clamp"
      text "A line with enough words to wrap over several rows." width=160 font-size=16 line-height="24px" line-clamp=2 text-overflow="ellipsis" testId="two"
      text "A line with enough words to wrap over several rows." width=160 font-size=16 line-height="24px" white-space="nowrap" overflow="hidden" testId="clip"
"#;
    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session = Session::boot(
        &compile_plan(source),
        1,
        viewport,
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = wire::Mirror::default();
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());
    for (id, height, flags, lines) in [
        ("nowrap", 24.0, 0xc0, 1),
        ("normal", 72.0, 0, 0),
        ("clamp", 24.0, 0xc0, 1),
        ("two", 48.0, 0x80, 2),
        ("clip", 24.0, 0x40, 1),
    ] {
        let node = &mirror.nodes[&mirror.by_test_id(id).unwrap()];
        assert_eq!(&node.frame[2..], &[160.0, height], "{id}");
        assert_eq!(node.text_flags & 0xc0, flags, "{id}");
        assert_eq!(node.max_lines, lines, "{id}");
        assert_eq!(
            node.text,
            "A line with enough words to wrap over several rows."
        );
    }
}

#[cfg(exact_typography)]
#[test]
fn single_line_labels_shrink_next_to_an_icon() {
    let source = r#"component App:
  view:
    row width=200:
      view width=40 height=24 flex-shrink=0
      text "A line with enough words to wrap over several rows." font-size=16 line-height="24px" line-clamp=1 testId="title"
"#;
    let mut session = Session::boot(
        &compile_plan(source),
        1,
        exact_engine_api::DEFAULT_VIEWPORT,
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = wire::Mirror::default();
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());
    let title = &mirror.nodes[&mirror.by_test_id("title").unwrap()];
    assert_eq!(title.frame, [40.0, 0.0, 160.0, 24.0]);
    assert_eq!(title.text_flags & 0xc0, 0xc0);
}

#[test]
fn boots_preloads_delivers_and_publishes_incremental_deltas() {
    let plan = compile_plan(LIST_APP);
    let urls = launch_urls(&plan, "/");
    assert_eq!(urls, vec!["http://127.0.0.1:8787/rows".to_string()]);

    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();

    let whole = session
        .take_and_acknowledge_delta()
        .expect("initial whole snapshot")
        .to_vec();
    let mut off = 0;
    let rev1 = read_u64(&whole, &mut off);
    let _gen1 = read_u32(&whole, &mut off);
    assert_eq!(whole[off], 1, "first revision is whole");
    assert!(rev1 >= 1);

    let reqs = session.take_http_requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].url, "http://127.0.0.1:8787/rows");

    let rows: Vec<String> = (1..=120)
        .map(|i| format!(r#"{{"id":"r-{i}","title":"Item #{i}"}}"#))
        .collect();
    let body = format!("[{}]", rows.join(",")).into_bytes();
    assert!(session.complete_http(
        reqs[0].id,
        200,
        vec![("content-type".into(), "application/json".into())],
        body,
        10,
    ));

    let after_http = session
        .take_and_acknowledge_delta()
        .expect("delta after HTTP reply")
        .to_vec();
    let mut off = 0;
    let rev2 = read_u64(&after_http, &mut off);
    let _gen2 = read_u32(&after_http, &mut off);
    assert_eq!(after_http[off], 0, "second revision is incremental delta");
    assert!(rev2 > rev1);

    let list_id = session
        .roots()
        .iter()
        .copied()
        .find_map(|root| find_scroll(session.snapshot(), root))
        .expect("virtualized list mounted");
    assert!(session.scroll(list_id, 1.0, 15));
    let _ = session.take_and_acknowledge_delta();
    let quiet = session.quiet_interval(list_id);
    assert!(
        quiet.is_some_and(|(lo, hi)| lo < hi),
        "virtualized list exposes non-empty quiet scroll interval: {quiet:?}"
    );

    assert!(session.scroll(list_id, 1200.0, 20));
    let scrolled = session
        .take_and_acknowledge_delta()
        .expect("delta after scroll beyond quiet interval");
    assert_eq!(scrolled[12], 0, "scroll produces incremental delta");
}

fn find_scroll(snap: &exact_scene::Snapshot, id: u32) -> Option<u32> {
    let item = snap.item(id)?;
    if item.node.flags & flag::SCROLLS != 0 {
        return Some(id);
    }
    for &c in &item.children {
        if let Some(found) = find_scroll(snap, c) {
            return Some(found);
        }
    }
    None
}

const DECLARATIVE_MODAL_APP: &str = r##"
routes nav
  notes "/" NotesList
    compose "/notes/new" modal Compose
    note "/notes/:id: uint" NoteDetail
  redirect "/n/:id: uint" -> note status=301
  notfound NotFound

component App
  action openCompose
    nav = push(nav, "/notes/new")
  action openNote
    nav = push(nav, path("note", 7))
  action resetHome
    nav = reset(nav, "/")
  view
    column width="100%" height="100%" background-color="#ffffff"
      button press=openCompose testId="open-compose"
        text "Compose"
      button press=openNote testId="open-note"
        text "Open 7"
      button press=resetHome testId="reset-home"
        text "Reset"
      outlet

component NotesList
  view
    text "Notes Home" testId="notes-home"

component Compose
  view
    text "Compose Modal" testId="compose-modal"

component NoteDetail
  props
    id: number
  view
    text `Note ${id}` testId="note-detail"

component NotFound
  view
    text "404"
"##;

fn find_text_in(snap: &exact_scene::Snapshot, id: u32, needle: &str) -> Option<u32> {
    if let Some((_, text)) = snap.row::<exact_scene::Text>(id) {
        if text.as_str() == needle {
            return Some(id);
        }
    }
    let item = snap.item(id)?;
    for &c in &item.children {
        if let Some(found) = find_text_in(snap, c, needle) {
            return Some(found);
        }
    }
    None
}

fn find_text_node(session: &Session, needle: &str) -> Option<u32> {
    session
        .roots()
        .iter()
        .copied()
        .find_map(|root| find_text_in(session.snapshot(), root, needle))
}

#[cfg(exact_native)]
#[test]
fn a_box_with_a_press_handler_accepts_input_until_disabled() {
    let plan = compile_plan(
        r#"
component App
  state saved = false
  action save
    saved = true
  view
    column
      box role="button" press=save disabled=saved
        text "Save"
      box role="button"
        text "Label"
      text (saved ? "Done" : "Pending")
"#,
    );
    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    session.take_and_acknowledge_delta().unwrap();
    let parent = |label| {
        let text = find_text_node(&session, label).unwrap();
        session.snapshot().parent(text).unwrap()
    };
    let save = parent("Save");
    let label = parent("Label");
    assert_eq!(
        session.snapshot().tier(save, exact_scene::Host::Uikit),
        Some(exact_scene::Tier::View)
    );
    let press = |session: &mut Session, id, now| {
        let snapshot = session.snapshot();
        session.press(
            snapshot.header.revision,
            id,
            snapshot.item(id).unwrap().node.generation,
            now,
        )
    };
    assert!(!press(&mut session, label, 1));
    assert!(press(&mut session, save, 2));
    session.take_and_acknowledge_delta().unwrap();
    assert!(find_text_node(&session, "Done").is_some());
    assert!(!press(&mut session, save, 3));
}

#[test]
fn a_native_button_measures_its_title_again_when_pressed() {
    let plan = compile_plan(
        r#"component App:
  state saved = false
  action save:
    saved = true
  view:
    row:
      button press=save:
        text (saved ? "OK" : "Save changes to workspace")
      button press=save aria-label="Archive":
        text "Hidden" display="none"
"#,
    );
    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let mut mirror = wire::Mirror::default();
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());
    let extra = find_text_node(&session, "Hidden").unwrap();
    assert_ne!(mirror.nodes[&extra].flags & wire::COVERED, 0);
    let rev = session.snapshot().header.revision;
    let caption = find_text_node(&session, "Save changes to workspace").unwrap();
    assert_eq!(mirror.nodes[&caption].flags & wire::COVERED, 0);
    let button = session.snapshot().parent(caption).unwrap();
    let owner = session.snapshot().item(button).unwrap().node;
    assert!(owner.width > 160.0);
    assert_eq!(session.snapshot().item(caption).unwrap().node.width, 0.0);
    assert!(session.press(rev, button, owner.generation, 1));
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());
    assert_ne!(mirror.nodes[&extra].flags & wire::COVERED, 0);
    assert_eq!(mirror.nodes[&extra].frame[2], 0.0);
    assert_eq!(find_text_node(&session, "OK"), Some(caption));
    assert!(session.snapshot().item(button).unwrap().node.width < owner.width);
}

#[test]
fn declarative_modal_and_reset_routes_publish_and_toggle_inert_entries() {
    let plan = compile_plan(DECLARATIVE_MODAL_APP);
    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();

    let whole = session
        .take_and_acknowledge_delta()
        .expect("initial whole snapshot")
        .to_vec();
    let mut off = 0;
    let rev = read_u64(&whole, &mut off);
    assert_eq!(whole[12], 1, "first revision is whole");
    assert!(
        find_text_node(&session, "Notes Home").is_some(),
        "initial home route mounts"
    );

    let compose_text = find_text_node(&session, "Compose").expect("compose button text");
    let compose_btn = session
        .snapshot()
        .parent(compose_text)
        .expect("compose button parent");
    let compose_gen = session
        .snapshot()
        .item(compose_btn)
        .unwrap()
        .node
        .generation;
    assert!(session.press(rev, compose_btn, compose_gen, 10));
    let modal_delta = session
        .take_and_acknowledge_delta()
        .expect("modal push delta")
        .to_vec();
    assert_eq!(modal_delta[12], 0, "modal push publishes incremental delta");
    assert!(
        find_text_node(&session, "Compose Modal").is_some(),
        "modal route mounts"
    );

    // Back dismisses the modal back to Notes Home.
    assert!(session.back(20), "back failed: {:?}", session.last_error());
    let back_delta = session
        .take_and_acknowledge_delta()
        .expect("modal back delta")
        .to_vec();
    let mut off = 0;
    let rev = read_u64(&back_delta, &mut off);
    assert_eq!(back_delta[12], 0, "back publishes incremental delta");
    assert!(
        find_text_node(&session, "Compose Modal").is_none(),
        "back removes modal route"
    );
    assert!(
        find_text_node(&session, "Notes Home").is_some(),
        "home route remains mounted after modal dismiss"
    );

    // Push typed uint detail route `/notes/7`, then reset back to `/`.
    let open_text = find_text_node(&session, "Open 7").expect("open button text");
    let open_btn = session
        .snapshot()
        .parent(open_text)
        .expect("open button parent");
    let open_gen = session.snapshot().item(open_btn).unwrap().node.generation;
    assert!(session.press(rev, open_btn, open_gen, 30));
    let detail_delta = session
        .take_and_acknowledge_delta()
        .expect("detail push delta")
        .to_vec();
    let mut off = 0;
    let rev = read_u64(&detail_delta, &mut off);
    assert!(
        find_text_node(&session, "Note 7").is_some(),
        "typed uint detail route renders parsed id"
    );

    let reset_text = find_text_node(&session, "Reset").expect("reset button text");
    let reset_btn = session
        .snapshot()
        .parent(reset_text)
        .expect("reset button parent");
    let reset_gen = session.snapshot().item(reset_btn).unwrap().node.generation;
    assert!(session.press(rev, reset_btn, reset_gen, 40));
    let _ = session.take_and_acknowledge_delta().expect("reset delta");
    assert!(
        find_text_node(&session, "Note 7").is_none(),
        "reset removes detail route"
    );
    assert!(
        find_text_node(&session, "Notes Home").is_some(),
        "reset restores home route"
    );
}

#[test]
fn android_pack_must_match_the_link_recipe_and_native_library() {
    let script = include_str!("../build.sh");
    let start = script.find("android_recipe() {").unwrap();
    let end = script[start..].find("\nout_apk=").unwrap();
    let helper = &script[start..start + end];
    let probe = format!(
        r#"set -eu
{helper}
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
printf api > "$stage/jni.map"
printf original > "$stage/core-links.rs"
printf library > "$stage/libexact_android.so"
profile=host-dev
rustflags="--cfg exact_native"
cargo_feature_flags=app-modules
links="$stage/core-links.rs"
rec() {{ android_recipe "$stage/libexact_android.so"; }}
expected=$(rec)
test -n "$expected"
test "$expected" = "$(rec)"
test "$expected" != "$(profile=release rec)"
test "$expected" != "$(rustflags=other rec)"
test "$expected" != "$(cargo_feature_flags=other rec)"
portable=$(links="" rec)
test "$portable" != "$expected"
printf other > "$stage/core-links.rs"
test "$portable" = "$(links="" rec)"
test "$portable" != "$(links="" rustflags=other rec)"
printf original > "$stage/core-links.rs"
mkdir -p "$stage/hosts/$expected" "$stage/hosts/other"
cp "$stage/libexact_android.so" "$stage/hosts/$expected/"
printf unrelated > "$stage/hosts/other/libexact_android.so"
select_android_library "$stage/hosts" "$stage/selected"
cmp "$stage/selected" "$stage/libexact_android.so"
if profile=release select_android_library "$stage/hosts" "$stage/wrong"; then exit 1; fi
printf changed > "$stage/hosts/$expected/libexact_android.so"
if select_android_library "$stage/hosts" "$stage/wrong"; then exit 1; fi
for file in jni.map core-links.rs libexact_android.so; do
    cp "$stage/$file" "$stage/save"
    printf changed > "$stage/$file"
    test "$expected" != "$(rec)"
    mv "$stage/save" "$stage/$file"
done
"#
    );
    assert!(std::process::Command::new("/bin/sh")
        .args(["-c", &probe])
        .status()
        .unwrap()
        .success());
}

#[test]
fn apk_contract_build_selects_android_package_admission() {
    let script = include_str!("../build.sh").replace("\\\n", " ");
    let command = script
        .lines()
        .find_map(|line| line.split_once("host_tool contract"))
        .unwrap()
        .1;
    let args: Vec<_> = command.split_whitespace().collect();
    assert_eq!(args.first(), Some(&"build"));
    assert!(args.windows(2).any(|pair| pair == ["--target", "android"]));
}

#[test]
fn hybrid_link_keeps_the_version_script_path_in_one_argument() {
    let script = include_str!("../build.sh");
    let helper = &script[script.find("run_locked_cdylib_build() {").unwrap()..];
    let helper = &helper[..helper.find("\n}").unwrap() + 2];
    let play = &script[..script.find("\nrun_locked_cdylib_build()").unwrap()];
    let play = &play[play.rfind("\nif [ -n \"$play_input\" ]").unwrap()..];
    let flags = &script[script
        .find("rustflags=\"--cfg exact_android_canvas")
        .unwrap()..script.find("\nlink_extra_flags=").unwrap()];
    let builds = script
        .split("\n    (\n")
        .filter_map(|block| block.split_once("\n    )"))
        .filter(|(block, _)| block.contains("run_locked_cdylib_build "))
        .map(|(block, _)| block.replace("cargo build ", "python3 probe.py "))
        .collect::<Vec<_>>();
    assert_eq!(builds.len(), 3);
    let probe = format!(
        r#"set -e
{helper}
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
cd -P "$stage"
stage=$PWD
root="$stage/Project SDK, copy"
storage="$root/target/android"
mkdir -p "$storage" unstripped
has_native_views=0
has_local_calls=0
{flags}
set -u
android_lock="$storage/android.lock"
world_lock="$storage/world.lock"
pkg=test
clang=clang
ar_bin=ar
links=""
cat >probe.py <<'PY'
import json, os, sys
from pathlib import Path
encoded = os.environ.get("CARGO_ENCODED_RUSTFLAGS")
flags = encoded.split("\x1f") if encoded is not None else os.environ["RUSTFLAGS"].split()
play = bool(os.environ["play_input"])
if ("link-arg=-Wl,--build-id=sha1" in flags) != play or (
        os.environ.get("CARGO_PROFILE_RELEASE_DEBUG") == "line-tables-only") != play:
    sys.exit("Play needs build IDs and debug lines in both native libraries")
maps = [f for f in flags if "--version-script" in f]
if "--profile" in sys.argv:
    path = Path.cwd() / "Project SDK, copy/target/android/jni.map"
    arg = f"link-arg=--version-script={{path}}"
    if maps != [arg] or flags[-4:] != ["-C", "link-arg=-Xlinker", "-C", arg]:
        sys.exit(f"incorrect JNI map arguments: {{maps!r}}")
    web = sys.argv[sys.argv.index("--profile")+1] == "web"
    if (("panic=immediate-abort" in flags) != web or ("-Zunstable-options" in flags) != web
            or "exact_native" not in flags):
        sys.exit(f"incorrect Android flags: {{flags!r}}")
elif maps or "exact_baked_shaders" not in flags or "link-arg=-Wl,-z,max-page-size=16384" not in flags:
    sys.exit(f"incorrect surface flags: {{flags!r}}")
Path("library.so").touch()
print(json.dumps(dict(reason="compiler-artifact", target=dict(crate_types=["cdylib"]), filenames=["library.so"])))
PY
export play_input=""
profile=web
({})
export CARGO_ENCODED_RUSTFLAGS="--cfg=inherited"
profile=release
play_input="$stage/play"
use_core=1
allow_cleartext=0
origin_set=0
world_game=plant-life
{play}
({})
({})
"#,
        builds[0], builds[1], builds[2]
    );
    let out = std::process::Command::new("/bin/sh")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .args(["-c", &probe])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn hybrid_build_script_handles_relative_out_paths_and_isolates_rustflags() {
    use std::process::Command;

    let script = include_str!("../build.sh");
    let stage = script[script.find("out_dir=$(dirname").unwrap()..]
        .split_once("\n\n")
        .unwrap()
        .0;
    let (_, publish) = script
        .rsplit_once("host_tool exact-android-tool \"$@\"\n")
        .unwrap();
    let tmp = std::env::temp_dir().join(format!("exact-hybrid-out-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let spaced = tmp.join("work dir");
    std::fs::create_dir_all(&spaced).unwrap();
    let expected = spaced.canonicalize().unwrap().join("rel/sub/app.apk");
    let probe = format!(
        r#"set -eu
root={tmp:?}
storage="$root/target/android"
export_kit=""
ln -s . alias
out_apk=alias/rel/sub/app.apk
{stage}
printf x > "$stage/classes/A.class"
(cd "$stage/classes" && zip -q -r "$stage/app-classes.jar" .)
test -f "$stage/app-classes.jar"
host_dex() {{ touch "$stage/attempted"; return 1; }}
touch "$stage/dex-key" "$stage/dex/classes.dex" "$stage/lib/arm64-v8a/libexact_android.so"
printf verified > "$stage/signed.apk"
{publish}
test -f "$stage/attempted"
test "$(cat "$out_apk")" = verified
printf '%s' "$out_apk"
"#
    );
    let out = Command::new("/bin/sh")
        .arg("-c")
        .arg(&probe)
        .current_dir(&spaced)
        .output()
        .expect("run /bin/sh relative --out check");
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(
        out.status.success(),
        "a failed cache write must still publish to the relative output path: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(stdout.lines().last(), expected.to_str());

    // Verify every run_locked_cdylib_build block in build.sh runs in a subshell so exported
    // Android RUSTFLAGS do not leak into subsequent host cargo invocations under POSIX /bin/sh.
    let lines: Vec<&str> = script.lines().collect();
    let mut blocks = 0usize;
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with("run_locked_cdylib_build ") {
            blocks += 1;
            let open = (0..idx)
                .rev()
                .find(|&i| lines[i].trim() == "(")
                .expect("run_locked_cdylib_build must sit inside a (...) subshell");
            let close = (idx + 1..lines.len())
                .find(|&i| lines[i].trim() == ")")
                .expect("subshell around run_locked_cdylib_build must close");
            let body: String = lines[open..=close]
                .iter()
                .map(|l| {
                    if l.trim().starts_with("run_locked_cdylib_build ") {
                        "        run_locked_cdylib_build"
                    } else if l.trim().starts_with("cargo build")
                        || l.trim().starts_with("--")
                        || l.trim().starts_with("-p ")
                        || l.trim().starts_with("-Z ")
                    {
                        ""
                    } else {
                        *l
                    }
                })
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            let exports = |body: &str| {
                let probe = format!(
                    "set -eu\nroot=/tmp\npkg=org.exact.app\nclang=fake-clang\nar_bin=fake-ar\nrustflags='-C link-arg=-Wl,--gc-sections'\nrun_locked_cdylib_build() {{ :; }}\n{body}\nprintf '%s' \"${{RUSTFLAGS:-}}\"\n"
                );
                let out = Command::new("/bin/sh")
                    .env_remove("RUSTFLAGS")
                    .arg("-c")
                    .arg(probe)
                    .output()
                    .unwrap();
                assert!(
                    out.status.success(),
                    "{}",
                    String::from_utf8_lossy(&out.stderr)
                );
                out.stdout
            };
            assert!(
                exports(&body).is_empty(),
                "Android RUSTFLAGS leaked out of subshell block #{blocks}"
            );
            // Removing the subshell must leak the flags.
            let unisolated = body
                .lines()
                .filter(|l| !matches!(l.trim(), "(" | ")"))
                .collect::<Vec<_>>()
                .join("\n");
            assert!(
                !exports(&unisolated).is_empty(),
                "seeded unisolated export must visibly leak RUSTFLAGS"
            );
        }
    }
    assert_eq!(
        blocks, 3,
        "expected 3 isolated run_locked_cdylib_build subshell blocks in android/hybrid/build.sh"
    );
}

#[test]
fn development_compilers_keep_release_and_unsupported_jvms_unchanged() {
    let script = include_str!("../build.sh");
    let start = script
        .find("app_java() {")
        .expect("app compiler JVM selection");
    let end = script[start..].find("\n}\n").unwrap();
    let launch = &script[start..start + end + 2];
    let probe = format!(
        r#"set -eu
{launch}
java() {{
    if [ "$3" = -version ]; then return "$unsupported"; fi
    printf '<%s>' "$@"
}}
profile=host-dev
has_native_views=1
has_local_calls=0
unsupported=0
args() {{ app_java -cp 'jar with spaces' Main; }}
plain='<-cp><jar with spaces><Main>'
fast="<-XX:TieredStopAtLevel=1><-XX:+UseSerialGC>$plain"
test "$(args)" = "$fast"
has_native_views=0
test "$(args)" = "$plain"
has_local_calls=1
test "$(args)" = "$fast"
unsupported=1
test "$(args)" = "$plain"
unsupported=0
for profile in release web; do test "$(args)" = "$plain"; done
"#
    );
    assert!(std::process::Command::new("/bin/sh")
        .args(["-c", &probe])
        .status()
        .unwrap()
        .success());
}

#[test]
fn missing_android_tools_are_refused_with_their_install_command() {
    let script = include_str!("../build.sh");
    let start = script.find("require_build_tools() {").expect("tool checks");
    let end = start + script[start..].find("\nrequire_build_tools\n").unwrap();
    let checks = &script[start..end];
    let tmp = std::env::temp_dir().join(format!("exact-hybrid-tools-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    // Use only paths in this fixture, even on hosts with Android Studio installed.
    let probe = format!(
        r#"set -eu
root=$PWD
sdk="$root/sdk"
api_level=29
build_tools="$sdk/build-tools"
clang="$sdk/ndk/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android29-clang"
kotlinc="$root/Android Studio/kotlinc/bin/kotlinc"
kotlin_compiler_jar=""
kotlin_stdlib="$root/Android Studio/kotlinc/lib/kotlin-stdlib.jar"
{checks}
refused() {{
    if ("$1") 2> err; then exit 1; else test $? = 2; fi
    grep -qF "$2" err
}}
refused require_build_tools "sdkmanager 'build-tools;37.0.0'"
refused require_ndk "sdkmanager 'ndk;27.1.12297006'"
refused require_kotlin "put kotlinc on PATH"
mkdir tools
for tool in aapt2 clang kotlinc; do printf '#!/bin/sh\n' > "tools/$tool"; chmod +x "tools/$tool"; done
touch stdlib.jar compiler.jar
build_tools="$root/tools"
refused require_build_tools "zipalign"
cp tools/aapt2 tools/zipalign
refused require_build_tools "apksigner"
cp tools/aapt2 tools/apksigner
require_build_tools
require_d8() {{ require_build_tools d8; }}
refused require_d8 "d8"
cp tools/aapt2 tools/d8
require_d8
clang="$root/tools/clang"
kotlinc="$root/tools/kotlinc"
refused require_kotlin "set KOTLINC and KOTLIN_STDLIB"
kotlin_stdlib="$root/stdlib.jar"
require_build_tools
require_ndk
require_kotlin
kotlinc="$root/absent"
kotlin_compiler_jar="$root/compiler.jar"
require_kotlin
"#
    );
    let result = std::process::Command::new("/bin/sh")
        .args(["-c", &probe])
        .current_dir(&tmp)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(tmp);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn seeded_hybrid_host_classes_reject_stale_or_damaged_products() {
    let script = include_str!("../build.sh");
    let start = script
        .find("host_product() {")
        .expect("host archive boundary");
    let end = script[start..].find("\n}\n").unwrap();
    let cache = &script[start..start + end + 2];
    let tmp = std::env::temp_dir().join(format!("exact-host-classes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    // Use the real shell function with stand-in files. No SDK or compiler runs in this test.
    let probe = format!(
        r#"set -eu
root=$PWD
stage="$root/with space"
nv_stage="$root/modules"
mkdir -p target/android android/hybrid "$stage" "$nv_stage" jdk/bin jdk/lib
export JAVA_HOME="$root/jdk" PATH="$root/jdk/bin:$PATH"
touch jdk/bin/java jdk/bin/javac jdk/lib/modules android/hybrid/build.sh
chmod +x jdk/bin/java jdk/bin/javac
world_game=""
kotlin_compiler_cp="$root/compiler.jar"
kotlinc=""
android_jar="$root/android.jar"
kotlin_stdlib="$root/kotlin.jar"
r8_jar=""
touch Host.kt compiler.jar android.jar kotlin.jar
printf '%s\0' "$root/Host.kt" > "$stage/kt-sources.list"
printf host > "$stage/app-classes.jar"
printf api > "$nv_stage/exact-native-api.jar"
{cache}
miss() {{
    if host_product classes load; then echo "unexpected reuse for $1" >&2; exit 1; fi
}}
miss cold
host_product classes save
printf modified > "$nv_stage/provider.kt"
printf shifted > "$nv_stage/R.jar"
printf old > "$stage/app-classes.jar"
printf old > "$nv_stage/exact-native-api.jar"
host_product classes load
test "$(cat "$stage/app-classes.jar")" = host
test "$(cat "$nv_stage/exact-native-api.jar")" = api
for file in Host.kt compiler.jar android.jar kotlin.jar jdk/lib/modules android/hybrid/build.sh; do
    printf changed > "$file"
    miss "$file"
    : > "$file"
    host_product classes load
done
(JAVA_TOOL_OPTIONS=-Xmx256m miss untracked)
touch World.java
printf '%s\0' "$root/World.java" > "$stage/java-sources.list"
miss java-added
host_product classes save
host_product classes load
printf changed > World.java
miss java-source
: > World.java
printf damaged >> target/android/host.classes
miss damaged
printf changed > Host.kt
if host_product classes save; then exit 1; fi
miss concurrent
"#
    );
    let result = std::process::Command::new("/bin/sh")
        .args(["-c", &probe])
        .current_dir(&tmp)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(tmp);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[cfg(exact_native)]
#[test]
fn closing_press_checks_the_live_button_and_publishes_the_edits() {
    let plan = compile_plan(
        r#"component App
  state edits = 0
  state value = ""
  state marked = 0
  action edit(next: string)
    value = next
    edits = edits + 1
  action mark
    marked = edits
  view
    main
      input value=value input=edit aria-label="Field"
      if value != "gone"
        button press=mark disabled=(value == "off")
          text "Mark"
      text `${edits}:${marked}:${value}`
"#,
    );
    let viewport = Viewport {
        width: 390.,
        height: 844.,
        font: 16.,
    };
    for (last, accepted, expected) in [
        ("off", false, "3:0:off"),
        ("gone", false, "3:0:gone"),
        ("on", true, "3:3:on"),
    ] {
        let mut session =
            Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
        session.take_and_acknowledge_delta().unwrap();
        let scene = session.snapshot();
        let revision = scene.header.revision;
        let field = scene
            .reading_order()
            .into_iter()
            .find(|&id| scene.item(id).unwrap().node.flags & flag::EDITABLE != 0)
            .unwrap();
        let field_gen = scene.item(field).unwrap().node.generation;
        let button = scene
            .parent(find_text_node(&session, "Mark").unwrap())
            .unwrap();
        let button_gen = scene.item(button).unwrap().node.generation;
        for text in ["a", "ab", last] {
            assert!(session.text(revision, field, field_gen, text.into(), 10));
        }
        assert_eq!(
            session.press(revision, button, button_gen, 11),
            accepted,
            "{last}"
        );
        assert_eq!(session.snapshot().header.revision, revision);
        session
            .take_and_acknowledge_delta()
            .expect("publish the edits even after a refused press");
        assert!(find_text_node(&session, expected).is_some(), "{expected}");
        assert!(session.take_and_acknowledge_delta().is_none());
    }
}

#[cfg(exact_typography)]
#[test]
fn pre_text_remeasures_when_android_wraps_at_a_narrower_width() {
    let plan = compile_plan(
        r#"component App:
  view:
    column width="100%":
      text "Several words" font-size=16 line-height="24px" white-space="pre" testId="pre"
"#,
    );
    let viewport = |width| Viewport {
        width,
        height: 844.0,
        font: 16.0,
    };
    let insets = SafeAreaInsets::default();
    let mut session = Session::boot(&plan, 1, viewport(160.0), insets, FixedMeasure).unwrap();
    let mut mirror = wire::Mirror::default();
    for (step, (width, height)) in [(160.0, 24.0), (48.0, 72.0), (160.0, 24.0)]
        .into_iter()
        .enumerate()
    {
        if step != 0 {
            assert!(session.resize(viewport(width), insets, step as u64));
        }
        mirror.apply(&session.take_and_acknowledge_delta().unwrap());
        let node = &mirror.nodes[&mirror.by_test_id("pre").unwrap()];
        assert_eq!(&node.frame[2..], &[width, height]);
    }
}
