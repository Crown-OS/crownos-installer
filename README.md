# CrownOS live installer

Boot the image that matches the computer in UEFI mode. Use the migration
assistant on Windows or Linux to prepare a staged install. You can also
start the installer from removable media.

| Image ID | Processor | Boot method |
| --- | --- | --- |
| `x86_64` | PC, x86-64 | rEFInd |
| `mac-intel` | Supported Intel Mac without T2 | rEFInd through Startup Manager |
| `arm64` | Supported ARM64 computer | systemd-boot and a unified kernel image |
| `snapdragon` | Supported Snapdragon computer | systemd-boot and a unified kernel image with device trees |

Use the separate Mac assistant for Apple silicon. For an Intel Mac, prepare
free space in macOS or use a blank disk. The live installer requires
removable media and confirmation on an Intel Mac. It leaves existing Mac
partitions and the firmware boot order intact.

## Image and migration checks

The image ID in `/usr/lib/crownos/platform` must match the release manifest.
The manifest architecture must match the running installer. Except for a PC
image, `/usr/lib/crownos/models` must list the exact product name or device
tree identifier. ARM images supply `/usr/lib/crownos/kernel-arguments`.

The assistant and installer use the `install-handoff` crate in
`../crownos-install-common`. A version 2 handoff identifies the host OS,
image, release and GPT partitions. The installer checks the free space and
requires confirmation in the live session. It checks the disk again before
the first write. A version 1 Windows handoff works only with the PC image.

New images create a private 1 GiB EFI system partition. On ARM, the
`crownos-esp-kernel install` helper creates
`/efi/EFI/Linux/crownos.efi` before the installer adds the firmware entry.
The installer can reclaim an adjacent `CROWNSTAGE` partition only when the
handoff permits it and the live system runs from RAM.

## Build and test

Check out the sibling dependencies next to this repository. From the
workspace root, run `just setup crownos-installer`. Then run these commands
in this directory.

```sh
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked --no-deps -- -D warnings
cargo run --locked --bin crownos-installer -- --help
```

On a live image, use `crownos-installer --dry-run` to rehearse the wizard
or `crownos-installer --print-plan` to inspect the planned commands.

The shared `arch-package` workflow builds `crownos-installer` and
`crownos-setup` on x86-64 by default. Set `CROWNOS_ARM64_BUILD_IMAGE` to
an Arch Linux ARM container reference pinned by SHA-256 to add a native
ARM64 job. Run the workflow on a branch to test both builds. The package
test installs both packages in the disposable build container. Only a tag
run publishes the verified packages.
