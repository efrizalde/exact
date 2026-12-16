//! Session-owned workers for declared HTTP reads (LLP 1231.000 D7).
use crate::{Http, HttpAnswer};
use exact_core_engine::Capability;
use exact_engine_api::{FailureKind, Reply, Work};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use ureq::tls::{RootCerts, TlsConfig};

struct Read {
    url: String,
    accept: String,
    #[cfg(feature = "sends")]
    query: Option<Vec<u8>>,
    answer: Answer,
}

enum Answer {
    Data(HttpAnswer),
    Png(Box<dyn FnOnce(Option<exact_linux_api::Raster>) + Send>),
}

pub struct Reads(mpsc::SyncSender<Read>);

pub(crate) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_global(Some(Duration::from_secs(15)))
        .proxy(None)
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
}

impl Reads {
    pub fn open() -> Result<Self, String> {
        let (tx, rx) = mpsc::sync_channel::<Read>(16);
        let rx = Arc::new(Mutex::new(rx));
        let agent = agent();
        for _ in 0..4 {
            let agent = agent.clone();
            let rx = rx.clone();
            std::thread::Builder::new()
                .name("exact-read".into())
                .spawn(move || loop {
                    // Release the receiver before waiting on the network.
                    let next = rx.lock().unwrap().recv();
                    let Ok(job) = next else { break };
                    let read = || {
                        #[cfg(feature = "sends")]
                        if let Some(body) = job.query {
                            return send(&agent, "POST", &job.url, &body).unwrap_or_else(failure);
                        }
                        fetch(&agent, &job.url, &job.accept).unwrap_or_else(failure)
                    };
                    match job.answer {
                        Answer::Data(data) if !data.closed() => data.give(read()),
                        Answer::Data(_) => (),
                        Answer::Png(done) => done(match read() {
                            Reply::Response { body, .. } => exact_linux_api::raster(&body).ok(),
                            _ => None,
                        }),
                    }
                })
                .map_err(|e| e.to_string())?;
        }
        Ok(Self(tx))
    }
}

impl Http for Reads {
    fn image(
        &self,
        url: String,
        answer: Box<dyn FnOnce(Option<exact_linux_api::Raster>) + Send>,
    ) -> bool {
        exact_linux_api::read_url(&url)
            && self
                .0
                .try_send(Read {
                    url,
                    accept: "image/png, image/jpeg, image/webp".into(),
                    #[cfg(feature = "sends")]
                    query: None,
                    answer: Answer::Png(answer),
                })
                .is_ok()
    }

    fn submit(&mut self, work: &Work<Capability>, answer: HttpAnswer) {
        let accepted = match work.headers.as_slice() {
            [(name, value)] if name.eq_ignore_ascii_case("accept") => Some(value),
            _ => None,
        };
        let Some(accept) = accepted.filter(|_| {
            work.method == "GET" && work.body.is_empty() && exact_linux_api::read_url(&work.url)
        }) else {
            return answer.give(refused("request outside the Linux read provider"));
        };
        let job = Read {
            url: work.url.clone(),
            accept: accept.clone(),
            answer: Answer::Data(answer),
            #[cfg(feature = "sends")]
            query: None,
        };
        self.queue(job);
    }
}

impl Reads {
    #[cfg(feature = "sends")]
    pub(crate) fn query(&self, url: String, body: Vec<u8>, answer: HttpAnswer) {
        self.queue(Read {
            url,
            accept: "application/json".into(),
            answer: Answer::Data(answer),
            query: Some(body),
        });
    }

    fn queue(&self, job: Read) {
        if let Err(e) = self.0.try_send(job) {
            let job = match e {
                mpsc::TrySendError::Full(job) | mpsc::TrySendError::Disconnected(job) => job,
            };
            if let Answer::Data(data) = job.answer {
                data.give(refused("Linux read queue unavailable"));
            }
        }
    }
}

fn fetch(agent: &ureq::Agent, url: &str, accept: &str) -> Result<Reply, ureq::Error> {
    response(agent.get(url).header("Accept", accept).call()?)
}

#[cfg(feature = "sends")]
pub(crate) fn send(
    agent: &ureq::Agent,
    method: &str,
    url: &str,
    body: &[u8],
) -> Result<Reply, ureq::Error> {
    let request = match method {
        "POST" => agent.post(url),
        "PATCH" => agent.patch(url),
        _ => return Ok(refused("unsupported Linux submission")),
    }
    .header("Accept", "application/json");
    response(if body.is_empty() {
        request.send_empty()?
    } else {
        request
            .header("Content-Type", "application/json")
            .send(body)?
    })
}

pub(crate) fn response(
    mut response: ureq::http::Response<ureq::Body>,
) -> Result<Reply, ureq::Error> {
    let status = response.status().as_u16();
    let headers = response
        .headers()
        .iter()
        .filter_map(|(k, v)| Some((k.to_string(), v.to_str().ok()?.to_owned())))
        .collect();
    let body = response
        .body_mut()
        .with_config()
        .limit(8 * 1024 * 1024)
        .read_to_vec()?;
    Ok(Reply::Response {
        status,
        headers,
        body,
    })
}

pub(crate) fn refused(message: &str) -> Reply {
    Reply::Failed {
        kind: FailureKind::Refused,
        message: message.into(),
    }
}

pub(crate) fn failure(error: ureq::Error) -> Reply {
    let kind = match error {
        ureq::Error::Timeout(_) => FailureKind::Timeout,
        ureq::Error::BodyExceedsLimit(_) | ureq::Error::LargeResponseHeader(..) => {
            return refused("HTTP response exceeded its limit")
        }
        _ => FailureKind::Network,
    };
    Reply::Failed {
        kind,
        message: "HTTP request failed".into(),
    }
}
