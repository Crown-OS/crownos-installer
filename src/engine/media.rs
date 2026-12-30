//! Match the live kernel, image identity, and the computer before planning any writes.

use anyhow::{Context, Result, ensure};
use install_platform::{Architecture, Platform, SNAPDRAGON_KERNEL_ARGUMENTS};
use toml_edit::DocumentMut;

use super::probe::System;

pub const PLATFORM_PATH: &str = "/usr/lib/crownos/platform";
pub const MODELS_PATH: &str = "/usr/lib/crownos/models";
pub const KERNEL_ARGUMENTS_PATH: &str = "/usr/lib/crownos/kernel-arguments";
pub const SECURE_BOOT_VARIABLE: &str =
    "/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c";
const DMI_VENDOR: &str = "/sys/class/dmi/id/sys_vendor";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Image {
    pub platform: Platform,
    pub legacy: bool,
}

impl Image {
    pub fn architecture(self) -> Architecture {
        match self.platform {
            Platform::X86_64 | Platform::MacIntel => Architecture::X86_64,
            Platform::Arm64 | Platform::Snapdragon | Platform::AppleSilicon => {
                Architecture::Aarch64
            }
        }
    }

    pub fn is_arm(self) -> bool {
        self.architecture() == Architecture::Aarch64
    }

    pub fn kernel_arguments(self, system: &dyn System) -> Result<String> {
        if !self.is_arm() {
            return Ok(String::new());
        }
        let arguments = system
            .read_file(KERNEL_ARGUMENTS_PATH)
            .context("Missing ARM boot parameters")?;
        let parameters = arguments.split_ascii_whitespace().collect::<Vec<_>>();
        let expected: &[&str] = if self.platform == Platform::Snapdragon {
            &SNAPDRAGON_KERNEL_ARGUMENTS
        } else {
            &[]
        };
        ensure!(
            parameters
                .iter()
                .all(|parameter| expected.contains(parameter)),
            "The ARM image has unsupported boot parameters."
        );
        ensure!(
            expected
                .iter()
                .all(|required| parameters.contains(required)),
            "This image lacks the Snapdragon boot parameters."
        );
        Ok(expected.join(" "))
    }

    pub fn detect(system: &dyn System, manifest: Option<&str>) -> Result<Self> {
        let document = manifest
            .unwrap_or_default()
            .parse::<DocumentMut>()
            .context("Cannot read the release manifest")?;
        let marker = system
            .exists(PLATFORM_PATH)
            .then(|| system.read_file(PLATFORM_PATH))
            .transpose()?;
        let legacy = marker.is_none()
            && !document.contains_key("platform")
            && !document.contains_key("architecture");
        let platform = if legacy {
            Platform::X86_64
        } else {
            let id = marker
                .as_deref()
                .context("Missing image platform identifier")?
                .trim();
            ensure!(
                document.get("platform").and_then(|item| item.as_str()) == Some(id),
                "This image and its manifest have different platforms."
            );
            [
                Platform::X86_64,
                Platform::MacIntel,
                Platform::Arm64,
                Platform::Snapdragon,
            ]
            .into_iter()
            .find(|platform| platform.id() == id)
            .context("This image cannot install CrownOS through UEFI on this computer.")?
        };
        let image = Self { platform, legacy };
        let architecture = if image.is_arm() { "aarch64" } else { "x86_64" };
        ensure!(
            legacy
                || document.get("architecture").and_then(|item| item.as_str())
                    == Some(architecture),
            "The manifest has the wrong processor architecture."
        );
        let machine = system.hardware()?;
        ensure!(
            machine.architecture == architecture,
            "This image needs a {architecture} computer."
        );
        let is_apple = system
            .read_file(DMI_VENDOR)
            .is_ok_and(|vendor| vendor.starts_with("Apple"))
            || machine
                .models
                .iter()
                .any(|model| is_mac(model) || model.starts_with("apple,"));
        ensure!(
            is_apple == (platform == Platform::MacIntel),
            "Apple computers need the matching Mac installer."
        );
        if platform != Platform::X86_64 {
            let allowed = system
                .read_file(MODELS_PATH)
                .context("Missing supported computer models")?;
            ensure!(
                machine.models.iter().any(|model| {
                    !model.is_empty()
                        && !model.starts_with("qcom,")
                        && allowed.lines().any(|line| line.trim() == model)
                        && (platform != Platform::MacIntel || is_mac(model) && !has_t2(model))
                }),
                "This image does not support this computer model."
            );
        }
        Ok(image)
    }
}

pub struct Hardware {
    pub architecture: String,
    pub models: Vec<String>,
}

fn is_mac(model: &str) -> bool {
    [
        "MacBook",
        "MacPro",
        "iMac",
        "Macmini",
        "MacStudio",
        "Mac1",
        "Mac2",
    ]
    .iter()
    .any(|prefix| model.starts_with(prefix))
}

/// Intel models with the Apple T2 Security Chip require a different boot environment.
fn has_t2(model: &str) -> bool {
    [
        "MacBookPro15,",
        "MacBookPro16,",
        "MacBookAir8,",
        "MacBookAir9,",
        "Macmini8,",
        "iMacPro1,",
        "iMac20,",
        "MacPro7,",
    ]
    .iter()
    .any(|family| model.starts_with(family))
}
