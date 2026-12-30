//! A removable image can start a new installation. A staged boot must use the
//! handoff for the same partition. Stop if it is missing or no longer matches.

use crate::cmdline::CmdlineArgs;
use crate::oobe::Oobe;
use crate::payload::{self, LoadError, Medium};

/// Which of the two installers this is.
#[derive(Clone, Debug, PartialEq)]
pub enum Provenance {
    /// A configuration file was found. It says what to install and where.
    Migration {
        oobe: Box<Oobe>,
        /// Where it was read from, for the log and the summary.
        source: String,
    },
    /// No configuration file. The user flashed the image, so this program asks
    /// the questions the file would have answered.
    Iso,
}

impl Provenance {
    /// The payload, if there is one.
    pub fn oobe(&self) -> Option<&Oobe> {
        match self {
            Self::Migration { oobe, .. } => Some(oobe),
            Self::Iso => None,
        }
    }

    pub fn is_iso(&self) -> bool {
        matches!(self, Self::Iso)
    }

    /// What to call this mode in the interface.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Migration { .. } => "Continuing from the Migration Assistant",
            Self::Iso => "Installing from a CrownOS image",
        }
    }
}

/// A provenance, plus what was tried to establish it.
#[derive(Clone, Debug)]
pub struct Detected {
    pub provenance: Provenance,
    /// Everything the resolver tried, in order, and what happened — plus, on the
    /// ISO path, why there is no payload. Shown as diagnostics, and the first
    /// thing anyone debugging a boot will want.
    pub notes: Vec<String>,
}

#[derive(Clone, Debug)]
pub enum Blocked {
    Missing { detail: String, notes: Vec<String> },
    Malformed { detail: String },
    Mismatch { detail: String, notes: Vec<String> },
}

impl Blocked {
    pub fn title(&self) -> &'static str {
        match self {
            Self::Missing { .. } => "The handoff file is missing",
            Self::Malformed { .. } => "The handoff file could not be read",
            Self::Mismatch { .. } => "The handoff file does not match this boot",
        }
    }

    pub fn detail(&self) -> String {
        match self {
            Self::Missing { detail, .. } | Self::Malformed { detail } => format!(
                "{detail}\n\nRun the Migration Assistant again. CrownOS will not fall back to a new installation on this disk."
            ),
            Self::Mismatch { detail, .. } => detail.clone(),
        }
    }

    pub fn notes(&self) -> Vec<String> {
        match self {
            Self::Malformed { .. } => Vec::new(),
            Self::Missing { notes, .. } | Self::Mismatch { notes, .. } => notes.clone(),
        }
    }
}

/// Work out which installer this is.
///
/// `medium` is how the payload is looked for; see
/// [`payload::locate`](crate::payload::locate) for the two strategies and why
/// there are two.
pub fn detect(args: &CmdlineArgs, medium: &dyn Medium) -> Result<Detected, Blocked> {
    match payload::locate(args, medium) {
        Ok(located) => {
            // A file was found. From here on, the only acceptable outcomes are
            // "act on it" and "stop and say why" — never "ignore it".
            let mut notes = located.attempts.clone();
            if let Err(error) = payload::check_stage_partuuid(args, &located.oobe) {
                return Err(Blocked::Mismatch {
                    detail: error.to_string(),
                    notes,
                });
            }
            notes.push(format!(
                "Migration Assistant handoff read from {}.",
                located.source
            ));
            Ok(Detected {
                provenance: Provenance::Migration {
                    oobe: Box::new(located.oobe),
                    source: located.source.to_string(),
                },
                notes,
            })
        }

        Err(LoadError::Malformed { source, message }) => Err(Blocked::Malformed {
            detail: format!("The file at {source} could not be parsed: {message}"),
        }),

        // `locate` returns this only from its own cross-check, which `detect`
        // reaches through the `Ok` arm above. Handled anyway rather than folded
        // into the ISO arm: it means two payloads disagreed, which must never
        // become "no payload".
        Err(error @ LoadError::StagePartuuidMismatch { .. }) => Err(Blocked::Mismatch {
            detail: error.to_string(),
            notes: Vec::new(),
        }),

        Err(LoadError::NotAStagedBoot) => Ok(Detected {
            provenance: Provenance::Iso,
            notes: vec!["This CrownOS image was booted directly.".to_owned()],
        }),
        Err(error) => Err(Blocked::Missing {
            detail: error.to_string(),
            notes: attempts_of(&error),
        }),
    }
}

/// The resolver's own trail, where the error carries one.
fn attempts_of(error: &LoadError) -> Vec<String> {
    match error {
        LoadError::NoRouteToPayload { attempts } | LoadError::NotFound { attempts } => {
            attempts.clone()
        }
        _ => Vec::new(),
    }
}

// --- MARK: Tests ---

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cmdline;
    use crate::payload::tests::{CMDLINE_PATH, FakeMedium, payload_json};

    /// A plain live ISO: nothing of ours on the command line, no file anywhere.
    /// This used to be `LoadError::NotAStagedBoot` and a dead end.
    #[test]
    fn a_flashed_image_is_the_iso_installer_and_not_an_error() {
        let args = cmdline::parse("initrd=\\arch\\boot\\x86_64\\initramfs-linux.img quiet");
        let detected = detect(&args, &FakeMedium::new()).expect("a flashed image installs");
        assert_eq!(detected.provenance, Provenance::Iso);
        assert!(detected.provenance.is_iso());
        assert!(detected.provenance.oobe().is_none());
        assert!(
            detected
                .notes
                .iter()
                .any(|note| note.contains("booted directly")),
            "{:?}",
            detected.notes
        );
    }

    #[test]
    fn a_payload_that_parses_continues_the_migration() {
        let args = cmdline::parse(cmdline::tests::STAGED);
        let medium = FakeMedium::new().readable_now(CMDLINE_PATH, &payload_json());
        let detected = detect(&args, &medium).expect("a staged boot");
        match &detected.provenance {
            Provenance::Migration { oobe, source } => {
                assert_eq!(oobe.schema_version, crate::oobe::SCHEMA_VERSION);
                assert!(source.contains("oobe.json"));
            }
            other => panic!("expected migration, got {other:?}"),
        }
    }

    #[test]
    fn incomplete_staging_never_opens_the_disk_editor() {
        for cmdline in [
            "crownos.stage=1 copytoram=y quiet",
            "crownos.stage=broken",
            "crownos.oobe=EFI/ArchStage/oobe.json",
            cmdline::tests::STAGED,
        ] {
            let args = cmdline::parse(cmdline);
            assert!(matches!(
                detect(&args, &FakeMedium::new()),
                Err(Blocked::Missing { .. })
            ));
        }
    }

    /// And the case it must *not* get wrong: a file that is there and is
    /// garbage. Falling through to the ISO flow would offer to repartition a
    /// disk whose intended layout we were just handed and could not read.
    #[test]
    fn a_malformed_payload_blocks_rather_than_falling_back_to_the_iso_flow() {
        let args = cmdline::parse(cmdline::tests::STAGED);
        let medium = FakeMedium::new().readable_now(CMDLINE_PATH, "{ this is not json");
        match detect(&args, &medium) {
            Err(blocked @ Blocked::Malformed { .. }) => {
                assert!(blocked.detail().contains("will not fall back"));
            }
            other => panic!("a malformed payload must block, got {other:?}"),
        }
    }

    /// Two disagreeing payloads must never resolve to "no payload".
    #[test]
    fn a_partuuid_mismatch_blocks() {
        let args = cmdline::parse(
            "crownos.stage=1 crownos.stage_partuuid=99999999-9999-9999-9999-999999999999 \
             oobe_file=/run/archiso/bootmnt/EFI/ArchStage/oobe.json",
        );
        let medium = FakeMedium::new().readable_now(CMDLINE_PATH, &payload_json());
        match detect(&args, &medium) {
            Err(Blocked::Mismatch { .. }) => {}
            other => panic!("expected a mismatch, got {other:?}"),
        }
    }
}
