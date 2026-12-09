//! How much AI the installed system gets, and where its models may run.
//!
//! The level decides which AI features the new system sets up. The apps and
//! models of every feature except the wallpaper depth effect are large, so
//! they are not on the live image: they download after installation.
//!
//! - [`AiLevel::Off`]: only what needs no download and reads nothing on the
//!   screen.
//! - [`AiLevel::Minimal`]: voice tools that run when the user asks.
//! - [`AiLevel::Advanced`]: adds the features that see the user's work and act
//!   for them.

pub use crate::oobe::AiLevel;
use crate::oobe::{AiFeatures, Install};

/// The group whose members can read `/dev/input`.
const INPUT_GROUP: &str = "input";

/// One package of an AI feature, with what each user needs to use it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AiApp {
    /// An optional package of the CrownOS repository.
    pub package: &'static str,
    /// The user units of the package, enabled for every user.
    pub user_units: &'static [&'static str],
    /// The groups the user must be in.
    pub user_groups: &'static [&'static str],
    /// The package runs only on an NVIDIA GPU of the Turing generation or
    /// later, because it uses CUDA.
    pub needs_nvidia_gpu: bool,
}

impl AiApp {
    pub const fn runs_on(&self, has_nvidia_gpu: bool) -> bool {
        has_nvidia_gpu || !self.needs_nvidia_gpu
    }
}

const DICTATOR: AiApp = AiApp {
    package: "crowndictator",
    user_units: &["crowndictator.service"],
    user_groups: &[INPUT_GROUP],
    needs_nvidia_gpu: false,
};
const DICTATOR_CUDA: AiApp = AiApp {
    package: "crowndictator-cuda",
    user_units: &[],
    user_groups: &[],
    needs_nvidia_gpu: true,
};
/// `crown-voice-models.service` has no `[Install]` section: the drop-in of
/// `crownos-voice-onnx` pulls it in.
const VOICE: AiApp = AiApp {
    package: "crownos-voice",
    user_units: &["crown-voiced.socket", "crown-voiced.service"],
    user_groups: &[],
    needs_nvidia_gpu: false,
};
const VOICE_ONNX: AiApp = AiApp {
    package: "crownos-voice-onnx",
    user_units: &[],
    user_groups: &[],
    needs_nvidia_gpu: false,
};
/// `suja-models.service` has no `[Install]` section: `sujad.service` pulls it
/// in.
const SUJA: AiApp = AiApp {
    package: "suja",
    user_units: &["sujad.service"],
    user_groups: &[],
    needs_nvidia_gpu: true,
};
/// The local model server that Suja and other apps ask. Its GPU backends are
/// optional, so it also runs on the CPU.
const INFERENCE: AiApp = AiApp {
    package: "crownos-inference",
    user_units: &["crownos-inferenced.service"],
    user_groups: &[],
    needs_nvidia_gpu: false,
};
const VISUAL_CONTEXT: AiApp = AiApp {
    package: "crownos-visual-context-engine",
    user_units: &["crown-contextd.service", "crown-context-inferd.socket"],
    user_groups: &[],
    needs_nvidia_gpu: false,
};
const COMPUTER_USE: AiApp = AiApp {
    package: "crownos-computer-use",
    user_units: &["crownos-computer-use.service"],
    user_groups: &[],
    needs_nvidia_gpu: false,
};
const SECRETS: AiApp = AiApp {
    package: "crownos-secrets-manager",
    user_units: &["crownos-secretsd.service"],
    user_groups: &[],
    needs_nvidia_gpu: false,
};

impl AiLevel {
    pub const ALL: [Self; 3] = [Self::Off, Self::Minimal, Self::Advanced];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Minimal => "Minimal",
            Self::Advanced => "Advanced",
        }
    }

    pub const fn summary(self) -> &'static str {
        match self {
            Self::Off => "No downloads. Nothing reads your screen.",
            Self::Minimal => "Voice tools that run when you ask.",
            Self::Advanced => "Help that knows what you are working on.",
        }
    }

    pub fn includes(self, feature: AiFeature) -> bool {
        self >= feature.minimum_level()
    }

    /// Every app of the features this level includes.
    pub fn apps(self) -> impl Iterator<Item = &'static AiApp> {
        AiFeature::ALL
            .into_iter()
            .filter(move |feature| self.includes(*feature))
            .flat_map(AiFeature::apps)
    }

    /// Whether the install sets up AI acceleration at all.
    pub const fn features(self) -> AiFeatures {
        match self {
            Self::Off => AiFeatures::Disabled,
            Self::Minimal | Self::Advanced => AiFeatures::Enabled,
        }
    }
}

/// A payload answers only "AI or not". "AI" means the minimal level, because
/// nobody chose the features that read the screen.
impl From<AiFeatures> for AiLevel {
    fn from(features: AiFeatures) -> Self {
        match features {
            AiFeatures::Disabled => Self::Off,
            AiFeatures::Enabled => Self::Minimal,
        }
    }
}

/// The level a payload chose, or the one its older yes or no answer means.
impl From<&Install> for AiLevel {
    fn from(install: &Install) -> Self {
        install
            .ai_level
            .unwrap_or_else(|| install.ai_features.into())
    }
}

/// One AI feature of CrownOS, in the order the AI page lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiFeature {
    WallpaperDepth,
    Dictation,
    VoiceEnhancement,
    Assistant,
    ScreenMemory,
    ComputerUse,
}

impl AiFeature {
    pub const ALL: [Self; 6] = [
        Self::WallpaperDepth,
        Self::Dictation,
        Self::VoiceEnhancement,
        Self::Assistant,
        Self::ScreenMemory,
        Self::ComputerUse,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::WallpaperDepth => "Wallpaper depth effect",
            Self::Dictation => "Voice dictation",
            Self::VoiceEnhancement => "Voice enhancement",
            Self::Assistant => "Suja voice assistant (GPU)",
            Self::ScreenMemory => "Screen memory",
            Self::ComputerUse => "Computer use for coding agents",
        }
    }

    /// The packages the feature installs, its main app first. The wallpaper
    /// depth effect is part of the desktop.
    pub const fn apps(self) -> &'static [AiApp] {
        match self {
            Self::WallpaperDepth => &[],
            Self::Dictation => &[DICTATOR, DICTATOR_CUDA],
            Self::VoiceEnhancement => &[VOICE, VOICE_ONNX],
            Self::Assistant => &[SUJA, INFERENCE],
            Self::ScreenMemory => &[VISUAL_CONTEXT],
            Self::ComputerUse => &[COMPUTER_USE, SECRETS],
        }
    }

    /// The app the feature is named after.
    pub fn main_app(self) -> Option<&'static AiApp> {
        self.apps().first()
    }

    /// Whether the feature works on this machine: it needs no package, or
    /// its main app runs here.
    pub fn runs_on(self, has_nvidia_gpu: bool) -> bool {
        self.main_app()
            .is_none_or(|app| app.runs_on(has_nvidia_gpu))
    }

    /// The name the AI page shows: a feature that does not work on this
    /// machine says what it needs.
    pub fn label(self, has_nvidia_gpu: bool) -> &'static str {
        match self {
            Self::Assistant if !self.runs_on(has_nvidia_gpu) => {
                "Suja voice assistant (needs an NVIDIA GPU)"
            }
            _ => self.name(),
        }
    }

    /// The least level that includes the feature.
    pub const fn minimum_level(self) -> AiLevel {
        match self {
            Self::WallpaperDepth => AiLevel::Off,
            Self::Dictation | Self::VoiceEnhancement => AiLevel::Minimal,
            Self::Assistant | Self::ScreenMemory | Self::ComputerUse => AiLevel::Advanced,
        }
    }
}

/// Where the models of the AI features may run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModelSource {
    /// Nothing leaves this machine.
    #[default]
    OnDevice,
    /// Larger models in the cloud may be used.
    CloudAllowed,
}

impl ModelSource {
    pub const ALL: [Self; 2] = [Self::OnDevice, Self::CloudAllowed];

    pub const fn name(self) -> &'static str {
        match self {
            Self::OnDevice => "On this device only",
            Self::CloudAllowed => "Allow cloud models",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_level_includes_everything_the_level_below_it_does() {
        for feature in AiFeature::ALL {
            let levels: Vec<bool> = AiLevel::ALL
                .iter()
                .map(|level| level.includes(feature))
                .collect();
            assert!(
                levels.windows(2).all(|pair| pair[0] <= pair[1]),
                "{feature:?}"
            );
        }
    }

    #[test]
    fn off_keeps_only_the_wallpaper_depth_effect_and_advanced_keeps_everything() {
        let off: Vec<AiFeature> = AiFeature::ALL
            .into_iter()
            .filter(|feature| AiLevel::Off.includes(*feature))
            .collect();
        assert_eq!(off, [AiFeature::WallpaperDepth]);
        assert!(
            AiFeature::ALL
                .iter()
                .all(|feature| AiLevel::Advanced.includes(*feature))
        );
    }

    #[test]
    fn only_off_installs_no_ai_acceleration() {
        assert_eq!(AiLevel::Off.features(), AiFeatures::Disabled);
        assert_eq!(AiLevel::Minimal.features(), AiFeatures::Enabled);
        assert_eq!(AiLevel::Advanced.features(), AiFeatures::Enabled);
    }

    #[test]
    fn a_payload_that_asked_for_ai_gets_the_minimal_level() {
        assert_eq!(AiLevel::from(AiFeatures::Disabled), AiLevel::Off);
        assert_eq!(AiLevel::from(AiFeatures::Enabled), AiLevel::Minimal);
    }

    #[test]
    fn a_payload_without_a_level_follows_its_ai_features_and_a_level_wins() {
        let json = r#"{"auto_install":false,"allocated_bytes":1,"swap":{"kind":"none"},
                       "keep_windows":true,"ai_features":"enabled"}"#;
        let mut install: Install = serde_json::from_str(json).expect("an old payload parses");
        assert_eq!(AiLevel::from(&install), AiLevel::Minimal);
        install.ai_level = Some(AiLevel::Advanced);
        assert_eq!(AiLevel::from(&install), AiLevel::Advanced);
    }

    fn packages(level: AiLevel) -> Vec<&'static str> {
        level.apps().map(|app| app.package).collect()
    }

    #[test]
    fn each_level_installs_the_packages_of_its_features() {
        assert!(packages(AiLevel::Off).is_empty());
        assert_eq!(
            packages(AiLevel::Minimal),
            [
                "crowndictator",
                "crowndictator-cuda",
                "crownos-voice",
                "crownos-voice-onnx"
            ]
        );
        assert_eq!(
            packages(AiLevel::Advanced),
            [
                "crowndictator",
                "crowndictator-cuda",
                "crownos-voice",
                "crownos-voice-onnx",
                "suja",
                "crownos-inference",
                "crownos-visual-context-engine",
                "crownos-computer-use",
                "crownos-secrets-manager",
            ]
        );
    }

    #[test]
    fn only_the_cuda_packages_need_an_nvidia_gpu() {
        let cuda_only: Vec<&str> = AiLevel::Advanced
            .apps()
            .filter(|app| !app.runs_on(false))
            .map(|app| app.package)
            .collect();
        assert_eq!(cuda_only, ["crowndictator-cuda", "suja"]);
        assert!(AiLevel::Advanced.apps().all(|app| app.runs_on(true)));
    }

    #[test]
    fn the_assistant_says_that_it_needs_an_nvidia_gpu() {
        for feature in AiFeature::ALL {
            assert!(feature.runs_on(true), "{feature:?}");
            assert_eq!(
                feature.runs_on(false),
                feature != AiFeature::Assistant,
                "{feature:?}"
            );
        }
        assert_eq!(
            AiFeature::Assistant.label(true),
            AiFeature::Assistant.name()
        );
        assert_eq!(
            AiFeature::Assistant.label(false),
            "Suja voice assistant (needs an NVIDIA GPU)"
        );
    }

    #[test]
    fn only_dictation_needs_the_input_group() {
        for feature in AiFeature::ALL {
            let needs_input = feature
                .apps()
                .iter()
                .any(|app| app.user_groups.contains(&INPUT_GROUP));
            assert_eq!(needs_input, feature == AiFeature::Dictation, "{feature:?}");
        }
    }
}
