//! ARM installations always have their own ESP. Keep the host's fallback loader intact.

use super::exec::Cmd;

pub const UKI: &str = "/efi/EFI/Linux/crownos.efi";
const LOADER: &str = "systemd-bootaa64.efi";

pub fn root_configuration(root: &str, partuuid: &str, cmdline: &str) -> [Cmd; 2] {
    [
        Cmd::WriteFile {
            path: format!("{root}/etc/kernel/cmdline"),
            contents: format!("{cmdline}\n"),
        },
        Cmd::WriteFile {
            path: format!("{root}/etc/crownos-root-partuuid"),
            contents: format!("{partuuid}\n"),
        },
    ]
}

pub fn install_bootloader(root: &str, cmdline: &str) -> Vec<Cmd> {
    let binary = format!("/usr/lib/systemd/boot/efi/{LOADER}");
    let install = |target: &str| Cmd::chroot(root, "install", &["-Dm644", &binary, target]);
    vec![
        install(&format!("/efi/EFI/systemd/{LOADER}")),
        install("/efi/EFI/BOOT/BOOTAA64.EFI"),
        Cmd::MakeDirs {
            path: format!("{root}/efi/loader/entries"),
        },
        Cmd::WriteFile {
            path: format!("{root}/efi/loader/loader.conf"),
            contents: "default crownos.efi\ntimeout 4\neditor no\n".to_owned(),
        },
        Cmd::WriteFile {
            path: format!("{root}/etc/kernel/cmdline"),
            contents: format!("{cmdline}\n"),
        },
    ]
}

pub fn refresh_kernel(root: &str) -> Cmd {
    Cmd::chroot(root, "/usr/bin/crownos-esp-kernel", &["install"])
}

pub fn install_kernel(root: &str) -> Vec<Cmd> {
    vec![
        refresh_kernel(root),
        Cmd::chroot(root, "test", &["-s", UKI]),
    ]
}

pub fn firmware_entry(disk: &str, number: u32) -> Cmd {
    Cmd::run(
        "efibootmgr",
        &[
            "--create",
            "--disk",
            disk,
            "--part",
            &number.to_string(),
            "--label",
            "CrownOS",
            "--loader",
            &format!("\\EFI\\systemd\\{LOADER}"),
        ],
    )
}
