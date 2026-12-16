//! The Notes desktop trial starts each session with the app's sample data.

#[cfg(target_os = "linux")]
mod desktop;
#[cfg(target_os = "linux")]
mod session;

#[cfg(target_os = "linux")]
fn main() -> Result<(), String> {
    desktop::run("Notes (sample data)", || {
        let path = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .with_file_name("notes.plan");
        let bytes = std::fs::read(&path)
            .map_err(|e| format!("{}: {e}. Put notes.plan beside gtk-notes.", path.display()))?;
        let plan =
            exact_plan::Plan::decode(&bytes).map_err(|e| format!("{}: {e:?}", path.display()))?;
        let notes = serde_json::from_str(include_str!("../../../../apps/notes/data/notes.json"))
            .map_err(|e| format!("Notes sample data: {e}"))?;
        Ok((plan, sample::Notes(notes)))
    })
}

#[cfg(target_os = "linux")]
mod sample {
    use exact_engine_api::Reply;
    use serde_json::Value;

    pub struct Notes(pub Vec<Value>);

    impl exact_linux::Http for Notes {
        fn fetch(&mut self, method: &str, url: &str, body: &[u8]) -> Reply {
            let respond = |status, body: &Value| Reply::Response {
                status,
                headers: vec![("content-type".into(), "application/json".into())],
                body: body.to_string().into_bytes(),
            };
            const LIST: &str = "https://notes.example/notes";
            if method == "GET" && url == LIST {
                return respond(200, &Value::Array(self.0.clone()));
            }
            for note in &mut self.0 {
                let id = note["id"].to_string();
                if url != format!("{LIST}/{id}") {
                    continue;
                }
                if method == "PATCH" {
                    let Ok(edit) = serde_json::from_slice::<Value>(body) else {
                        return respond(400, &Value::Null);
                    };
                    if edit["id"] != id || !edit["title"].is_string() {
                        return respond(400, &Value::Null);
                    }
                    note["title"] = edit["title"].clone();
                } else if method != "GET" {
                    return respond(405, &Value::Null);
                }
                return respond(200, note);
            }
            respond(404, &Value::Null)
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn main() -> Result<(), String> {
    Err("run the Notes desktop trial on Linux".into())
}
