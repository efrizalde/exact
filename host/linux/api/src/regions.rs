//! Closed, privately served region bindings (LLP 1231.000 D19).
use super::*;
use exact_core_plan::remote::{resolve, Declaration, Kind, Site};
use exact_plan::TypesId;
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Assistant,
    Showcase,
}

const PROFILES: [Profile; 2] = [Profile::Assistant, Profile::Showcase];

const fn widget(anchor: &'static str) -> Declaration<'static> {
    Declaration {
        anchor,
        kind: Kind::Widget,
    }
}

const SHOWCASE: &[Declaration<'static>] = &[
    Declaration {
        anchor: "showcase-feed",
        kind: Kind::Screen {
            resource: "feed",
            source: "showcaseScreen",
            url: "https://sdui-demo.example/api/screen?section={section}",
        },
    },
    widget("mortgage"),
    widget("quiz"),
    widget("visuals"),
    widget("pendulum"),
];

impl Profile {
    pub fn name(self) -> &'static str {
        match self {
            Self::Assistant => "assistant",
            Self::Showcase => "showcase",
        }
    }
    pub fn envelope(self) -> u64 {
        match self {
            Self::Assistant => 7764335455946809314,
            Self::Showcase => 16825664352540571048,
        }
    }

    pub fn declarations(self) -> &'static [Declaration<'static>] {
        match self {
            Self::Assistant => &[
                Declaration {
                    anchor: "assistant-feed",
                    kind: Kind::Screen {
                        resource: "feed",
                        source: "assistantFeed",
                        url: "https://notes.example/screens/assistant?tab={tab}",
                    },
                },
                Declaration {
                    anchor: "conversation",
                    kind: Kind::RepeatedWidget {
                        rows: "messages",
                        key: "id",
                    },
                },
            ],
            Self::Showcase => SHOWCASE,
        }
    }

    fn request(self) -> Value {
        let sites = self
            .declarations()
            .iter()
            .map(|d| {
                let provider = match d.kind {
                    Kind::Screen { source, .. } => source.to_string(),
                    Kind::RepeatedWidget { rows, key } => format!("{rows}.{key}"),
                    Kind::Widget if d.anchor == "pendulum" => "preview".into(),
                    Kind::Widget => d.anchor.to_string(),
                };
                json!({"anchor":d.anchor,"provider":provider})
            })
            .collect::<Vec<_>>();
        let artifacts = if self == Self::Showcase {
            "native-preview"
        } else {
            "none"
        };
        json!({"version":1,"profile":self.name(),"transport":"private-sample","artifacts":artifacts,"sites":sites})
    }

    pub fn report(self) -> Value {
        let mut report = self.request();
        report["binding_digest"] = self.digest().into();
        report["connected"] = false.into();
        report["arbitrary_widgets"] = false.into();
        report
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::Assistant => "Private sample transport. No production connection, arbitrary widgets or artifacts.",
            Self::Showcase => "Private sample transport. No production connection or arbitrary widgets. Interactive artifacts unavailable, native preview only.",
        }
    }

    pub fn digest(self) -> &'static str {
        match self {
            Self::Assistant => "e57513df4930ef287e38beedae994dd81817661ae61b373603c821c81fb09c98",
            Self::Showcase => "f2be910290cb9f82c01d2aa0baffb3348628d8e88183f3f8333325783765c103",
        }
    }

    pub fn validate(self, app: &App, p: &Plan) -> Result<Vec<Site>, String> {
        if app.payload.is_some()
            || app.world.is_some()
            || app.binding.is_some()
            || !app.images.empty()
            || !app.vectors.is_empty()
            || interactions(p, false) != Default::default()
        {
            return Err(
                "private regions require a dedicated presenter without additional providers".into(),
            );
        }
        let sites = resolve(p, self.declarations())?;
        let digest = self.signature(p)?;
        if digest != self.digest() {
            return Err(format!(
                "{} does not match the linked region policy {digest}",
                self.name()
            ));
        }
        Ok(sites)
    }

    // Use strings and field shapes instead of plan pool offsets so label edits
    // cannot perturb the binding. Include a type's nominal identity and order.
    fn signature(self, p: &Plan) -> Result<String, String> {
        let mut budget = 64;
        let mut sources = Vec::new();
        for s in p.sources.iter() {
            let params = s
                .params
                .iter()
                .map(|i| shape(p, p.source_param(i).ty, &mut budget))
                .collect::<Result<Vec<_>, _>>()?;
            sources.push(json!([p.str(s.name), params, shape(p, s.ty, &mut budget)?]));
        }
        let mut fetches = Vec::new();
        for f in p.fetches.iter() {
            fetches.push(json!([
                p.str(p.source(f.source).name),
                p.str(f.method),
                p.str(f.url),
                p.str(f.origin),
                p.fetch_parts(f.params).collect::<Vec<_>>(),
                p.fetch_parts(f.headers).collect::<Vec<_>>(),
                p.str(f.body),
                p.str(f.document),
                p.str(f.pointer)
            ]));
        }
        let args = |range: exact_plan::ArgsRange| {
            range
                .iter()
                .map(|i| p.code(p.arg(i).expr))
                .collect::<Vec<_>>()
        };
        let mut resources = Vec::new();
        for r in p.resources.iter() {
            resources.push(json!([
                p.str(r.name),
                p.str(r.source),
                shape(p, r.ty, &mut budget)?,
                r.keep,
                r.transient,
                r.reader,
                args(r.args),
                args(r.gate),
                args(r.each)
            ]));
        }
        let mut mutations = Vec::new();
        for m in p.mutations.iter() {
            let names = m
                .refreshes
                .iter()
                .map(|i| p.str(p.resource(p.mutation_refreshe(i).resource).name))
                .collect::<Vec<_>>();
            mutations.push(json!([
                p.str(m.name),
                shape(p, m.ty, &mut budget)?,
                names,
                m.mode as u8,
                m.then.is_some()
            ]));
        }
        let request = self.request();
        let sites = request["sites"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| (&s["anchor"], &s["provider"]))
            .collect::<Vec<_>>();
        let data = json!([
            request["version"],
            self.name(),
            request["transport"],
            request["artifacts"],
            sites,
            self.envelope(),
            sources,
            fetches,
            resources,
            mutations
        ]);
        Ok(format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&data).map_err(|e| e.to_string())?)
        ))
    }
}

pub(super) fn shape(p: &Plan, id: TypesId, budget: &mut u32) -> Result<Value, String> {
    *budget = budget
        .checked_sub(1)
        .ok_or("sample types exceed the linked registry")?;
    let ty = &p.types[id.0 as usize];
    let elem = ty.elem.map(|inner| shape(p, inner, budget)).transpose()?;
    let mut fields = Vec::new();
    for i in ty.fields.iter() {
        let f = p.field(i);
        fields.push((p.str(f.name), shape(p, f.ty, budget)?));
    }
    Ok(json!([ty.kind as u8, p.str(ty.name), elem, fields]))
}

pub(super) fn request(json: &Value) -> Result<Option<Profile>, String> {
    let Some(binding) = json.get("regions") else {
        return Ok(None);
    };
    PROFILES
        .into_iter()
        .find(|profile| profile.request() == *binding)
        .map(Some)
        .ok_or_else(|| "unsupported linked region declaration or transport".into())
}

pub fn decode(bytes: &[u8]) -> Result<(App, Plan), String> {
    let (mut header, payload) = unpack(bytes)?;
    let profile = PROFILES
        .into_iter()
        .find(|profile| header.schema.as_deref() == Some(profile.digest()))
        .ok_or("unknown Linux region binding")?;
    header.schema = None;
    header.app.regions = Some(profile);
    let p = Plan::decode(payload).map_err(|e| format!("{e:?}"))?;
    let app = validate_header::<false, true>(header, &p)?;
    profile.validate(&app, &p)?;
    Ok((app, p))
}
