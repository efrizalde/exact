//! A single, versioned, exclusive resource bound by the app (LLP 1231.000 D4).
use crate::Http;
use exact_engine_api::Reply;
use exact_linux_api::{App, Binding, Row};
use exact_store_api::{Batch, Durability, Operation, Store, StoreDirectory};
use exact_store_sqlite::{Sqlite, SqliteDirectory};
use serde_json::{json, Value};
use std::path::Path;

const KEY: &[u8] = b"local-resource";
pub struct Local {
    db: Sqlite,
    schema: String,
    url: String,
    rows: Vec<Row>,
}

fn commit(db: &mut Sqlite, schema: &str, rows: &[Row]) -> Result<(), String> {
    let bytes = serde_json::to_vec(&json!({"format":1,"schema":schema,"rows":rows}))
        .map_err(|e| e.to_string())?;
    let batch = Batch::new([Operation::Put(KEY.into(), bytes)]).map_err(|e| e.to_string())?;
    db.commit(&batch, Durability::Strict)
        .map_err(|e| e.to_string())
}

impl Local {
    pub fn launch(app: &App) -> Result<Self, String> {
        let root = crate::desktop::data_dir(app)?;
        Self::open(&root, app.binding.clone().ok_or("missing Linux binding")?)
            .map_err(|e| format!("could not open {}: {e}", root.display()))
    }

    pub fn open(dir: &Path, binding: Binding) -> Result<Self, String> {
        let schema = binding.fingerprint();
        let Binding { url, mut rows, .. } = binding;
        let ids = |rows: &[Row]| rows.iter().map(|r| r.id).collect::<Vec<_>>();
        let mut db = SqliteDirectory.open(dir, 1).map_err(|e| e.to_string())?;
        if let Some(bytes) = db.get(KEY).map_err(|e| e.to_string())? {
            let data: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            let saved: Vec<Row> =
                serde_json::from_value(data["rows"].clone()).map_err(|e| e.to_string())?;
            if data["format"] != 1 || data["schema"] != schema || ids(&saved) != ids(&rows) {
                return Err("incompatible local data, open with the previous application".into());
            }
            rows = saved;
        } else {
            commit(&mut db, &schema, &rows)?;
        }
        Ok(Self {
            db,
            schema,
            url,
            rows,
        })
    }
}

fn response(status: u16, data: Value) -> Reply {
    Reply::Response {
        status,
        headers: vec![("content-type".into(), "application/json".into())],
        body: data.to_string().into_bytes(),
    }
}

impl Http for Local {
    fn fetch(&mut self, method: &str, url: &str, body: &[u8]) -> Reply {
        if method == "GET" && url == self.url {
            return response(200, json!(self.rows));
        }
        let Some(index) = self
            .rows
            .iter()
            .position(|r| url == format!("{}/{}", self.url, r.id))
        else {
            return response(404, Value::Null);
        };
        match method {
            "GET" => {}
            "PATCH" => {
                let Ok(edit) = serde_json::from_slice::<Value>(body) else {
                    return response(400, Value::Null);
                };
                let Some(title) = edit["title"].as_str() else {
                    return response(400, Value::Null);
                };
                if edit["id"].as_str() != url.rsplit('/').next()
                    || edit.as_object().is_none_or(|o| o.len() != 2)
                    || title.contains(['\0', '\r', '\n'])
                {
                    return response(400, Value::Null);
                }
                let mut next = self.rows.clone();
                next[index].title = title.into();
                if commit(&mut self.db, &self.schema, &next).is_err() {
                    return response(507, Value::Null);
                }
                self.rows = next;
            }
            _ => return response(405, Value::Null),
        }
        response(200, json!(self.rows[index]))
    }
}
