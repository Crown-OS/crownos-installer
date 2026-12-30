//! `--autoinstall <config>`: the ISO flow with every answer given up front and
//! no window. The ISO's QEMU install test drives it, handing the config in
//! through fw_cfg, which only a virtual machine has.
//!
//! The target is the one the disk page would open on — the largest free region
//! on a GPT disk — and nothing is edited.

use std::path::Path;

use anyhow::{Context as _, Result, anyhow};
use serde::Deserialize;

use crate::engine::ai_level::AiLevel;
use crate::engine::exec::{Event, Mode, Secrets, execute};
use crate::engine::plan::{Account, IsoInput, Plan, Step, plan_iso};
use crate::engine::probe::RealSystem;
use crate::oobe::{AiFeatures, AndroidApps, Browser, DeveloperTools, Gaming, Locale, WindowsApps};
use crate::ui;

/// The line a successful run ends with, which the install test waits for.
pub const COMPLETE: &str = "crownos-installer: install complete";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub username: String,
    pub password: String,
    pub hostname: String,
    /// Appended to the installed system's kernel command line.
    #[serde(default)]
    pub kernel_args: String,
    /// The yes or no answer of configs written before `ai_level`.
    #[serde(default)]
    pub ai_features: AiFeatures,
    /// Wins over `ai_features` when both are given.
    #[serde(default)]
    pub ai_level: Option<AiLevel>,
    #[serde(default)]
    pub windows_apps: WindowsApps,
    #[serde(default)]
    pub gaming: Gaming,
    #[serde(default)]
    pub browser: Browser,
    #[serde(default)]
    pub developer_tools: DeveloperTools,
    #[serde(default)]
    pub android_apps: AndroidApps,
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        serde_json::from_slice(&raw).with_context(|| format!("parsing {}", path.display()))
    }
}

pub fn run(context: &ui::Context, config: &Config, mode: Mode) -> Result<()> {
    let mut plan = plan_for(context, config)?;
    append_kernel_args(&mut plan, &config.kernel_args);
    let secrets = Secrets {
        user_password: config.password.clone(),
    };
    execute(&plan, &secrets, mode, &RealSystem, &mut report)?;
    println!("{COMPLETE}");
    Ok(())
}

fn plan_for(context: &ui::Context, config: &Config) -> Result<Plan> {
    anyhow::ensure!(
        context.provenance.is_iso(),
        "A migration must be confirmed in the live installer."
    );
    anyhow::ensure!(
        context.snapshot.image.platform != install_platform::Platform::MacIntel,
        "Confirm the installation on this Intel Mac in the live installer."
    );
    let target = ui::Target::best_for(&context.snapshot);
    let (Some(disk), Some(region_start_sector)) = (target.disk, target.region_start_sector) else {
        return Err(anyhow!("no GPT disk has free space"));
    };
    plan_iso(&IsoInput {
        snapshot: &context.snapshot,
        disk,
        region_start_sector,
        locale: Locale::default(),
        account: Account {
            username: config.username.clone(),
            full_name: None,
            hostname: config.hostname.clone(),
            autologin: false,
        },
        ids: context.ids.clone(),
        edits: Vec::new(),
        ai_level: config.ai_level.unwrap_or_else(|| config.ai_features.into()),
        windows_apps: config.windows_apps,
        gaming: config.gaming,
        browser: config.browser,
        developer_tools: config.developer_tools,
        android_apps: config.android_apps,
    })
    .context("the install was refused")
}

fn append_kernel_args(plan: &mut Plan, extra: &str) {
    if extra.is_empty() {
        return;
    }
    for step in &mut plan.steps {
        if let Step::InstallBootloader { kernel_cmdline, .. } = step {
            kernel_cmdline.push(' ');
            kernel_cmdline.push_str(extra);
        }
    }
}

fn report(event: Event) {
    match event {
        Event::StepStarted {
            index,
            total,
            label,
        } => println!("[{}/{total}] {label}", index + 1),
        Event::Log(line) => println!("{line}"),
        Event::Failed { message, .. } => eprintln!("crownos-installer: {message}"),
        Event::StepFinished { .. } | Event::Finished { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_config_needs_only_the_account() {
        let config: Config =
            serde_json::from_str(r#"{"username":"crown","password":"pw","hostname":"box"}"#)
                .expect("a minimal config parses");
        assert!(config.kernel_args.is_empty());
        assert_eq!(config.android_apps, AndroidApps::Disabled);
    }

    #[test]
    fn android_apps_are_chosen_with_or_without_google_play() {
        let config: Config = serde_json::from_str(
            r#"{"username":"crown","password":"pw","hostname":"box",
                "android_apps":{"enabled":{"google_play":false}}}"#,
        )
        .expect("an Android config parses");
        assert_eq!(
            config.android_apps,
            AndroidApps::Enabled { google_play: false }
        );
    }

    #[test]
    fn a_config_can_choose_the_browser_and_developer_tools() {
        let config: Config = serde_json::from_str(
            r#"{"username":"crown","password":"pw","hostname":"box",
                "browser":"brave","developer_tools":{"codex":true}}"#,
        )
        .expect("the choices parse");
        assert_eq!(config.browser, Browser::Brave);
        assert_eq!(
            config.developer_tools,
            DeveloperTools {
                codex: true,
                ..DeveloperTools::default()
            }
        );
    }

    #[test]
    fn a_config_chooses_an_ai_level_or_says_yes_to_ai_as_before() {
        let parse =
            |json: &str| -> Config { serde_json::from_str(json).expect("the config parses") };
        let level =
            parse(r#"{"username":"crown","password":"pw","hostname":"box","ai_level":"advanced"}"#);
        assert_eq!(level.ai_level, Some(AiLevel::Advanced));
        let yes = parse(
            r#"{"username":"crown","password":"pw","hostname":"box","ai_features":"enabled"}"#,
        );
        assert_eq!(yes.ai_level, None);
        assert_eq!(AiLevel::from(yes.ai_features), AiLevel::Minimal);
    }

    #[test]
    fn an_unknown_field_is_refused_rather_than_ignored() {
        let parsed = serde_json::from_str::<Config>(
            r#"{"username":"crown","password":"pw","hostname":"box","disk":"/dev/sda"}"#,
        );
        assert!(parsed.is_err());
    }
}
