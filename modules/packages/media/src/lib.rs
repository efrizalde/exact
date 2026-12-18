//! `@exact/media`: Unified audio, video, and live camera capture session graph with
//! separate removable `audio` and `camera` capability slices
//! (LLP 1172.008.000 §3.5, `1172.008.000/closure-scoped-providers`).
//!
//! Audio-only capture links zero camera units and requires zero camera grants.
//! All durations are standardized to milliseconds, raw PCM ring taps stream over
//! `LossTolerantStream` with explicit ordered `Gap` overrun records, and embedded
//! live viewfinder views on Windows and Linux stay declared refusals gated on
//! LLP 1185.003 E1.
#![forbid(unsafe_code)]

pub mod native;

#[cfg(test)]
mod tests;

use exact_module_door::streams::{LossTolerantRecord, LossTolerantStream};
use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};

pub const PACKAGE_ID: &str = "@exact/media";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AudioCodec {
    Rfc6716Voice,
    Aac,
    Pcm16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcmChunk {
    pub seq: u64,
    pub sample_rate_hz: u32,
    pub channels: u8,
    pub duration_ms: u32,
    /// Peak amplitude in millibels-normalized `[0..=1000]` for event-driven waveforms.
    pub peak_permille: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordingOutput {
    pub container: String,
    pub duration_ms: u64,
    pub has_audio: bool,
    pub has_video: bool,
    pub fragmented_mp4: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaError {
    Destroyed,
    AlreadyRecording,
    NotRecording,
    InvalidConfig(String),
    Unavailable(String),
}

/// Session-scoped capture session supporting simultaneous audio+video, audio-only,
/// millisecond durations, and bounded `LossTolerantStream` PCM ring taps.
pub struct CaptureSession {
    destroyed: bool,
    recording: bool,
    has_audio: bool,
    has_video: bool,
    codec: AudioCodec,
    started_at_ms: u64,
    pcm_tap: LossTolerantStream<PcmChunk>,
}

impl CaptureSession {
    pub fn new(pcm_ring_capacity: u32) -> Self {
        Self {
            destroyed: false,
            recording: false,
            has_audio: false,
            has_video: false,
            codec: AudioCodec::Aac,
            started_at_ms: 0,
            pcm_tap: LossTolerantStream::new(pcm_ring_capacity),
        }
    }

    pub fn start_recording(
        &mut self,
        has_audio: bool,
        has_video: bool,
        codec: AudioCodec,
        now_ms: u64,
    ) -> Result<(), MediaError> {
        if self.destroyed {
            return Err(MediaError::Destroyed);
        }
        if self.recording {
            return Err(MediaError::AlreadyRecording);
        }
        if !has_audio && !has_video {
            return Err(MediaError::InvalidConfig(
                "recording requires at least audio or video track".into(),
            ));
        }
        self.recording = true;
        self.has_audio = has_audio;
        self.has_video = has_video;
        self.codec = codec;
        self.started_at_ms = now_ms;
        Ok(())
    }

    /// Pushes one audio render chunk into the bounded `LossTolerantStream` PCM ring tap;
    /// overflows coalesce into explicit ordered `Gap` records instead of blocking audio threads.
    pub fn push_pcm_chunk(&mut self, chunk: PcmChunk) -> Result<(), MediaError> {
        if self.destroyed {
            return Err(MediaError::Destroyed);
        }
        self.pcm_tap.push(chunk);
        Ok(())
    }

    /// Drains available PCM frames and explicit `Gap` records for event-driven waveform rendering.
    pub fn drain_pcm_tap(&mut self, max_batch: usize) -> Vec<LossTolerantRecord<PcmChunk>> {
        let mut out = Vec::new();
        let _ = self.pcm_tap.drain_batch(max_batch, |batch| {
            out.extend_from_slice(batch);
            Ok(())
        });
        out
    }

    pub fn stop_recording(&mut self, now_ms: u64) -> Result<RecordingOutput, MediaError> {
        if self.destroyed {
            return Err(MediaError::Destroyed);
        }
        if !self.recording {
            return Err(MediaError::NotRecording);
        }
        self.recording = false;
        Ok(RecordingOutput {
            container: "mp4".into(),
            duration_ms: now_ms.saturating_sub(self.started_at_ms),
            has_audio: self.has_audio,
            has_video: self.has_video,
            fragmented_mp4: true,
        })
    }

    pub fn destroy(&mut self) {
        self.destroyed = true;
        self.recording = false;
        self.pcm_tap.end();
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Unified audio, video, and live camera capture with separate audio/camera link units."
            .into(),
        allowed_profiles: vec![],
        coordinators: vec![CoordinatorDecl {
            name: "audio-capture-session".into(),
            policy: CoordinatorPolicy::Share,
        }],
        shapes: vec![ShapeDecl {
            name: "RecordingOutput".into(),
            fields: vec![
                FieldDecl {
                    name: "durationMs".into(),
                    ty: TypeRef::Int {
                        min: Some(0),
                        max: None,
                    },
                    optional: false,
                    doc: "Total captured duration in milliseconds.".into(),
                },
                FieldDecl {
                    name: "fragmentedMp4".into(),
                    ty: TypeRef::Bool,
                    optional: false,
                    doc: "Whether crash-safe fragmented MP4 framing was written.".into(),
                },
                FieldDecl {
                    name: "path".into(),
                    ty: TypeRef::String {
                        max_bytes: Some(128),
                    },
                    optional: true,
                    doc: "Temporary app file until removal or session end.".into(),
                },
            ],
            doc: "Completed media recording.".into(),
        }],
        enums: vec![EnumDecl {
            name: "AudioCodec".into(),
            members: vec!["rfc6716-voice".into(), "aac".into(), "pcm16".into()],
            doc: "Audio recording codec.".into(),
        }],
        slices: vec![
            SliceDecl {
                name: "audio".into(),
                link_unit: "exact_pkg_media_audio".into(),
                shared_rust_core: Some("exact-pkg-media".into()),
                host_services: vec![],
                grants: vec![GrantSpec::Capability {
                    name: "media.microphone".into(),
                }],
                contributions: vec![
                    BundleContribution::InfoPlist {
                        key: "NSMicrophoneUsageDescription".into(),
                        value: "Record audio.".into(),
                    },
                    BundleContribution::AndroidPermission {
                        name: "android.permission.RECORD_AUDIO".into(),
                    },
                ],
                required_config_keys: vec![],
                doc: "Audio recording and loss-tolerant PCM ring tap (zero camera grants).".into(),
            },
            SliceDecl {
                name: "camera".into(),
                link_unit: "exact_pkg_media_camera".into(),
                shared_rust_core: Some("exact-pkg-media".into()),
                host_services: vec![],
                grants: vec![GrantSpec::Capability {
                    name: "media.camera".into(),
                }],
                contributions: vec![
                    BundleContribution::InfoPlist {
                        key: "NSCameraUsageDescription".into(),
                        value: "Capture photos and video.".into(),
                    },
                    BundleContribution::AndroidPermission {
                        name: "android.permission.CAMERA".into(),
                    },
                ],
                required_config_keys: vec![],
                doc: "Live camera viewfinder and simultaneous audio+video capture.".into(),
            },
        ],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Macos, Target::Android, Target::Web],
            targets: vec![
                TargetSupport {
                    target: Target::Ios,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("AVCaptureSession".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Attended,
                },
                TargetSupport {
                    target: Target::Macos,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("AVCaptureSession".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Attended,
                },
                TargetSupport {
                    target: Target::Android,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("CameraXRecorder".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Attended,
                },
                TargetSupport {
                    target: Target::Web,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("MediaRecorder".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Windows,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some(
                        "Embedded live viewfinder views are gated on LLP 1185.003 E1.".into(),
                    ),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Attended,
                },
                TargetSupport {
                    target: Target::Linux,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some(
                        "Embedded live viewfinder views are gated on LLP 1185.003 E1.".into(),
                    ),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Attended,
                },
                TargetSupport {
                    target: Target::Tvos,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some("No local camera or microphone capture on tvOS.".into()),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Attended,
                },
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            OperationDecl {
                name: "startAudioRecording".into(),
                slice: "audio".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![],
                result: TypeRef::Unit,
                errors: vec!["AlreadyRecording".into(), "Unavailable".into()],
                resources: vec![ResourceKey::new(PACKAGE_ID, "microphone")],
                coordinators: vec!["audio-capture-session".into()],
                contention: ContentionPolicy::Busy,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![GrantSpec::Capability {
                    name: "media.microphone".into(),
                }],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Start audio-only recording without touching camera slice.".into(),
            },
            OperationDecl {
                name: "stopAudioRecording".into(),
                slice: "audio".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![],
                result: TypeRef::Named {
                    name: "RecordingOutput".into(),
                },
                errors: vec![
                    "NotRecording".into(),
                    "DurationExceeded".into(),
                    "PayloadTooLarge".into(),
                    "RecordingFailed".into(),
                ],
                resources: vec![ResourceKey::new(PACKAGE_ID, "microphone")],
                coordinators: vec!["audio-capture-session".into()],
                contention: ContentionPolicy::Busy,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![GrantSpec::Capability {
                    name: "media.microphone".into(),
                }],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Finish the recording and return its metadata and available app file.".into(),
            },
            OperationDecl {
                name: "takePhoto".into(),
                slice: "camera".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![],
                result: TypeRef::String {
                    max_bytes: Some(1024),
                },
                errors: vec!["CameraUnavailable".into()],
                resources: vec![ResourceKey::new(PACKAGE_ID, "camera")],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![GrantSpec::Capability {
                    name: "media.camera".into(),
                }],
                requires_user_activation: false,
                requires_foreground: true,
                doc: "Capture a still photo from the live camera session.".into(),
            },
        ],
        published_values: vec![],
        streams: vec![StreamDecl {
            name: "pcmTap".into(),
            slice: "audio".into(),
            item: TypeRef::Bytes {
                max_bytes: Some(65536),
            },
            contract: StreamContract::LossTolerant {
                capacity: PCM_TAP_CAPACITY,
            },
            grants: vec![GrantSpec::Capability {
                name: "media.microphone".into(),
            }],
            doc: "Zero-blocking raw PCM ring tap with explicit Gap records on overrun.".into(),
        }],
        views: vec![ViewDecl {
            name: "Viewfinder".into(),
            slice: "camera".into(),
            props: vec![],
            commands: vec![ViewCommandDecl {
                name: "setZoom".into(),
                args: vec![FieldDecl {
                    name: "factor".into(),
                    ty: TypeRef::Float {
                        min: Some(1.0),
                        max: Some(20.0),
                    },
                    optional: false,
                    doc: "Camera zoom factor.".into(),
                }],
                replay: ViewReplayPolicy::CoalesceLatest,
                doc: "Adjust live viewfinder zoom.".into(),
            }],
            events: vec![],
            grants: vec![GrantSpec::Capability {
                name: "media.camera".into(),
            }],
            doc: "Live camera preview surface.".into(),
        }],
        activation_roots: vec![],
    }
}

/// Declared `pcmTap` ring capacity. The manifest's `LossTolerant` contract and
/// `MediaReducer`'s default ring both read it, so the reducer models the declared stream.
/// A `configurePcmRing` stimulus overrides it per session (the overrun parity test uses 2).
pub const PCM_TAP_CAPACITY: u32 = 32;

#[derive(Clone, Default)]
pub struct MediaReducer;

impl L1Reducer for MediaReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({
                "recording": false,
                "pcmCapacity": PCM_TAP_CAPACITY,
                "nextProducerSeq": 1,
                "nextDeliverySeq": 1,
                "pcmRing": [],
                "pendingGap": null,
            }),
            durable: json!({}),
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        let mut next = state.clone();
        match input {
            ReducerInput::Call {
                request_id,
                operation,
                ..
            } if operation == "startAudioRecording" => {
                let result = if next.session["recording"] == json!(true) {
                    Err("AlreadyRecording".to_string())
                } else {
                    next.session["recording"] = json!(true);
                    next.session["startedAtMs"] = json!(env.now_ms);
                    next.session["recordedBoxes"] = Json::Null;
                    Ok(Json::Null)
                };
                (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result,
                    }],
                )
            }
            ReducerInput::Call {
                request_id,
                operation,
                ..
            } if operation == "stopAudioRecording" => {
                let result = if next.session["recording"] == json!(true) {
                    let started = next.session["startedAtMs"].as_u64().unwrap_or(env.now_ms);
                    let duration = env.now_ms.saturating_sub(started);
                    next.session["recording"] = json!(false);
                    // Fragmented framing is a `moof` box among the recorded file's top-level
                    // boxes, as every target's adapter reads them.
                    let fragmented = next.session["recordedBoxes"]
                        .as_array()
                        .is_some_and(|boxes| boxes.iter().any(|b| b == "moof"));
                    let limit = crate::native::MAX_RECORDING_DURATION_MS;
                    if env.target == Target::Web && duration > limit {
                        Err("DurationExceeded".into())
                    } else {
                        let mut output = json!({
                            "durationMs": duration.min(limit),
                            "fragmentedMp4": fragmented,
                        });
                        if env.target == Target::Web {
                            output["path"] = json!(format!("app:/tmp/{request_id}"));
                        }
                        Ok(output)
                    }
                } else {
                    Err("NotRecording".to_string())
                };
                (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result,
                    }],
                )
            }
            ReducerInput::Call {
                request_id,
                operation,
                ..
            } if operation == "takePhoto" => (
                next,
                vec![ReducerEffect::Reply {
                    request_id: *request_id,
                    result: Ok(json!("doc:/1/photo.jpg")),
                }],
            ),
            // The top-level box types of the file the platform recorder wrote, observed as the
            // recording stops.
            ReducerInput::Stimulus { kind, payload } if kind == "recordedBoxes" => {
                next.session["recordedBoxes"] = payload["boxes"].clone();
                (next, vec![])
            }
            ReducerInput::Stimulus { kind, payload } if kind == "configurePcmRing" => {
                if let Some(cap) = payload.get("capacity").and_then(|v| v.as_u64()) {
                    next.session["pcmCapacity"] = json!(cap.max(1));
                }
                (next, vec![])
            }
            ReducerInput::Stimulus { kind, payload } if kind == "pcmChunk" => {
                let cap = next.session["pcmCapacity"]
                    .as_u64()
                    .unwrap_or(u64::from(PCM_TAP_CAPACITY))
                    .max(1) as usize;
                let seq = next.session["nextProducerSeq"].as_u64().unwrap_or(1);
                next.session["nextProducerSeq"] = json!(seq + 1);
                let mut ring = next.session["pcmRing"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                if ring.len() >= cap {
                    let evicted = ring.remove(0);
                    let lost_seq = evicted["producerSeq"].as_u64().unwrap_or(seq);
                    if next.session["pendingGap"].is_null() {
                        next.session["pendingGap"] = json!({
                            "first": lost_seq,
                            "last": lost_seq,
                        });
                    } else {
                        next.session["pendingGap"]["last"] = json!(lost_seq);
                    }
                }
                ring.push(json!({
                    "producerSeq": seq,
                    "chunk": payload,
                }));
                next.session["pcmRing"] = Json::Array(ring);
                (next, vec![])
            }
            ReducerInput::StreamTick { stream_name } if stream_name == "pcmTap" => {
                let mut delivery_seq = next.session["nextDeliverySeq"].as_u64().unwrap_or(1);
                let mut effects = Vec::new();
                if let Some(gap) = next.session["pendingGap"].as_object() {
                    let first = gap.get("first").and_then(|v| v.as_u64()).unwrap_or(1);
                    let last = gap.get("last").and_then(|v| v.as_u64()).unwrap_or(first);
                    let record: LossTolerantRecord<PcmChunk> = LossTolerantRecord::Gap {
                        dropped_count: last - first + 1,
                        first_lost_seq: first,
                        last_lost_seq: last,
                        delivery_seq,
                    };
                    delivery_seq += 1;
                    effects.push(ReducerEffect::EmitStream {
                        stream_name: "pcmTap".into(),
                        item: serde_json::to_value(record).unwrap_or(Json::Null),
                    });
                    next.session["pendingGap"] = Json::Null;
                }
                let ring = next.session["pcmRing"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                for entry in ring {
                    let producer_seq = entry["producerSeq"].as_u64().unwrap_or(1);
                    if let Ok(chunk) = serde_json::from_value::<PcmChunk>(entry["chunk"].clone()) {
                        let record = LossTolerantRecord::Item {
                            producer_seq,
                            delivery_seq,
                            value: chunk,
                        };
                        delivery_seq += 1;
                        effects.push(ReducerEffect::EmitStream {
                            stream_name: "pcmTap".into(),
                            item: serde_json::to_value(record).unwrap_or(Json::Null),
                        });
                    }
                }
                next.session["pcmRing"] = json!([]);
                next.session["nextDeliverySeq"] = json!(delivery_seq);
                (next, effects)
            }
            _ => (next, vec![]),
        }
    }
}
