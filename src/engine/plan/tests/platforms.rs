use super::*;
use crate::engine::media::{KERNEL_ARGUMENTS_PATH, MODELS_PATH, PLATFORM_PATH};

fn image(id: &str, architecture: &str, models: &str) -> fixture::FakeSystem {
    let manifest = format!(
        "platform = \"{id}\"\narchitecture = \"{architecture}\"\n{}",
        fixture::FIXTURE_MANIFEST.replace(
            "\"crownbar\",",
            &format!("\"crownbar\", \"crownos-base\", \"crownos-platform-{id}\",")
        )
    );
    let base_packages = if architecture == "aarch64" {
        fixture::FIXTURE_INSTALL_BASE.replace("linux\n", "linux-aarch64\narchlinuxarm-keyring\n")
    } else {
        fixture::FIXTURE_INSTALL_BASE.to_owned()
    };
    fixture::machine(fixture::FINDMNT_JSON_IN_RAM)
        .with_file("fixture-architecture", architecture)
        .with_file("fixture-models", models)
        .with_file(PLATFORM_PATH, id)
        .with_file(MODELS_PATH, models)
        .with_file(
            KERNEL_ARGUMENTS_PATH,
            if id == "snapdragon" {
                "clk_ignore_unused pd_ignore_unused\n"
            } else {
                ""
            },
        )
        .with_file(base::MANIFEST_LIVE_PATH, &manifest)
        .with_file(base::INSTALL_BASE_LIVE_PATH, &base_packages)
}

fn migration(id: &str, host: &str) -> Oobe {
    let mut handoff = payload();
    handoff.platform = id.to_owned();
    handoff.host_os = host.to_owned();
    handoff
}

fn removable(snapshot: &SystemSnapshot) -> IsoInput<'_> {
    IsoInput {
        snapshot,
        disk: "/dev/sda".to_owned(),
        region_start_sector: FREE_START / 512,
        account: account(),
        locale: Locale::default(),
        ids: ids(),
        edits: vec![],
        ai_level: AiLevel::Off,
        windows_apps: WindowsApps::Disabled,
        gaming: Gaming::Disabled,
        browser: Browser::Chromium,
        developer_tools: DeveloperTools::default(),
        android_apps: AndroidApps::Disabled,
    }
}

#[test]
fn each_linux_and_windows_migration_uses_its_own_esp() -> anyhow::Result<()> {
    for (id, architecture, model) in [
        ("x86_64", "x86_64", "PC"),
        ("arm64", "aarch64", "ARM board"),
        ("snapdragon", "aarch64", "Laptop\nvendor,model"),
    ] {
        let snapshot = probe::probe(&image(id, architecture, model))?;
        for host in ["windows", "linux"] {
            let handoff = migration(id, host);
            let decoded = Oobe::from_json(&handoff.to_json()?)?;
            let plan = plan_against(&snapshot, decoded)?;
            assert_eq!(plan.esp.path, "/dev/sda5");
            assert_eq!(plan.root.path, "/dev/sda6");
            assert!(plan.file_level_devices().is_empty());
            assert_eq!(plan.destructive_devices(), ["/dev/sda5", "/dev/sda6"]);
            let log = commands(&plan);
            for required in [
                "crownos-base",
                &format!("crownos-platform-{id}"),
                &format!("https://download.crownos.org/repo/{id}/v0.1.12/$arch"),
            ] {
                assert!(log.contains(required), "missing {required}");
            }
            assert!(!log.contains("/dev/sda1"));
            assert!(!log.contains("/dev/sda3"));
            if architecture == "aarch64" {
                verify_arm(&log);
                assert_eq!(
                    log.contains("rw clk_ignore_unused pd_ignore_unused"),
                    id == "snapdragon"
                );
            } else {
                verify_x86(&log);
            }
        }
        let plan = plan_iso(&removable(&snapshot))?;
        assert!(plan.boot_partition.is_some());
        if architecture == "aarch64" {
            verify_arm(&commands(&plan));
        } else {
            verify_x86(&commands(&plan));
        }
    }
    Ok(())
}

fn verify_arm(log: &str) {
    for expected in [
        TYPE_LINUX_ROOT_ARM64,
        "linux-aarch64",
        "archlinuxarm-keyring",
        "systemd-bootaa64.efi",
        "BOOTAA64.EFI",
        "Architecture = aarch64",
        "/efi/loader/entries",
        "default crownos.efi",
        "/efi/EFI/Linux/crownos.efi",
        "root=PARTUUID=12345678-1234-1234-1234-123456789abc rw",
    ] {
        assert!(log.contains(expected), "ARM command missing {expected}");
    }
    assert!(log.matches("/usr/bin/crownos-esp-kernel install").count() >= 2);
    let (before, entry) = log
        .split_once("efibootmgr --create")
        .unwrap_or_else(|| panic!("missing firmware entry in {log}"));
    assert!(before.contains("test -s /efi/EFI/Linux/crownos.efi"));
    assert!(
        entry
            .lines()
            .next()
            .is_some_and(|line| line.ends_with("# allowed to fail"))
    );
    for forbidden in [
        TYPE_LINUX_ROOT_X86_64,
        "refind",
        "BOOTX64.EFI",
        "lib32-",
        "[multilib]",
        "/boot/vmlinuz-linux",
    ] {
        assert!(!log.contains(forbidden), "ARM command contains {forbidden}");
    }
}

fn verify_x86(log: &str) {
    for expected in [
        TYPE_LINUX_ROOT_X86_64,
        "refind_x64.efi",
        "BOOTX64.EFI",
        "[multilib]",
    ] {
        assert!(log.contains(expected), "x86 command missing {expected}");
    }
    assert!(!log.contains("BOOTAA64"));
}

#[test]
fn intel_mac_only_uses_unallocated_space_and_its_own_loader() -> anyhow::Result<()> {
    let snapshot = probe::probe(&image("mac-intel", "x86_64", "MacBookPro14,1"))?;
    let mut target = removable(&snapshot);
    let plan = plan_iso(&target)?;
    verify_x86(&commands(&plan));
    assert!(commands(&plan).contains("crownos-platform-mac-intel"));
    assert!(!commands(&plan).contains("efibootmgr --create"));
    assert!(plan_against(&snapshot, payload()).is_err());
    target.edits.push(crate::engine::disks::DiskOp::Delete {
        disk: "/dev/sda".to_owned(),
        number: 4,
        path: "/dev/sda4".to_owned(),
        partuuid: Some(STAGING_PARTUUID.to_owned()),
        size_bytes: GIB,
    });
    assert!(matches!(plan_iso(&target), Err(Refusal::Incompatible(_))));
    Ok(())
}

#[test]
fn no_generic_pc_or_arm_fallback_for_apple_or_unknown_models() {
    for system in [
        image("x86_64", "x86_64", "MacBookPro14,1"),
        image("mac-intel", "x86_64", "PC"),
        image("mac-intel", "x86_64", "MacBookPro16,2"),
        image("apple-silicon", "aarch64", "apple,device"),
        image("arm64", "aarch64", "apple,device"),
        image("arm64", "aarch64", "ARM board").with_file(MODELS_PATH, "ARM"),
        image("snapdragon", "aarch64", "vendor,model").with_file(MODELS_PATH, "qcom,soc"),
        image("arm64", "aarch64", ""),
        image("snapdragon", "aarch64", "qcom,x1e80100"),
        image("snapdragon", "aarch64", "Laptop").with_file(KERNEL_ARGUMENTS_PATH, ""),
        image("arm64", "aarch64", "ARM board")
            .with_file(KERNEL_ARGUMENTS_PATH, "root=PARTUUID=other"),
        image("arm64", "x86_64", "PC"),
        image("arm64", "aarch64", "ARM board").with_file("fixture-architecture", "x86_64"),
        image("snapdragon", "aarch64", "ARM board").with_file(PLATFORM_PATH, "arm64"),
        image("x86_64", "x86_64", "PC")
            .with_file(base::MANIFEST_LIVE_PATH, fixture::FIXTURE_MANIFEST),
    ] {
        assert!(probe::probe(&system).is_err());
    }
    let dmi_and_dt = image("snapdragon", "aarch64", "Laptop A\nvendor,product-one")
        .with_file(MODELS_PATH, "vendor,product-one");
    assert!(probe::probe(&dmi_and_dt).is_ok());
}

#[test]
fn mismatched_release_disk_and_ambiguous_identifiers_stop_the_plan() -> anyhow::Result<()> {
    let mut snapshot = probe::probe(&image("arm64", "aarch64", "ARM board"))?;
    let handoff = migration("arm64", "linux");
    assert!(plan_against(&snapshot, payload()).is_err());
    let mut legacy = payload();
    legacy.schema_version = 1;
    assert!(plan_against(&snapshot, legacy).is_err());
    let mut changed = handoff.clone();
    changed.release_version = "0.1.11".to_owned();
    assert!(plan_against(&snapshot, changed).is_err());
    let mut changed = handoff.clone();
    changed.target.logical_sector_size = 4096;
    assert!(plan_against(&snapshot, changed).is_err());
    let mut changed = handoff.clone();
    changed.target.disk_guid = Some(ids().root_partuuid);
    assert!(plan_against(&snapshot, changed).is_err());
    let mut cloned = snapshot.clone();
    cloned.disks.push(snapshot.disks[0].clone());
    assert!(plan_against(&cloned, handoff.clone()).is_err());
    snapshot.disks[0].partitions[3].label = Some("PERSONAL".to_owned());
    assert!(plan_against(&snapshot, handoff).is_err());
    Ok(())
}

#[test]
fn wrong_or_online_only_platform_packages_stop_the_plan() -> anyhow::Result<()> {
    let mut snapshot = probe::probe(&image("arm64", "aarch64", "ARM board"))?;
    snapshot
        .published_online
        .push("crownos-platform-arm64".to_owned());
    assert!(plan_iso(&removable(&snapshot)).is_err());
    snapshot.published_online.clear();
    snapshot.published_packages = Some(vec!["crownos-base".to_owned()]);
    assert!(plan_iso(&removable(&snapshot)).is_err());
    snapshot.published_packages = Some(vec!["crownos-platform-arm64".to_owned()]);
    assert!(plan_iso(&removable(&snapshot)).is_err());
    snapshot.published_packages = Some(vec![
        "crownos-base".to_owned(),
        "crownos-platform-arm64".to_owned(),
        "crownos-platform-x86_64".to_owned(),
    ]);
    assert!(plan_iso(&removable(&snapshot)).is_err());
    Ok(())
}

#[test]
fn arm_never_enables_x86_only_services() -> anyhow::Result<()> {
    let snapshot = probe::probe(&image("arm64", "aarch64", "ARM board"))?;
    let mut input = removable(&snapshot);
    input.gaming = Gaming::Enabled;
    input.windows_apps = WindowsApps::Enabled;
    input.browser = Browser::Chrome;
    input.developer_tools.cursor = true;
    let log = commands(&plan_iso(&input)?);
    for service in [
        base::GAMING_SERVICE,
        base::WINDOWS_APPS_SERVICE,
        "browser: Chrome",
        "cursor: true",
    ] {
        assert!(!log.contains(service), "ARM enabled {service}");
    }
    Ok(())
}
