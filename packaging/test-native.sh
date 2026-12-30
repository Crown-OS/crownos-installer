#!/usr/bin/env bash
# Run in the disposable native build container.
set -euo pipefail

[[ $(uname -m) == "${TARGET_ARCH:?}" ]]
test -f ../crownos-install-common/crates/install-handoff/Cargo.toml
test -f ../crownos-install-common/crates/install-platform/Cargo.toml
shopt -s nullglob
packages=("${CROWNOS_PACKAGE_DIR:?}"/crownos-{installer,setup}-*-"$TARGET_ARCH".pkg.tar.zst)
(( ${#packages[@]} == 2 ))
pacman -U --noconfirm "${packages[@]}"
pacman -Q crownos-installer crownos-setup
crownos-installer --help
