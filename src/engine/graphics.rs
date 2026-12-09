//! The graphics drivers a machine gets, decided from its GPUs.
//!
//! Mesa and the 64-bit Vulkan drivers come with the desktop. This adds the
//! 32-bit drivers Steam and Wine need, the NVIDIA driver the GPU supports and
//! the hybrid-graphics tools. The live image bundles these packages for offline
//! installation.

use crate::util::pci::{Accelerator, AcceleratorVendor, NvidiaGeneration};

use super::exec::Cmd;

const MESA_32BIT: &str = "lib32-mesa";
const RADEON_VULKAN_32BIT: &str = "lib32-vulkan-radeon";
const INTEL_VULKAN_32BIT: &str = "lib32-vulkan-intel";
const NOUVEAU_VULKAN_32BIT: &str = "lib32-vulkan-nouveau";

/// The open kernel modules prebuilt for `linux`.
const NVIDIA_OPEN_PACKAGES: &[&str] = &[
    "nvidia-open",
    "nvidia-utils",
    "lib32-nvidia-utils",
    PRIME_RUN,
];

/// `prime-run`, which starts a program on the NVIDIA GPU.
const PRIME_RUN: &str = "nvidia-prime";

const SWITCHEROO: &str = "switcheroo-control";
/// Tells launchers which GPU a program that prefers the other one should use.
pub const SWITCHEROO_SERVICE: &str = "switcheroo-control.service";

const NVIDIA_MODPROBE_CONF: &str = "/etc/modprobe.d/crownos-nvidia.conf";
const NVIDIA_MODPROBE_OPTIONS: &str = "options nvidia_drm modeset=1 fbdev=1\n";

/// Which kernel driver runs an NVIDIA GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NvidiaDriver {
    Open,
    /// The open NVIDIA modules require Turing or later.
    Nouveau,
}

impl NvidiaDriver {
    fn for_generation(generation: NvidiaGeneration) -> Self {
        match generation {
            NvidiaGeneration::TuringOrLater => Self::Open,
            NvidiaGeneration::MaxwellToVolta | NvidiaGeneration::PreMaxwell => Self::Nouveau,
        }
    }
}

/// The graphics packages and services a machine gets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GraphicsPlan {
    /// The driver for the machine's NVIDIA GPUs, if it has any.
    pub nvidia_driver: Option<NvidiaDriver>,
    /// Installed with the base system, from the live image's offline repository.
    pub offline_packages: Vec<&'static str>,
    pub multi_gpu: bool,
}

impl GraphicsPlan {
    pub fn needs_setup(&self) -> bool {
        self.nvidia_driver == Some(NvidiaDriver::Open)
    }

    /// The unit to enable in the installed system.
    pub fn service(&self) -> Option<&'static str> {
        self.multi_gpu.then_some(SWITCHEROO_SERVICE)
    }

    /// Enable kernel mode setting for the open NVIDIA driver.
    pub fn commands(&self, root: &str) -> Vec<Cmd> {
        if !self.needs_setup() {
            return Vec::new();
        }
        vec![Cmd::WriteFile {
            path: format!("{root}{NVIDIA_MODPROBE_CONF}"),
            contents: NVIDIA_MODPROBE_OPTIONS.to_owned(),
        }]
    }
}

/// The graphics stack for a machine with these accelerators.
pub fn graphics_plan(accelerators: &[Accelerator]) -> GraphicsPlan {
    let gpus: Vec<&Accelerator> = accelerators.iter().filter(|a| a.is_gpu()).collect();
    let has_vendor = |vendor| gpus.iter().any(|gpu| gpu.vendor == vendor);
    let nvidia_driver = gpus
        .iter()
        .filter_map(|gpu| gpu.nvidia_generation())
        .min()
        .map(NvidiaDriver::for_generation);
    let mesa_vulkan = [
        (has_vendor(AcceleratorVendor::Amd), RADEON_VULKAN_32BIT),
        (has_vendor(AcceleratorVendor::Intel), INTEL_VULKAN_32BIT),
        (
            nvidia_driver.is_some_and(|driver| driver != NvidiaDriver::Open),
            NOUVEAU_VULKAN_32BIT,
        ),
    ]
    .into_iter()
    .filter_map(|(present, package)| present.then_some(package));
    let mut offline_packages: Vec<&'static str> = mesa_vulkan.collect();
    if !offline_packages.is_empty() {
        offline_packages.push(MESA_32BIT);
    }
    let multi_gpu = gpus.len() > 1;
    if multi_gpu {
        offline_packages.push(SWITCHEROO);
    }
    if nvidia_driver == Some(NvidiaDriver::Open) {
        offline_packages.extend(NVIDIA_OPEN_PACKAGES);
    }
    offline_packages.sort_unstable();
    GraphicsPlan {
        nvidia_driver,
        offline_packages,
        multi_gpu,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::pci::AcceleratorKind;

    const fn gpu(vendor: AcceleratorVendor, device_id: u16) -> Accelerator {
        Accelerator {
            vendor,
            kind: AcceleratorKind::Gpu,
            device_id,
        }
    }

    const RTX_4060_LAPTOP: Accelerator = gpu(AcceleratorVendor::Nvidia, 0x28e0);
    const GTX_1080: Accelerator = gpu(AcceleratorVendor::Nvidia, 0x1b80);
    const GTX_780: Accelerator = gpu(AcceleratorVendor::Nvidia, 0x1004);
    const RADEON_7900_XTX: Accelerator = gpu(AcceleratorVendor::Amd, 0x744c);
    const RAPTOR_LAKE_IGPU: Accelerator = gpu(AcceleratorVendor::Intel, 0xa7a0);
    const METEOR_LAKE_NPU: Accelerator = Accelerator {
        vendor: AcceleratorVendor::Intel,
        kind: AcceleratorKind::Npu,
        device_id: 0x7d1d,
    };

    fn writes_modeset(plan: &GraphicsPlan) -> bool {
        plan.commands("/mnt").iter().any(|command| {
            matches!(command, Cmd::WriteFile { path, contents }
                if path == "/mnt/etc/modprobe.d/crownos-nvidia.conf"
                    && contents.contains("nvidia_drm modeset=1 fbdev=1"))
        })
    }

    #[test]
    fn an_nvidia_laptop_with_an_intel_igpu_gets_the_open_driver_and_prime() {
        let plan = graphics_plan(&[RAPTOR_LAKE_IGPU, RTX_4060_LAPTOP]);
        assert_eq!(plan.nvidia_driver, Some(NvidiaDriver::Open));
        assert_eq!(
            plan.offline_packages,
            [
                "lib32-mesa",
                "lib32-nvidia-utils",
                "lib32-vulkan-intel",
                "nvidia-open",
                "nvidia-prime",
                "nvidia-utils",
                "switcheroo-control",
            ]
        );
        assert_eq!(plan.service(), Some(SWITCHEROO_SERVICE));
        assert!(writes_modeset(&plan));
    }

    #[test]
    fn an_amd_desktop_gets_the_32_bit_mesa_drivers_only() {
        let plan = graphics_plan(&[RADEON_7900_XTX]);
        assert_eq!(plan.nvidia_driver, None);
        assert_eq!(plan.offline_packages, ["lib32-mesa", "lib32-vulkan-radeon"]);
        assert_eq!(plan.service(), None);
        assert!(!plan.needs_setup());
        assert!(plan.commands("/mnt").is_empty());
    }

    #[test]
    fn an_nvidia_only_desktop_needs_no_mesa_or_switcheroo() {
        let plan = graphics_plan(&[RTX_4060_LAPTOP]);
        assert!(!plan.offline_packages.contains(&MESA_32BIT));
        assert!(!plan.offline_packages.contains(&SWITCHEROO));
        assert_eq!(plan.service(), None);
    }

    #[test]
    fn pascal_gets_nouveau_from_the_offline_repository() {
        let plan = graphics_plan(&[GTX_1080]);
        assert_eq!(plan.nvidia_driver, Some(NvidiaDriver::Nouveau));
        assert_eq!(
            plan.offline_packages,
            ["lib32-mesa", "lib32-vulkan-nouveau"]
        );
        assert!(plan.commands("/mnt").is_empty());
    }

    #[test]
    fn kepler_stays_on_nouveau() {
        let plan = graphics_plan(&[GTX_780]);
        assert_eq!(plan.nvidia_driver, Some(NvidiaDriver::Nouveau));
        assert_eq!(
            plan.offline_packages,
            ["lib32-mesa", "lib32-vulkan-nouveau"]
        );
        assert!(!writes_modeset(&plan));
    }

    #[test]
    fn mixed_nvidia_generations_get_the_driver_that_runs_both() {
        let plan = graphics_plan(&[GTX_1080, RTX_4060_LAPTOP]);
        assert_eq!(plan.nvidia_driver, Some(NvidiaDriver::Nouveau));
        assert!(!plan.offline_packages.contains(&"nvidia-utils"));
    }

    #[test]
    fn an_npu_is_not_a_second_gpu() {
        let plan = graphics_plan(&[RAPTOR_LAKE_IGPU, METEOR_LAKE_NPU]);
        assert_eq!(plan.service(), None);
        assert_eq!(plan.offline_packages, ["lib32-mesa", "lib32-vulkan-intel"]);
    }

    #[test]
    fn two_mesa_gpus_get_switcheroo() {
        let plan = graphics_plan(&[RADEON_7900_XTX, RAPTOR_LAKE_IGPU]);
        assert_eq!(plan.service(), Some(SWITCHEROO_SERVICE));
        assert!(plan.offline_packages.contains(&SWITCHEROO));
    }

    #[test]
    fn no_gpu_means_nothing_to_add() {
        assert_eq!(graphics_plan(&[]), GraphicsPlan::default());
    }
}
