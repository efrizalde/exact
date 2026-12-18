//! An account app, whose plan declares `partition account keep-sealed` and whose manifest
//! signs in, links the account-origin archive in place of the origin and sign-in archives, and
//! Hello links none of it (P9). Both are built for the Simulator, so the linker itself refuses a
//! duplicate or unresolved symbol; the link map then says the account app took its origin from
//! one Rust archive, that its live symbols hold the account origin's and the account view's
//! entries and no origin view entry, and that Hello holds none of them. The release executable
//! is stripped, so the link map's live symbols say what it holds. The account app carries a
//! field, whose entries link from the same archive. Notebook, an origin product with no
//! account, is held to the same by the build's selection check
//! (`hello_notes_and_notebook_carry_no_account_code`): its own Simulator link stops on three
//! session entries the origin archive does not export (`exact_session_scroll_quiet`,
//! `exact_session_scroll_interactive` and `exact_session_take_renewed`), which no account code
//! reaches.
#[path = "account_origin/link.rs"]
mod link;

use exact_apple_tool::{build, root};
use link::{account_link, link_map};
use std::path::Path;

/// Builds the app of `contract`, with `manifest` as its app.json when given, for the
/// Simulator under `name`.
fn product(name: &str, contract: &str, manifest: Option<&Path>) -> build::Product {
    let options = build::Options {
        simulator: true,
        development: false,
        reference: false,
    };
    let app = tempfile::tempdir().unwrap();
    std::fs::write(app.path().join("app.contract"), contract).unwrap();
    if let Some(manifest) = manifest {
        std::fs::copy(manifest, app.path().join("app.json")).unwrap();
    }
    build::build_app_from(options, name, &app.path().join("app.contract"))
        .unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
#[ignore = "builds two Simulator apps; the hourly unit runs it"]
fn an_account_app_links_one_origin_archive_and_hello_links_none_of_it() {
    let fixture = root().join("contract/tests/fixtures/account");
    // Exercise styled rows and a field whose edits go through the account view.
    let contract = std::fs::read_to_string(fixture.join("app.contract")).unwrap();
    let edits = [
        ("text note.title\n", "text note.title font-weight=500\n"),
        ("component Notebook:\n", "component Notebook:\n  state draft = \"\"\n"),
        ("  action signIn:\n", "  action typeTitle(v: string):\n    draft = v\n  action signIn:\n"),
        (
            "      button \"Sign in\" press=signIn\n",
            "      input value=draft input=typeTitle aria-label=\"Title\"\n      button \"Sign in\" press=signIn\n",
        ),
    ];
    let styled = edits.iter().fold(contract, |contract, (from, to)| {
        assert_eq!(contract.matches(from).count(), 1, "{from}");
        contract.replacen(from, to, 1)
    });
    let account = product("account-origin", &styled, Some(&fixture.join("app.json")));
    let held = account_link(&link_map(&account)).unwrap();
    for entry in [
        "exact_account_origin_begin",
        "exact_account_origin_pump",
        "exact_account_view_take",
        "exact_account_view_take_renewed",
        "exact_account_view_scroll_quiet",
        "exact_account_view_text",
        "exact_account_view_field_edit_queued",
    ] {
        assert!(
            held.iter().any(|symbol| symbol.ends_with(entry)),
            "{entry}: {held:?}"
        );
    }
    let hello = std::fs::read_to_string(root().join("apps/hello/app.contract")).unwrap();
    let hello = product("account-origin-hello", &hello, None);
    link::no_account_code(&link_map(&hello)).unwrap_or_else(|e| panic!("Hello: {e}"));
}

/// A link map of the linker's shape, its objects taken from `archives`, with `live` symbols.
fn map(archives: &[&str], live: &[&str]) -> Vec<u8> {
    let objects: String = archives
        .iter()
        .enumerate()
        .map(|(i, name)| format!("[{:3}] /t/rust/release/{name}.a({name}-1.o)\n", i + 2))
        .collect();
    let symbols: String = live
        .iter()
        .map(|name| format!("0x2000\t0x10\t[  2] _{name}\n"))
        .collect();
    format!(
        "# Object files:\n[  0] linker synthesized\n[  1] /tmp/App.o\n{objects}# Sections:\n\
         # Symbols:\n# Address\tSize    \tFile  Name\n0x1000\t0x10\t[  1] _main\n{symbols}\
         # Dead Stripped Symbols:\n#        \tSize    \tFile  Name\n"
    )
    .into_bytes()
}

#[test]
fn the_check_refuses_a_second_origin_archive_and_another_origins_entries() {
    let one = map(
        &["libexact_apple_account_origin", "libexact_apple_delivery"],
        &["exact_account_origin_begin", "exact_account_view_take"],
    );
    assert_eq!(
        account_link(&one).unwrap(),
        ["_exact_account_origin_begin", "_exact_account_view_take"]
    );
    // The seeds: the origin archive linked beside the unit, the sign-in archive beside it,
    // and a field bound to another origin's view entry.
    for seeded in [
        map(
            &["libexact_apple_account_origin", "libexact_apple_origin"],
            &[],
        ),
        map(
            &["libexact_apple_account_origin", "libexact_apple_auth"],
            &[],
        ),
        map(
            &["libexact_apple_account_origin"],
            &["exact_origin_view_field_edit_queued"],
        ),
    ] {
        assert!(account_link(&seeded).is_err(), "the check passed a seed");
    }
}
