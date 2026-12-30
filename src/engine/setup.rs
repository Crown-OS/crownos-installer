//! `/etc/crownos/setup.ron`: the browser and developer tools the user chose.
//! The installer only records the choices. The `crownos-setup` runner on the
//! installed system downloads and sets them up once the system is online.

use install_platform::Architecture;

use crownos_config::system::{self, SETUP_CONFIG_PATH, SetupConfig};

use crate::oobe::{self, Install};

use super::exec::Cmd;

/// The package that ships the runner.
pub const PACKAGE: &str = "crownos-setup";

/// The runner, enabled only when the live image ships [`PACKAGE`].
pub const SERVICE: &str = "crownos-setup.service";

pub fn browser(choice: oobe::Browser) -> system::Browser {
    match choice {
        oobe::Browser::Brave => system::Browser::Brave,
        oobe::Browser::Chrome => system::Browser::Chrome,
        oobe::Browser::Chromium => system::Browser::Chromium,
        oobe::Browser::Firefox => system::Browser::Firefox,
    }
}

pub fn tools(choice: oobe::DeveloperTools) -> system::DeveloperTools {
    system::DeveloperTools {
        claude_code: choice.claude_code,
        codex: choice.codex,
        cursor: choice.cursor,
    }
}

pub fn choices(tools: system::DeveloperTools) -> oobe::DeveloperTools {
    oobe::DeveloperTools {
        claude_code: tools.claude_code,
        codex: tools.codex,
        cursor: tools.cursor,
    }
}

pub fn arm_browser(browser: oobe::Browser) -> oobe::Browser {
    match browser {
        oobe::Browser::Firefox | oobe::Browser::Chromium => browser,
        _ => oobe::Browser::Firefox,
    }
}

pub fn setup_config(install: &Install, architecture: Architecture) -> SetupConfig {
    if architecture == Architecture::Aarch64 {
        return SetupConfig {
            browser: browser(arm_browser(install.browser)),
            developer_tools: system::DeveloperTools::default(),
        };
    }
    SetupConfig {
        browser: browser(install.browser),
        developer_tools: tools(install.developer_tools),
    }
}

/// Writes `config` into the system mounted at `root`.
pub fn commands(root: &str, config: &SetupConfig) -> Vec<Cmd> {
    vec![Cmd::WriteFile {
        path: format!("{root}{SETUP_CONFIG_PATH}"),
        contents: config.render(),
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choices_are_written_into_the_new_system() {
        let config = SetupConfig {
            browser: system::Browser::Brave,
            ..SetupConfig::default()
        };
        let written = commands("/mnt", &config);
        let [Cmd::WriteFile { path, contents }] = written.as_slice() else {
            panic!("one file is written");
        };
        assert_eq!(path, "/mnt/etc/crownos/setup.ron");
        assert!(contents.contains("browser: Brave"), "{contents}");
    }

    #[test]
    fn every_payload_choice_reaches_the_config() {
        let developer_tools = oobe::DeveloperTools {
            cursor: true,
            ..oobe::DeveloperTools::default()
        };
        let config = SetupConfig {
            browser: browser(oobe::Browser::Chrome),
            developer_tools: tools(developer_tools),
        };
        assert_eq!(config.browser, system::Browser::Chrome);
        assert!(config.developer_tools.cursor);
        assert!(!config.developer_tools.claude_code && !config.developer_tools.codex);
    }

    #[test]
    fn developer_tools_convert_back_unchanged() {
        for tool in system::DeveloperTool::ALL {
            let mut tools = system::DeveloperTools::default();
            tools.set(tool, true);
            let payload = choices(tools);
            assert_eq!(super::tools(payload), tools, "{tool}");
        }
    }
}
