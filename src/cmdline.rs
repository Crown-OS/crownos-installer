//! Locate the Windows or Linux migration handoff after a staged UEFI boot.
//!
//! `crownos.stage=1` identifies the boot protocol. The JSON file contains
//! its own schema version. A missing file on a staged boot stops the install.
//! [`oobe_file`](CmdlineArgs::oobe_file) can point to a mount that disappears
//! when `copytoram=y` succeeds. [`payload::locate`](crate::payload::locate)
//! can then mount the partition identified by `crownos.stage_partuuid`
//! and read the relative path from `crownos.oobe`.
//!
//! The kernel command line cannot authorize disk writes or prove the copy
//! succeeded. Check the live mount table and ask for confirmation.

use std::path::PathBuf;

/// The parameter naming the handoff payload as an absolute path. Valid only
/// while the staging medium is still mounted.
pub const OOBE_FILE: &str = "oobe_file";
/// Accepted for compatibility with old assistants.
pub const AUTO_INSTALL: &str = "auto_install";
/// The marker parameter identifying a staged CrownOS boot.
pub const CROWNOS_STAGE: &str = "crownos.stage";
/// The PARTUUID of the partition the payload was staged on. The half of the
/// handoff that survives `copytoram` unmounting `bootmnt`.
pub const CROWNOS_STAGE_PARTUUID: &str = "crownos.stage_partuuid";
/// The payload's path *within* the staging partition, forward-slashed.
pub const CROWNOS_OOBE: &str = "crownos.oobe";
/// archiso's own parameter, read for diagnostics only. See the module docs.
pub const COPYTORAM: &str = "copytoram";

/// Where `/proc/cmdline` lives. A constant so a test can point [`read`] at a
/// fixture without a filesystem mock.
pub const PROC_CMDLINE: &str = "/proc/cmdline";

/// The handoff parameters, as found on the kernel command line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CmdlineArgs {
    /// Path named by `oobe_file=`, if present.
    ///
    /// The fast path, and the one that expires: see the module docs. Absent means
    /// either a hand-booted live ISO or a staged boot that lost its parameter;
    /// [`stage`](Self::stage) is what tells those apart.
    pub oobe_file: Option<PathBuf>,
    /// PARTUUID from `crownos.stage_partuuid=`, lowercased.
    ///
    /// The durable half of the handoff. Cross-checked against the payload's own
    /// [`Staging::partuuid`](crate::oobe::Staging::partuuid) — if they disagree,
    /// the command line and the file came from different runs of the
    /// migration assistant and neither can be trusted.
    pub stage_partuuid: Option<String>,
    /// Path from `crownos.oobe=`, relative to the staging partition's root, with
    /// forward slashes.
    pub oobe_relative: Option<String>,
    /// Legacy request. A migration always needs live confirmation.
    pub auto_install: bool,
    /// Whether `copytoram` was asked for. Diagnostic only — see the module docs.
    pub copytoram: bool,
    /// The `crownos.stage=` generation, if present. Currently always `1`.
    pub stage: Option<u32>,
}

impl CmdlineArgs {
    pub fn is_staged_boot(&self) -> bool {
        self.stage.is_some()
            || self.oobe_file.is_some()
            || self.stage_partuuid.is_some()
            || self.oobe_relative.is_some()
    }

    /// Whether the durable fallback route to the payload is available.
    ///
    /// Without both halves there is exactly one place to look for the payload,
    /// and it may already have been unmounted.
    pub fn has_staging_fallback(&self) -> bool {
        self.stage_partuuid.is_some() && self.oobe_relative.is_some()
    }
}

/// Parse a kernel command line.
///
/// Rules, all of them chosen to match how the kernel itself reads the line:
///
/// * Parameters are whitespace separated, and a value may be double-quoted to
///   contain spaces (`oobe_file="/run/archiso/bootmnt/EFI/Crown Stage/oobe.json"`).
///   The quotes are stripped and are not part of the value.
/// * A bare flag (`auto_install`, no `=`) counts as true, because that is what a
///   human editing the line by hand at the boot prompt will type.
/// * The *last* occurrence wins. The kernel appends what the bootloader hands it
///   after the built-in line, so an override typed at the prompt has to be the
///   one that takes effect.
/// * Anything unrecognised is ignored rather than an error. The line is shared
///   with archiso, the kernel and any number of hooks, and a strict parser here
///   would fail on `quiet`.
///
/// Values other than `true`/`1`/`yes`/`on` (case insensitive) read as false, so
/// a typo fails towards asking the user rather than towards partitioning
/// unattended.
pub fn parse(cmdline: &str) -> CmdlineArgs {
    let mut args = CmdlineArgs::default();

    for (key, value) in tokens(cmdline) {
        match key {
            OOBE_FILE => {
                // An empty value is a parameter that was templated wrong, not a
                // request to read `""`.
                args.oobe_file = value.filter(|v| !v.is_empty()).map(PathBuf::from);
            }
            CROWNOS_STAGE_PARTUUID => {
                args.stage_partuuid = value
                    .map(|v| v.trim().to_ascii_lowercase())
                    .filter(|v| !v.is_empty());
            }
            CROWNOS_OOBE => {
                // Normalized to a relative path: a leading slash here would make
                // every `join` in the resolver escape the mount point.
                args.oobe_relative = value
                    .map(|v| v.trim().trim_start_matches('/').to_owned())
                    .filter(|v| !v.is_empty());
            }
            AUTO_INSTALL => args.auto_install = value.is_none_or(|v| is_truthy(&v)),
            COPYTORAM => args.copytoram = value.is_none_or(|v| is_truthy(&v) || v == "y"),
            CROWNOS_STAGE => {
                args.stage = match value {
                    // A bare marker is generation 1 — the only one there has
                    // ever been, and what a human types at the boot prompt.
                    None => Some(1),
                    Some(v) => Some(v.parse().unwrap_or(0)),
                };
            }
            _ => {}
        }
    }

    args
}

/// Read and parse `/proc/cmdline`.
///
/// A missing or unreadable `/proc/cmdline` yields the default — every parameter
/// absent — which the caller reads as "not a staged boot". There is no useful
/// error to report: a system without `/proc` mounted is not one this installer
/// can run on at all, and it will fail with something much clearer a moment
/// later when it tries to probe the disk.
pub fn read() -> CmdlineArgs {
    std::fs::read_to_string(PROC_CMDLINE)
        .map(|line| parse(&line))
        .unwrap_or_default()
}

/// Split a command line into `key`/`value` pairs, honouring double quotes.
///
/// Written by hand rather than with `split_whitespace` because a quoted value
/// may contain spaces, and a staging directory with a space in its name is a
/// perfectly ordinary thing for a Windows-side path to produce.
fn tokens(cmdline: &str) -> Vec<(&str, Option<String>)> {
    let mut out = Vec::new();
    let bytes = cmdline.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        // Skip separators. `\n` matters: `/proc/cmdline` ends with one.
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }

        let start = i;
        let mut eq = None;
        let mut in_quotes = false;
        while i < bytes.len() {
            match bytes[i] {
                b'"' => in_quotes = !in_quotes,
                b'=' if eq.is_none() && !in_quotes => eq = Some(i),
                c if c.is_ascii_whitespace() && !in_quotes => break,
                _ => {}
            }
            i += 1;
        }

        let token = &cmdline[start..i];
        match eq {
            Some(eq) => {
                let key = &cmdline[start..eq];
                let value = &cmdline[eq + 1..i];
                out.push((key, Some(unquote(value))));
            }
            None => out.push((token, None)),
        }
    }

    out
}

/// Strip double quotes from a value. Only the quotes are removed — there is no
/// escaping in a kernel command line, so there is nothing else to unescape.
fn unquote(value: &str) -> String {
    value.replace('"', "")
}

/// Whether a value means yes. Anything else — including a typo — means no.
fn is_truthy(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "true" | "1" | "yes" | "y" | "on"
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The line the Windows side actually writes, as of schema 1. Copied from
    /// the finalized contract, whitespace and all.
    pub(crate) const STAGED: &str = "initrd=\\EFI\\ArchStage\\boot\\x86_64\\initramfs-linux.img \
         archisobasedir=EFI/ArchStage \
         archisodevice=/dev/disk/by-partuuid/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee \
         copytoram=y cow_spacesize=2048M \
         crownos.stage=1 \
         crownos.stage_partuuid=aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee \
         crownos.oobe=EFI/ArchStage/oobe.json \
         oobe_file=/run/archiso/bootmnt/EFI/ArchStage/oobe.json \
         auto_install=true\n";

    #[test]
    fn the_real_staged_command_line_parses() {
        let args = parse(STAGED);
        assert_eq!(
            args.oobe_file.as_deref(),
            Some(std::path::Path::new(
                "/run/archiso/bootmnt/EFI/ArchStage/oobe.json"
            ))
        );
        assert_eq!(
            args.stage_partuuid.as_deref(),
            Some("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee")
        );
        assert_eq!(
            args.oobe_relative.as_deref(),
            Some("EFI/ArchStage/oobe.json")
        );
        assert!(args.auto_install);
        assert!(args.copytoram);
        assert_eq!(args.stage, Some(1));
        assert!(args.is_staged_boot());
        assert!(args.has_staging_fallback());
    }

    /// The durable half is what makes the resolver's fallback possible, so its
    /// absence has to be visible rather than inferred.
    #[test]
    fn a_line_missing_either_durable_half_has_no_fallback() {
        assert!(
            !parse("crownos.stage=1 crownos.oobe=EFI/ArchStage/oobe.json").has_staging_fallback()
        );
        assert!(!parse("crownos.stage=1 crownos.stage_partuuid=aaaa").has_staging_fallback());
    }

    /// PARTUUIDs are compared as strings against `sfdisk` and `lsblk` output, so
    /// the case they arrive in cannot be allowed to matter.
    #[test]
    fn a_stage_partuuid_is_lowercased() {
        let args = parse("crownos.stage_partuuid=AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE");
        assert_eq!(
            args.stage_partuuid.as_deref(),
            Some("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee")
        );
    }

    /// A leading slash would make every `join` in the resolver escape the mount
    /// point and read from the live filesystem instead.
    #[test]
    fn an_absolute_crownos_oobe_is_made_relative() {
        assert_eq!(
            parse("crownos.oobe=/EFI/ArchStage/oobe.json")
                .oobe_relative
                .as_deref(),
            Some("EFI/ArchStage/oobe.json")
        );
    }

    /// `copytoram=y` is archiso's spelling, and it is parsed — but only so it can
    /// be logged. Nothing decides anything from it.
    #[test]
    fn copytoram_is_parsed_in_archisos_own_spelling() {
        assert!(parse("copytoram=y").copytoram);
        assert!(parse("copytoram").copytoram);
        assert!(!parse("copytoram=n").copytoram);
        assert!(!parse("quiet").copytoram);
    }

    /// A plain live ISO. Nothing of ours is on the line, and the installer must
    /// be able to tell.
    #[test]
    fn a_hand_booted_iso_has_no_handoff() {
        let args = parse(
            "initrd=\\arch\\boot\\x86_64\\initramfs-linux.img \
             archisobasedir=arch archisosearchuuid=2024-01-01-00-00-00-00 quiet\n",
        );
        assert_eq!(args, CmdlineArgs::default());
        assert!(!args.is_staged_boot());
        assert!(!args.auto_install);
    }

    /// A staging directory with a space in it is an ordinary thing for a
    /// Windows-side path to produce.
    #[test]
    fn a_quoted_value_keeps_its_spaces() {
        let args = parse("quiet oobe_file=\"/run/archiso/bootmnt/EFI/Crown Stage/oobe.json\" ro");
        assert_eq!(
            args.oobe_file.as_deref(),
            Some(std::path::Path::new(
                "/run/archiso/bootmnt/EFI/Crown Stage/oobe.json"
            ))
        );
    }

    /// `=` inside a quoted value is part of the value, not a second separator.
    #[test]
    fn only_the_first_unquoted_equals_splits_a_token() {
        let args = parse("oobe_file=\"/mnt/a=b/oobe.json\"");
        assert_eq!(
            args.oobe_file.as_deref(),
            Some(std::path::Path::new("/mnt/a=b/oobe.json"))
        );
    }

    /// The kernel appends the bootloader's line after the built-in one, so a
    /// value typed at the prompt has to be the one that wins.
    #[test]
    fn the_last_occurrence_wins() {
        let args = parse(
            "auto_install=true oobe_file=/a/oobe.json auto_install=false oobe_file=/b/oobe.json",
        );
        assert!(!args.auto_install);
        assert_eq!(
            args.oobe_file.as_deref(),
            Some(std::path::Path::new("/b/oobe.json"))
        );
    }

    /// A bare flag is what a human types at the boot prompt.
    #[test]
    fn a_bare_flag_is_true() {
        assert!(parse("quiet auto_install rw").auto_install);
        assert_eq!(parse("crownos.stage").stage, Some(1));
    }

    /// Every spelling of yes, and the fact that nothing else counts. A typo has
    /// to fail towards asking the user, never towards partitioning unattended.
    #[test]
    fn only_affirmative_values_enable_auto_install() {
        for yes in ["true", "TRUE", "1", "yes", "Y", "on"] {
            assert!(
                parse(&format!("auto_install={yes}")).auto_install,
                "{yes} should enable auto install"
            );
        }
        for no in ["false", "0", "no", "off", "ture", ""] {
            assert!(
                !parse(&format!("auto_install={no}")).auto_install,
                "{no:?} must not enable auto install"
            );
        }
    }

    /// A parameter that got templated into the line with no value is a bug on
    /// the writing side, and reading `""` as a path would turn it into a
    /// confusing one here.
    #[test]
    fn an_empty_oobe_file_is_treated_as_absent() {
        assert_eq!(parse("oobe_file= quiet").oobe_file, None);
        assert_eq!(parse("oobe_file=\"\"").oobe_file, None);
    }

    /// Whitespace, including the trailing newline `/proc/cmdline` carries, and
    /// runs of it, must not produce empty tokens or shift a value.
    #[test]
    fn irregular_whitespace_is_tolerated() {
        let args = parse("  quiet   auto_install=true\t crownos.stage=1  \n");
        assert!(args.auto_install);
        assert_eq!(args.stage, Some(1));
    }

    #[test]
    fn invalid_markers_cannot_switch_to_a_fresh_install() {
        let args = parse("crownos.stage=banana auto_install=true");
        assert_eq!(args.stage, Some(0));
        assert!(args.is_staged_boot());
    }

    /// A staged line whose `oobe_file` is missing is the case the marker exists
    /// to distinguish: still a staged boot, and therefore still an error worth
    /// shouting about rather than a live ISO to shrug at.
    #[test]
    fn a_staged_boot_without_a_payload_path_is_still_a_staged_boot() {
        let args = parse("crownos.stage=1 copytoram=y quiet");
        assert!(args.is_staged_boot());
        assert_eq!(args.oobe_file, None);
    }
}
