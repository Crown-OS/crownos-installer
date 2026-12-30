//! What the install sets up for the chosen AI level: the apps of the level
//! that the release's repository has, their user units and groups, the
//! acceleration stack, and `/etc/crownos/ai.ron`.
//!
//! The apps download with the other online packages. `crownos-setup`
//! installs the ones that the install could not download, and enables their
//! user units when they arrive.

use crate::engine::ai_level::LevelApps;
use crownos_setup_tasks::tasks::online_packages::ONLINE_USER_UNITS_PATH;

use super::ai::{AI_CONFIG_PATH, AiPlan};
use super::ai_level::{AiApp, AiFeature, AiLevel};
use super::exec::Cmd;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiSetup {
    pub level: AiLevel,
    /// The apps of the level that the release's repository has.
    pub apps: Vec<AiApp>,
    /// The acceleration stack, when the level uses AI and the release ships
    /// it.
    pub acceleration: Option<AiPlan>,
}

impl AiSetup {
    /// The setup for `level`, with only the apps whose package is in
    /// `repository_packages` and that run on this machine.
    pub fn new(
        level: AiLevel,
        repository_packages: &[&str],
        has_nvidia_gpu: bool,
        acceleration: Option<AiPlan>,
    ) -> Self {
        Self {
            level,
            apps: level
                .apps()
                .filter(|app| {
                    repository_packages.contains(&app.package) && app.runs_on(has_nvidia_gpu)
                })
                .copied()
                .collect(),
            acceleration,
        }
    }

    /// The app packages, then the acceleration meta-packages.
    pub fn packages(&self) -> impl Iterator<Item = &'static str> {
        self.apps
            .iter()
            .map(|app| app.package)
            .chain(self.acceleration.iter().flat_map(AiPlan::packages))
    }

    pub fn user_units(&self) -> impl Iterator<Item = &'static str> {
        self.apps
            .iter()
            .flat_map(|app| app.user_units.iter().copied())
    }

    /// The groups the user joins, without duplicates.
    pub fn user_groups(&self) -> Vec<&'static str> {
        let mut groups: Vec<&'static str> = self
            .apps
            .iter()
            .flat_map(|app| app.user_groups.iter().copied())
            .collect();
        groups.sort_unstable();
        groups.dedup();
        groups
    }

    /// The features whose main app is set up.
    pub fn features(&self) -> Vec<AiFeature> {
        AiFeature::ALL
            .into_iter()
            .filter(|feature| {
                feature
                    .main_app()
                    .is_some_and(|app| self.apps.contains(app))
            })
            .collect()
    }

    /// `/etc/crownos/ai.ron`. Later releases read `level` with the variant
    /// names `Off`, `Minimal` and `Advanced`.
    pub fn config(&self) -> String {
        let fields = self
            .acceleration
            .as_ref()
            .map(AiPlan::config_fields)
            .unwrap_or_default();
        format!("(\n    level: {:?},\n{fields})\n", self.level)
    }

    /// Writes the config and the list of user units for `crownos-setup`, and
    /// enables each unit for every user. A unit whose package did not
    /// download yet is enabled by `crownos-setup` when the package arrives.
    /// Then fetches what the acceleration stack needs.
    pub fn commands(&self, root: &str) -> Vec<Cmd> {
        let mut commands = vec![Cmd::WriteFile {
            path: format!("{root}{AI_CONFIG_PATH}"),
            contents: self.config(),
        }];
        let units: Vec<&str> = self.user_units().collect();
        if !units.is_empty() {
            commands.push(Cmd::WriteFile {
                path: format!("{root}{ONLINE_USER_UNITS_PATH}"),
                contents: units.iter().map(|unit| format!("{unit}\n")).collect(),
            });
        }
        commands.extend(units.iter().map(|unit| {
            Cmd::best_effort(Cmd::chroot(
                root,
                "systemctl",
                &["--global", "enable", "--", unit],
            ))
        }));
        if let Some(acceleration) = &self.acceleration {
            commands.extend(acceleration.fetch_commands(root));
        }
        commands
    }
}

#[cfg(test)]
mod tests {
    use crownos_config::system::ai::{AiConfig, Backend};
    use serde::Deserialize;

    use super::*;
    use crate::engine::ai::ai_plan;
    use crate::util::pci::{Accelerator, AcceleratorKind, AcceleratorVendor};

    const EVERY_APP: &[&str] = &[
        "crowndictator",
        "crowndictator-cuda",
        "crownos-voice",
        "crownos-voice-onnx",
        "suja",
        "crownos-inference",
        "crownos-visual-context-engine",
        "crownos-computer-use",
        "crownos-secrets-manager",
    ];

    const NVIDIA_GPU: bool = true;
    const NO_NVIDIA_GPU: bool = false;

    const RTX_4090: Accelerator = Accelerator {
        vendor: AcceleratorVendor::Nvidia,
        kind: AcceleratorKind::Gpu,
        device_id: 0x2684,
    };

    /// The part of the file that later releases read for the level.
    #[derive(Debug, Deserialize, PartialEq)]
    enum WrittenLevel {
        Off,
        Minimal,
        Advanced,
    }

    #[derive(Deserialize)]
    struct LevelOnly {
        level: WrittenLevel,
    }

    fn written_level(config: &str) -> WrittenLevel {
        ron::from_str::<LevelOnly>(config)
            .unwrap_or_else(|error| panic!("{error}: {config}"))
            .level
    }

    #[test]
    fn only_the_apps_in_the_repository_are_set_up() {
        let setup = AiSetup::new(
            AiLevel::Advanced,
            &["suja", "crownos-voice"],
            NVIDIA_GPU,
            None,
        );
        assert_eq!(
            setup.packages().collect::<Vec<_>>(),
            ["crownos-voice", "suja"]
        );
        assert_eq!(
            setup.features(),
            [AiFeature::VoiceEnhancement, AiFeature::Assistant]
        );
    }

    #[test]
    fn the_cuda_apps_are_set_up_only_with_an_nvidia_gpu() {
        let packages = |has_nvidia_gpu| {
            AiSetup::new(AiLevel::Advanced, EVERY_APP, has_nvidia_gpu, None)
                .packages()
                .collect::<Vec<_>>()
        };
        assert_eq!(packages(NVIDIA_GPU), EVERY_APP);
        assert_eq!(
            packages(NO_NVIDIA_GPU),
            [
                "crowndictator",
                "crownos-voice",
                "crownos-voice-onnx",
                "crownos-inference",
                "crownos-visual-context-engine",
                "crownos-computer-use",
                "crownos-secrets-manager",
            ]
        );
        let without_nvidia = AiSetup::new(AiLevel::Advanced, EVERY_APP, NO_NVIDIA_GPU, None);
        assert!(!without_nvidia.features().contains(&AiFeature::Assistant));
        assert!(
            !without_nvidia
                .user_units()
                .any(|unit| unit == "sujad.service")
        );
    }

    #[test]
    fn the_apps_and_the_acceleration_metas_are_downloaded() {
        let setup = AiSetup::new(
            AiLevel::Minimal,
            EVERY_APP,
            NO_NVIDIA_GPU,
            Some(ai_plan(&[])),
        );
        assert_eq!(
            setup.packages().collect::<Vec<_>>(),
            [
                "crowndictator",
                "crownos-voice",
                "crownos-voice-onnx",
                "crownos-ai-cpu"
            ]
        );
    }

    #[test]
    fn off_writes_only_the_level() {
        let setup = AiSetup::new(AiLevel::Off, EVERY_APP, NO_NVIDIA_GPU, None);
        assert_eq!(setup.config(), "(\n    level: Off,\n)\n");
        let commands = setup.commands("/mnt");
        let [Cmd::WriteFile { path, .. }] = commands.as_slice() else {
            panic!("only the config is written: {commands:?}");
        };
        assert_eq!(path, "/mnt/etc/crownos/ai.ron");
    }

    #[test]
    fn the_config_is_valid_ron_with_the_level_for_every_level() {
        for (level, written) in [
            (AiLevel::Off, WrittenLevel::Off),
            (AiLevel::Minimal, WrittenLevel::Minimal),
            (AiLevel::Advanced, WrittenLevel::Advanced),
        ] {
            for acceleration in [None, Some(ai_plan(&[RTX_4090]))] {
                let config = AiSetup::new(level, EVERY_APP, NVIDIA_GPU, acceleration).config();
                assert_eq!(written_level(&config), written, "{config}");
            }
        }
    }

    #[test]
    fn the_installed_system_reads_the_acceleration_beside_the_level() {
        let config = AiSetup::new(
            AiLevel::Advanced,
            EVERY_APP,
            NVIDIA_GPU,
            Some(ai_plan(&[RTX_4090])),
        )
        .config();
        let read: AiConfig = ron::from_str(&config).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(
            read.backends,
            [Backend::Maxine, Backend::Cuda, Backend::Cpu]
        );
        assert_eq!(read.accelerators.len(), 1);
    }

    #[test]
    fn the_user_units_are_recorded_and_enabled_for_every_user() {
        let setup = AiSetup::new(AiLevel::Minimal, EVERY_APP, NO_NVIDIA_GPU, None);
        let log: Vec<String> = setup
            .commands("/mnt")
            .iter()
            .map(ToString::to_string)
            .collect();
        assert!(
            log.iter().any(|line| line.starts_with(
                "cat > /mnt/etc/crownos/online-user-units <<'EOF'\n\
                 crowndictator.service\ncrown-voiced.socket\ncrown-voiced.service\n"
            )),
            "{log:#?}"
        );
        for unit in [
            "crowndictator.service",
            "crown-voiced.socket",
            "crown-voiced.service",
        ] {
            assert!(
                log.iter().any(|line| line
                    == &format!(
                        "arch-chroot /mnt systemctl --global enable -- {unit}  # allowed to fail"
                    )),
                "{unit}: {log:#?}"
            );
        }
    }

    #[test]
    fn dictation_puts_the_user_in_the_input_group() {
        assert_eq!(
            AiSetup::new(AiLevel::Minimal, EVERY_APP, NO_NVIDIA_GPU, None).user_groups(),
            ["input"]
        );
        assert!(
            AiSetup::new(AiLevel::Off, EVERY_APP, NO_NVIDIA_GPU, None)
                .user_groups()
                .is_empty()
        );
        assert!(
            AiSetup::new(AiLevel::Advanced, &["suja"], NVIDIA_GPU, None)
                .user_groups()
                .is_empty(),
            "no dictation app, no input group"
        );
    }
}
