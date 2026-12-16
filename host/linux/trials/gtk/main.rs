//! GTK 4 form trial (LLP 1231). The worker owns the session.
//! GTK owns the editor, its input method, focus and accessible controls.

#[cfg(target_os = "linux")]
mod desktop;
#[cfg(target_os = "linux")]
mod session;

#[cfg(target_os = "linux")]
fn main() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let (Some(path), None) = (args.next(), args.next()) else {
        return Err("usage: gtk-desktop path/to/app.contract".into());
    };
    desktop::run("Exact", move || {
        let path = std::path::Path::new(&path);
        let plan =
            contract::compile_path(path).map_err(|e| format!("{}: {e:?}", path.display()))?;
        Ok((plan, ()))
    })
}

#[cfg(not(target_os = "linux"))]
fn main() -> Result<(), String> {
    Err("run the GTK desktop trial on Linux".into())
}
