//! Authored tests and property read validation.

use crate::CompileError;
use contract_syntax::{PropertyDecl, Step, TestDecl};
use std::path::Path;

/// Parse properties without compiling an application.
pub fn properties(src: &str) -> Result<Vec<PropertyDecl>, CompileError> {
    Ok(contract_syntax::parse(src)?.properties)
}

/// Check property reads against the app's expanded root before running scripts.
pub fn check_properties_path(
    path: &Path,
    properties: &[PropertyDecl],
) -> Result<(), Vec<CompileError>> {
    let (file, expanded) = load_program(path)?;
    let errors: Vec<_> = contract_analyze::check_properties(&expanded.root, &file.fns, properties)
        .into_iter()
        .map(CompileError::from)
        .collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// Check observed suggestions against every write and caller before printing them.
pub fn check_suggestions_path(
    path: &Path,
    properties: &[PropertyDecl],
) -> Result<Vec<contract_analyze::SuggestionCheck>, Vec<CompileError>> {
    let (file, expanded) = load_program(path)?;
    Ok(contract_analyze::check_suggestions(
        &expanded, &file, properties,
    ))
}

/// Load a multi-file Contract program (resolving `use` imports) and expand its root component.
pub fn load_program(
    path: &Path,
) -> Result<(contract_syntax::File, contract_syntax::Expanded), Vec<CompileError>> {
    property_program(path, contract_syntax::expand)
}

/// Load a verification program without retaining expanded callers.
pub fn load_program_for_verification(
    path: &Path,
) -> Result<(contract_syntax::File, contract_syntax::Expanded), Vec<CompileError>> {
    property_program(path, contract_syntax::inline::expand_for_verification)
}

fn property_program(
    path: &Path,
    expand: fn(
        &contract_syntax::File,
    ) -> Result<contract_syntax::Expanded, contract_syntax::SyntaxError>,
) -> Result<(contract_syntax::File, contract_syntax::Expanded), Vec<CompileError>> {
    // A relative path makes the `use` containment check compare a canonical
    // sibling against a relative root and refuse it as leaving the app directory
    // (`docs/agent-pitfalls.md`); the device runner passes the test file as typed.
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let path = canonical.as_path();
    let src = crate::read_source(path)?;
    let root = path.parent().unwrap_or_else(|| Path::new("."));
    let (file, sources) = crate::sources::load(path, &src, root)?;
    contract_lower::check_collection_port(&file).map_err(|e| sources.resolve(e.into()))?;
    let expanded = expand(&file).map_err(|e| sources.resolve(e.into()))?;
    Ok((file, expanded))
}

/// The `test` blocks of a file (LLP 1017 P7) — normally `app.test.contract`
/// beside the app, holding nothing else. Parsed, never compiled: a test is a
/// script for the agent driver (`scripts/agent.mjs --test`), and its steps
/// are the eight operations plus `expect` lines that read their replies.
/// The file's top-level launch lines lead each test's steps, unless the test
/// names the same fact itself.
pub fn tests(src: &str) -> Result<Vec<TestDecl>, CompileError> {
    let file = contract_syntax::parse(src)?;
    contract_lower::check_collection_port(&file)?;
    Ok(file
        .tests
        .into_iter()
        .map(|mut test| {
            let (launch, _) = Step::split_launch(&test.steps);
            let own = |l: &Step| launch.iter().any(|s| contract_syntax::same_launch(s, l));
            let inherited = file
                .launch
                .iter()
                .filter(|l| !own(l))
                .cloned()
                .collect::<Vec<_>>();
            test.steps = inherited.into_iter().chain(test.steps).collect();
            test
        })
        .collect())
}

/// The root of a file `exact test <file>` runs standalone (LLP 1191 S4b):
/// a file that declares a component is a component under test, its first
/// component the root, mounted with no use to pass it props. `None` for a
/// file that declares none, a test file run against the app. A root that
/// takes props is refused: nothing would pass them.
pub fn standalone_root(src: &str) -> Result<Option<String>, CompileError> {
    let file = contract_syntax::parse(src)?;
    let Some(root) = file.components.first() else {
        return Ok(None);
    };
    let Some(first) = root.props.first() else {
        return Ok(Some(root.name.clone()));
    };
    let props: Vec<String> = root.props.iter().map(|p| format!("`{}`", p.name)).collect();
    Err(CompileError {
        pass: "analyze",
        id: "analyze-root-props".into(),
        message: format!(
            "`{}` takes props ({}), and a component tested standalone has no use to pass them: start each from a `state` instead, or test it through a component placed first in the file that uses it",
            root.name,
            props.join(", ")
        ),
        span: first.span,
        file: None,
        related: Box::new([]),
    })
}

/// The app a file in directory `dir` (canonical) belongs to: the nearest of
/// `dir` and its ancestors that holds an `app.contract`. A component file
/// compiled alone inside an app (`exact test components/Card.contract`)
/// is bounded by, and reads its `use … from "../shared/…"` within, that
/// app, as it is when the app compiles it; with no app around it, its own
/// directory bounds it.
pub(crate) fn enclosing_app(dir: &Path) -> Option<std::path::PathBuf> {
    let mut found = dir.ancestors().filter(|d| d.join("app.contract").is_file());
    found.next().map(Path::to_path_buf)
}

#[cfg(test)]
mod entry_boundary_tests {
    struct TempDir(std::path::PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn missing_and_unsaved_nested_entries_keep_their_own_parent_directory() {
        let dir = std::env::temp_dir().join(format!("exact-entry-boundary-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let _guard = TempDir(dir.clone());
        let root = dir.canonicalize().unwrap();
        std::fs::write(
            root.join("app.contract"),
            "component App\n  view\n    text \"app\"\n",
        )
        .unwrap();
        std::fs::write(
            root.join("Card.contract"),
            "component Card\n  view\n    text \"wrong root card\"\n",
        )
        .unwrap();
        std::fs::create_dir(root.join("components")).unwrap();
        std::fs::create_dir(root.join("shared")).unwrap();
        std::fs::write(
            root.join("shared/Badge.contract"),
            "component Badge\n  view\n    text \"badge\"\n",
        )
        .unwrap();

        let missing = root.join("components/Card.contract");
        let app_root = crate::app_root(&missing).unwrap();
        assert_eq!(app_root, root);
        // A missing nested entry must not read an unrelated same-named file at the app root.
        let mut cx = crate::cx::CompileCx::empty();
        let err = crate::sources::read_entry_source(&mut cx, &app_root, &missing)
            .err()
            .expect("missing components/Card.contract must be refused");
        assert_eq!(err.id, "contract-use-unreadable", "{err:?}");

        // An unsaved nested entry resolves relative imports from components/, bounded by root.
        let unsaved =
            "use Badge from \"../shared/Badge.contract\"\ncomponent Card\n  view\n    Badge()\n";
        let mut refused = crate::sources::Refused::default();
        let mut cx = crate::cx::CompileCx::empty();
        let (file, _) =
            crate::sources::load_partial_in(&mut cx, &missing, unsaved, &app_root, &mut refused)
                .expect(
                    "unsaved nested entry must resolve ../shared/Badge.contract from components/",
                );
        assert!(refused.errors.is_empty(), "{:?}", refused.errors);
        assert!(
            file.components.iter().any(|c| c.name == "Badge"),
            "{:?}",
            file.components
        );
    }
}
