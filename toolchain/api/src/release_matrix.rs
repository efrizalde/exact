//! Host×target release matrix, E7 distribution profiles, `PrivacyInfo.xcprivacy` generation,
//! and P15 1.0 GA stability inventory (`LLP 1209.002` D1–D3, `LLP 1209.008` D1, D3).

use crate::{Refusal, Result, Target};
use serde::{Deserialize, Serialize};

/// The exact five `LLP 1172.014` E7 release distribution profiles (`LLP 1209.002` D2).
/// `preview` is an unpromoted head state, never a sixth profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DistributionProfile {
    AppStore,
    Play,
    Enterprise,
    AppDrop,
    Direct,
}

impl DistributionProfile {
    pub const ALL: [Self; 5] = [
        Self::AppStore,
        Self::Play,
        Self::Enterprise,
        Self::AppDrop,
        Self::Direct,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AppStore => "app-store",
            Self::Play => "play",
            Self::Enterprise => "enterprise",
            Self::AppDrop => "app-drop",
            Self::Direct => "direct",
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        match raw.to_ascii_lowercase().as_str() {
            "app-store" | "appstore" | "app store" => Ok(Self::AppStore),
            "play" => Ok(Self::Play),
            "enterprise" => Ok(Self::Enterprise),
            "app-drop" | "appdrop" => Ok(Self::AppDrop),
            "direct" => Ok(Self::Direct),
            other => Err(Refusal::new(
                "release.unknown-profile",
                format!(
                    "unknown distribution profile {other:?}; use one of app-store, play, enterprise, app-drop, direct"
                ),
            )),
        }
    }

    /// Store profiles forbid shipping compiled native/Rust simulation code via OTA (`LLP 1209.002` D3).
    pub const fn permits_native_code_ota(self) -> bool {
        matches!(self, Self::Enterprise | Self::AppDrop | Self::Direct)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReleasePlatform {
    Web,
    Ios,
    Android,
    Macos,
    Windows,
    Linux,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostEnvironment {
    pub has_xcode: bool,
    pub has_android_sdk: bool,
    pub has_remote_ios_host: bool,
    pub game_module: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HostBuildMode {
    LocalNoPlatformSdk,
    LocalAndroidSdk,
    LocalXcode,
    #[serde(rename = "local-stamp")]
    LocalStampPrebuiltHost,
    RemotePrebuiltIosHost,
}

/// Evaluates the `LLP 1209.002` D1 + `LLP 1242` D1 iOS build mode fail-closed.
/// Development-flavor (`!release`) stampable iOS builds use `LocalStampPrebuiltHost`
/// on `x86_64-unknown-linux-gnu` and `aarch64-apple-darwin` without Xcode; every
/// `--release` build and every non-stampable build uses `plan_host_target`.
pub fn plan_ios_build_mode(
    host: Target,
    release: bool,
    stampable: bool,
    env: HostEnvironment,
) -> Result<HostBuildMode> {
    if !release && stampable && matches!(host, Target::LinuxX64 | Target::MacArm64) {
        return Ok(HostBuildMode::LocalStampPrebuiltHost);
    }
    plan_host_target(host, ReleasePlatform::Ios, env)
}

/// Evaluates the `LLP 1209.002` D1 developer host×target build matrix fail-closed.
pub fn plan_host_target(
    host: Target,
    target: ReleasePlatform,
    env: HostEnvironment,
) -> Result<HostBuildMode> {
    match target {
        ReleasePlatform::Web => Ok(HostBuildMode::LocalNoPlatformSdk),
        ReleasePlatform::Android => {
            if env.has_android_sdk {
                Ok(HostBuildMode::LocalAndroidSdk)
            } else {
                Err(Refusal::new(
                    "setup.missing-android-sdk",
                    format!("Install Android SDK Platform {} or later and set ANDROID_HOME to the SDK directory", crate::android_sdk::TARGET_SDK),
                ))
            }
        }
        ReleasePlatform::Ios => match host {
            Target::MacArm64 if env.has_xcode => Ok(HostBuildMode::LocalXcode),
            Target::MacArm64 if env.has_remote_ios_host => Ok(HostBuildMode::RemotePrebuiltIosHost),
            Target::MacArm64 => Err(Refusal::new(
                "setup.missing-xcode",
                "install Xcode for local iOS builds or configure an LLP 1172.010 E1 remote iOS host",
            )),
            Target::LinuxX64 | Target::LinuxArm64 | Target::WindowsX64 => {
                if env.has_remote_ios_host {
                    Ok(HostBuildMode::RemotePrebuiltIosHost)
                } else {
                    Err(Refusal::new(
                        "setup.remote-ios-required",
                        format!(
                            "{} builds iOS via a configured LLP 1172.010 E1 remote prebuilt host",
                            host.tag()
                        ),
                    ))
                }
            }
        },
        ReleasePlatform::Macos => match host {
            Target::MacArm64 if env.has_xcode => Ok(HostBuildMode::LocalXcode),
            _ => Err(Refusal::new(
                "setup.macos-requires-xcode",
                "macOS builds require an Apple Silicon macOS host with Xcode",
            )),
        },
        ReleasePlatform::Linux=>match host{
            Target::LinuxX64=>Ok(HostBuildMode::LocalStampPrebuiltHost),
            _=>Err(Refusal::new("setup.linux-requires-x64","Linux alpha builds require a Linux x86-64 machine with GTK 4")),
        },
        ReleasePlatform::Windows => match host {
            Target::WindowsX64 => Ok(HostBuildMode::LocalNoPlatformSdk),
            _ => Err(Refusal::new(
                "setup.windows-requires-msvc",
                "Windows builds require an x86_64-pc-windows-msvc host (conditional on LLP 1197 W1/W2)",
            )),
        },
    }
}

/// Generates Apple's `PrivacyInfo.xcprivacy` XML strictly from declared app grants (`LLP 1209.002` D2).
pub fn generate_privacy_manifest(grants: &[&str]) -> String {
    let mut apis = Vec::new();
    if grants
        .iter()
        .any(|g| g.starts_with("storage.") || g.starts_with("fs."))
    {
        apis.push(("NSPrivacyAccessedAPICategoryFileTimestamp", "C617.1"));
    }
    if grants
        .iter()
        .any(|g| g.starts_with("secret.") || g.starts_with("auth."))
    {
        apis.push(("NSPrivacyAccessedAPICategoryUserDefaults", "CA92.1"));
    }
    let mut entries = String::new();
    for (category, reason) in apis {
        entries.push_str(&format!(
            "    <dict>\n      <key>NSPrivacyAccessedAPIType</key>\n      <string>{category}</string>\n      <key>NSPrivacyAccessedAPITypeReasons</key>\n      <array>\n        <string>{reason}</string>\n      </array>\n    </dict>\n"
        ));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n\
<dict>\n\
  <key>NSPrivacyTracking</key>\n\
  <false/>\n\
  <key>NSPrivacyTrackingDomains</key>\n\
  <array/>\n\
  <key>NSPrivacyCollectedDataTypes</key>\n\
  <array/>\n\
  <key>NSPrivacyAccessedAPITypes</key>\n\
  <array>\n\
{entries}  </array>\n\
</dict>\n\
</plist>\n"
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StabilityStatus {
    Frozen,
    Experimental,
}

/// One row of the generated P15 1.0 GA stability inventory (`LLP 1209.008` D1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct StabilityRow {
    pub id: &'static str,
    pub family: &'static str,
    pub owner_llp: &'static str,
    pub status: StabilityStatus,
    pub freeze_gate: &'static str,
}

/// All nine public 1.0 surface families enumerated by `LLP 1209.008` D1 (`P15`).
pub const STABILITY_INVENTORY: [StabilityRow; 9] = [
    StabilityRow {
        id: "authoring-surface",
        family: "Primary authoring surface & CSS vocabulary",
        owner_llp: "LLP 1207 D6 / LLP 1209.009",
        status: StabilityStatus::Experimental,
        freeze_gate: "1.0.0-rc.1 after LLP 1207 D6 settles",
    },
    StabilityRow {
        id: "plan-format",
        family: "Plan IR format & per-cohort OTA compilation",
        owner_llp: "LLP 1172.014 / LLP 1209.008 D1",
        status: StabilityStatus::Frozen,
        freeze_gate: "1.0.0-rc.1 after 200-screen cold-load reading",
    },
    StabilityRow {
        id: "module-schema",
        family: "Native module schema & decentralized external package format",
        owner_llp: "LLP 1172.008 / LLP 1209.003 D3",
        status: StabilityStatus::Frozen,
        freeze_gate: "1.0.0-rc.1",
    },
    StabilityRow {
        id: "embedding-api",
        family: "Embedding API (ExactSession, ExactView, <exact-app>)",
        owner_llp: "LLP 1172.017 / LLP 1209.010 D1",
        status: StabilityStatus::Frozen,
        freeze_gate: "1.0.0-rc.1",
    },
    StabilityRow {
        id: "js-rust-logic-api",
        family: "TS & Rust logic APIs and E14 runtime floor",
        owner_llp: "LLP 1198.001 / LLP 1209.001 D1",
        status: StabilityStatus::Frozen,
        freeze_gate: "1.0.0-rc.1",
    },
    StabilityRow {
        id: "storage-driver-port",
        family: "External storage & sync driver port (C-ABI/Wasm)",
        owner_llp: "LLP 1203 D1 / LLP 1209.000 D2",
        status: StabilityStatus::Frozen,
        freeze_gate: "1.0.0-rc.1",
    },
    StabilityRow {
        id: "fault-telemetry-sink",
        family: "Release fault capture, symbolication, and RUM sink contract",
        owner_llp: "LLP 1209.004 D1-D3",
        status: StabilityStatus::Frozen,
        freeze_gate: "1.0.0-rc.1",
    },
    StabilityRow {
        id: "manifest-cli-envelope",
        family: "App manifest, toolchainRelease receipt, and CLI JSON envelopes",
        owner_llp: "LLP 1172.025 / LLP 1209.002",
        status: StabilityStatus::Frozen,
        freeze_gate: "1.0.0-rc.1",
    },
    StabilityRow {
        id: "store-wire-format",
        family: "Framework byte-store format & directional schema evolution",
        owner_llp: "LLP 1172.026.004 / LLP 1209.000 D3",
        status: StabilityStatus::Frozen,
        freeze_gate: "1.0.0-rc.1",
    },
];

/// Published multi-year OS, SDK, and security overlap policy (`LLP 1209.008` D3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct OsSupportPolicy {
    pub required_ga_platforms: &'static [&'static str],
    pub conditional_ga_platforms: &'static [&'static str],
    pub post_1_0_platforms: &'static [&'static str],
    pub prior_minor_overlap_months: u8,
    pub deprecation_min_minors: u8,
    pub deprecation_min_months: u8,
}

pub const BETA_OS_SUPPORT_POLICY: OsSupportPolicy = OsSupportPolicy {
    required_ga_platforms: &["web", "ios", "android", "macos"],
    conditional_ga_platforms: &["windows"],
    post_1_0_platforms: &["linux", "watchos", "tvos"],
    prior_minor_overlap_months: 6,
    deprecation_min_minors: 2,
    deprecation_min_months: 6,
};

#[cfg(test)]
#[path = "release_matrix_tests.rs"]
mod release_matrix_tests;
