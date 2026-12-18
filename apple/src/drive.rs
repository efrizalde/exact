//! Development commands carry fixtures in process through the same loader as a transport.
use super::*;
use serde_json::{json, Value};

impl<E: Engine> SessionState<E> {
    #[doc(hidden)]
    pub fn drive(&mut self, step: &Value) -> Result<Value, String> {
        if step["inspect"] == true {
            return Ok(json!({"url": self.engine()?.url(), "turns": self.engine()?.turns(0)}));
        }
        if let Some(node) = step["site"].as_u64() {
            return match self.engine()?.sync(Question::Site { node: node as u32 }) {
                Ok(Answered::Site(site)) => {
                    let Answered::Texts(files) = self
                        .engine()?
                        .sync(Question::Sources)
                        .map_err(|e| format!("{e:?}"))?
                    else {
                        return Err("source lookup returned no files; rebuild the engine".into());
                    };
                    Ok(
                        json!({"file": files[site.source.file as usize], "start": site.source.start, "end": site.source.end}),
                    )
                }
                Ok(_) => Err("site lookup returned no site; rebuild the engine".into()),
                Err(refusal) => Ok(json!({"refusal": format!("{refusal:?}")})),
            };
        }
        let refusal = if let Some(url) = step["open"].as_str() {
            self.open(url);
            core::mem::take(&mut self.error)
        } else {
            String::new()
        };
        let mut delivery = None;
        if let Some(reply) = step.get("reply") {
            let label = reply["to"].as_str().ok_or("reply needs a label")?;
            let token = self
                .carried
                .get(label)
                .ok_or("reply has no issued exchange")?
                .clone();
            let answer = if let Some(failed) = reply["failed"].as_str() {
                Reply::Failed {
                    kind: FailureKind::Network,
                    message: failed.into(),
                }
            } else {
                Reply::Response {
                    status: 200,
                    headers: vec![],
                    body: reply["bytes"]
                        .as_str()
                        .ok_or("embed the fixture bytes")?
                        .as_bytes()
                        .to_vec(),
                }
            };
            delivery = Some(format!("{:?}", self.engine()?.deliver(&token, answer)));
        }
        let work = self.engine()?.take_work();
        let wanted = step["work"].as_array().cloned().unwrap_or_default();
        if work.len() != wanted.len() {
            return Err(format!(
                "released {} requests, expected {}; inspect the slice",
                work.len(),
                wanted.len()
            ));
        }
        for (w, expected) in work.iter().zip(wanted) {
            if w.url != expected["url"] || w.method != expected["method"] {
                return Err(format!(
                    "unexpected request {} {}; inspect the slice",
                    w.method, w.url
                ));
            }
            self.carried.insert(
                expected["label"]
                    .as_str()
                    .ok_or("work needs a label")?
                    .into(),
                w.capability.clone(),
            );
        }
        let mut cancelled = Vec::new();
        for token in self.engine()?.take_cancelled() {
            let name = self
                .carried
                .iter()
                .find(|(_, held)| held.info().ticket == token)
                .map(|(name, _)| name.clone())
                .ok_or("cancellation has no issued identity; retain the exchange label")?;
            cancelled.push(name);
        }
        cancelled.sort();
        let ids = [
            "list", "row-1", "row-2", "title-1", "title-2", "title", "save", "error",
        ];
        let mut nodes = serde_json::Map::new();
        for id in ids {
            if let Ok(Answered::Node(Some(n))) =
                self.engine()?.sync(Question::Find { test_id: id.into() })
            {
                nodes.insert(id.into(), json!(n));
            }
        }
        Ok(
            json!({"delivery": delivery, "cancelled": cancelled, "refusal": refusal, "url": self.engine()?.url(), "nodes": nodes, "turns": self.engine()?.turns(0)}),
        )
    }

    /// # Safety
    /// `bytes` is readable for `len` bytes.
    #[doc(hidden)]
    pub unsafe fn drive_json(&mut self, bytes: *const u8, len: usize) -> &[u8] {
        let result = read(bytes, len)
            .and_then(|s| serde_json::from_str(s).map_err(|e| e.to_string()))
            .and_then(|step| self.drive(&step));
        let value = match result {
            Ok(value) => value.to_string(),
            Err(error) => json!({"error": error}).to_string(),
        };
        self.output(value)
    }

    #[doc(hidden)]
    pub fn url_output(&mut self) -> &[u8] {
        let url = self.engine.as_ref().map_or(String::new(), Engine::url);
        self.output(url)
    }

    /// # Safety
    /// `bytes` is readable for `len` bytes.
    #[doc(hidden)]
    pub unsafe fn install_fixtures(&mut self, bytes: *const u8, len: usize) -> bool {
        use exact_loader::faults::{Action, Row};
        let r = read(bytes, len)
            .and_then(|b| serde_json::from_str::<Vec<Value>>(b).map_err(|e| e.to_string()))
            .and_then(|rows| {
                let text = |v: &Value, key: &str| {
                    v[key]
                        .as_str()
                        .map(String::from)
                        .ok_or(format!("fixture needs {key}; rebuild its table"))
                };
                let rows = rows
                    .iter()
                    .map(|v| {
                        Ok(Row {
                            prefix: text(v, "prefix")?,
                            method: Some(text(v, "method")?),
                            action: Action::Answer(Reply::Response {
                                status: 200,
                                headers: vec![],
                                body: text(v, "body")?.into_bytes(),
                            }),
                            after: 0,
                            park: false,
                            times: None,
                        })
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                self.engine()?.faults = Faults::new(rows)?;
                self.settle = |e| {
                    e.settle(0);
                };
                let settle = self.settle;
                settle(self.engine()?);
                Ok(())
            });
        self.record(r)
    }
}

#[doc(hidden)]
#[macro_export]
macro_rules! drive_entries {
    ($prefix:literal, $engine:ty) => {
        $crate::drive_entries!(@shared $prefix, $crate::captured_session::Session<$engine>, all());
    };
    (@shared $prefix:literal, $session:ty, $export:meta) => {
        /// # Safety
        /// The session is exclusive, `bytes` is readable and `count` is writable.
        /// The output is borrowed until the next drive.
        #[cfg_attr($export, export_name = concat!($prefix, "drive"))]
        pub unsafe extern "C" fn exact_session_drive(
            raw: *mut c_void,
            bytes: *const u8,
            len: usize,
            count: *mut usize,
        ) -> *const u8 {
            let output = (*raw.cast::<$session>()).drive_json(bytes, len);
            *count = output.len();
            output.as_ptr()
        }

        /// # Safety
        /// The session is exclusive and `len` is writable. The result is borrowed
        /// until the next drive or URL read.
        #[cfg_attr($export, export_name = concat!($prefix, "url"))]
        pub unsafe extern "C" fn exact_session_url(raw: *mut c_void, len: *mut usize) -> *const u8 {
            let output = (*raw.cast::<$session>()).url_output();
            *len = output.len();
            output.as_ptr()
        }

        /// # Safety
        /// Session is exclusive and bytes readable for len. Install fixtures before carrying work.
        #[cfg_attr($export, export_name = concat!($prefix, "fixtures"))]
        pub unsafe extern "C" fn exact_session_fixtures(
            raw: *mut c_void,
            bytes: *const u8,
            len: usize,
        ) -> bool {
            (*raw.cast::<$session>()).install_fixtures(bytes, len)
        }

        /// # Safety
        /// Session is exclusive and the development table is readable for len.
        #[cfg_attr($export, export_name = concat!($prefix, "development_sites"))]
        pub unsafe extern "C" fn exact_session_development_sites(
            raw: *mut c_void,
            bytes: *const u8,
            len: usize,
        ) -> bool {
            let s = &mut *raw.cast::<$session>();
            let result = s.engine().and_then(|e| {
                e.engine
                    .development_sites(slice::from_raw_parts(bytes, len))
            });
            s.record(result)
        }
    };
}

drive_entries!(
    @shared "exact_session_", Session,
    any(not(feature = "captured-archive"), exact_apple_canvas)
);
