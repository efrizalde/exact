//! `exact --session <app> <dir>`: the resident session for the app directory `app`, keeping
//! its state under `dir`, as `exact open` starts it. It prints one line, `ready` once it
//! answers on its socket, `attached` when a session already does, or the reason it could
//! not start, and then runs until a client closes it.
use std::io::Write;
use std::path::PathBuf;

pub fn main() {
    let args: Vec<PathBuf> = std::env::args_os().skip(2).map(PathBuf::from).collect();
    let [app, dir] = args.as_slice() else {
        println!("usage: exact --session <app> <dir>");
        std::process::exit(2);
    };
    let app = app.clone();
    let hosts = exact_session::Hosts::default()
        .carrier_with_candidate_style(
            "engine",
            std::sync::Arc::new(|app, dir| {
                Ok(Box::new(exact_session_host_engine::Interim::launch(
                    app, dir,
                )?))
            }),
        )
        .carrier_with_in_place_style(
            "web",
            std::sync::Arc::new(|app, dir| {
                Ok(Box::new(exact_session_web::Web::launch_at(app, dir)?))
            }),
        )
        .carrier_with_staged_style(
            "ios",
            std::sync::Arc::new(|app, dir| {
                Ok(Box::new(exact_session_ios::Ios::launch_at(app, dir)?))
            }),
        );
    let verifier = exact_session_verify::with_builder(exact_cli::APP_BUILDER);
    let carrier = exact_session::AppCarriers::with_builder(
        exact_session::built_carrier(),
        exact_cli::APP_BUILDER,
    );
    let started = exact_session::start_app_verifying(dir, &app, hosts, carrier, Some(verifier));
    let (line, handle) = match started {
        Ok(exact_session::Started::New(handle)) => ("ready".to_string(), Some(handle)),
        Ok(exact_session::Started::Attached) => ("attached".to_string(), None),
        Err(e) => (format!("refused: {e}"), None),
    };
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
    match handle {
        Some(handle) => handle.join(),
        None if line == "attached" => {}
        None => std::process::exit(1),
    }
}
