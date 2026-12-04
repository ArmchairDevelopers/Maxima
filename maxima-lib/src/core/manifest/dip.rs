#![allow(non_snake_case)]

use std::path::Path;

use crate::core::manifest::{GameManifest, ManifestError, bytes_to_string, remove_leading_slash};
use derive_getters::Getters;
use serde::Deserialize;

#[derive(Default, Debug, Clone, Deserialize, PartialEq)]
pub struct DiPContentIDs {
    #[serde(rename = "contentID", default)]
    pub items: Vec<String>,
}

#[derive(Default, Debug, Clone, Deserialize, PartialEq)]
pub struct DiPUninstall {
    pub path: String,
}

#[derive(Default, Debug, Clone, Deserialize, PartialEq)]
pub struct DiPInstallManifest {
    #[serde(rename = "filePath")]
    pub file_path: String,
}

/// <gameTitle locale="en_US">SimCity 3000 Unlimited</gameTitle>
#[derive(Default, Debug, Clone, Deserialize, PartialEq)]
pub struct DiPGameTitle {
    #[serde(rename = "@locale")]
    pub locale: String,
    #[serde(rename = "$text")]
    pub title: String,
}

#[derive(Default, Debug, Clone, Deserialize, PartialEq)]
pub struct DiPGameTitles {
    #[serde(rename = "gameTitle", default)]
    pub items: Vec<DiPGameTitle>,
}

/// <name locale="en_US">SimCity 3000 Unlimited Launcher</name>
#[derive(Default, Debug, Clone, Deserialize, PartialEq)]
pub struct DiPName {
    #[serde(rename = "@locale")]
    pub locale: String,
    #[serde(rename = "$text")]
    pub value: String,
}

macro_rules! dip_type {
    (
        $(#[$message_attr:meta])*
        $message_name:ident;
        attr {
            $(
                $(#[$attr_field_attr:meta])*
                $attr_field:ident: $attr_field_type:ty
            ),* $(,)?
        },
        data {
            $(
                $(#[$field_attr:meta])*
                $field:ident: $field_type:ty
            ),* $(,)?
        }
    ) => {
        pastey::paste! {
            $(#[$message_attr])*
            #[derive(Default, Debug, Clone, Deserialize, PartialEq, Getters)]
            pub struct [<DiP $message_name>] {
                $(
                    $(#[$attr_field_attr])*
                    #[serde(rename = "@" $attr_field)]
                    pub [<attr_ $attr_field>]: $attr_field_type,
                )*
                $(
                    $(#[$field_attr])*
                    pub $field: $field_type,
                )*
            }
        }
    }
}

dip_type!(
    FeatureFlags;
    attr {
        allowMultipleInstances: String,
        autoUpdateEnabled: String,
        dynamicContentSupportEnabled: String,
        enableDifferentialUpdate: String,
        enableOriginInGameAPI: String,
        #[serde(default)]
        enableVersionUpdate: String,
        forceTouchupInstallerAfterUpdate: String,
        languageChangeSupportEnabled: String,
        treatUpdatesAsMandatory: String,
        useGameVersionFromManifest: String,
    },
    data {}
);

dip_type!(
    GameVersion;
    attr {
        version: String,
    },
    data {}
);

dip_type!(
    Requirements;
    attr {
        #[serde(default)]
        clientVersion: String,
        osMinVersion: String,
        osReqs64Bit: String,
    },
    data {}
);

dip_type!(
    BuildMetaData;
    attr {},
    data {
        featureFlags: DiPFeatureFlags,
        gameVersion: DiPGameVersion,
        requirements: DiPRequirements,
    }
);

dip_type!(
    Launcher;
    attr {
        uid: String,
    },
    data {
        #[serde(default)]
        name: Vec<DiPName>,
        filePath: String,
        #[serde(default)]
        parameters: Option<String>,
        #[serde(default)]
        requires64BitOS: String,
        #[serde(default)]
        trial: String,
        #[serde(default)]
        requiresMetal: String,
    }
);

dip_type!(
    Runtime;
    attr {},
    data {
        #[serde(default)]
        launcher: Vec<DiPLauncher>,
    }
);

dip_type!(
    Touchup;
    attr {},
    data {
        filePath: String,
        parameters: String,
        #[serde(default)]
        updateParameters: String,
        #[serde(default)]
        repairParameters: String,
    }
);

dip_type!(
    Manifest;
    attr {
        version: String,
    },
    data {
        buildMetaData: DiPBuildMetaData,
        #[serde(rename = "contentIDs", default)]
        contentIds: DiPContentIDs,
        #[serde(default)]
        gameTitles: DiPGameTitles,
        #[serde(default)]
        uninstall: DiPUninstall,
        runtime: DiPRuntime,
        touchup: DiPTouchup,
        #[serde(default)]
        installManifest: DiPInstallManifest,
    }
);

dip_type!(
    LegacyManifest;
    attr {},
    data {
        executable: DiPTouchup,
    }
);

impl DiPTouchup {
    pub fn path(&self) -> &str {
        remove_leading_slash(&self.filePath)
    }
}

impl DiPLauncher {
    pub fn is_trial(&self) -> bool {
        self.trial == "1" || self.trial.eq_ignore_ascii_case("true")
    }

    pub fn display_name(&self, locale: &str) -> Option<&str> {
        self.name
            .iter()
            .find(|n| n.locale == locale)
            .or_else(|| self.name.iter().find(|n| n.locale == "en_US"))
            .map(|n| n.value.as_str())
    }
}

impl DiPManifest {
    pub async fn read(path: &Path) -> Result<Self, ManifestError> {
        let bytes = tokio::fs::read(path).await?;
        let string = bytes_to_string(bytes).ok_or(ManifestError::Decode)?;

        Ok(quick_xml::de::from_str(&string)?)
    }

    pub fn locale(&self) -> &str {
        self.gameTitles
            .items
            .iter()
            .find(|t| t.locale == "en_US")
            .map(|t| t.locale.as_str())
            .or_else(|| self.gameTitles.items.first().map(|t| t.locale.as_str()))
            .unwrap_or("en_US")
    }

    pub fn execute_path(&self, trial: bool) -> Option<&str> {
        self.runtime
            .launcher
            .iter()
            .find(|l| l.is_trial() == trial)
            .map(|l| l.filePath.as_str())
    }
}

#[async_trait::async_trait]
impl GameManifest for DiPManifest {
    fn locale(&self) -> &str {
        self.locale()
    }

    fn version(&self) -> &str {
        &self.buildMetaData.gameVersion.attr_version
    }

    fn touchup_path(&self) -> &str {
        self.touchup.path()
    }

    fn touchup_parameters(&self) -> &str {
        &self.touchup.parameters
    }

    fn execute_path(&self, trial: bool) -> Option<String> {
        self.execute_path(trial)
            .map(std::string::ToString::to_string)
    }

    fn needs_touchup_on_locate(&self) -> bool {
        self.buildMetaData()
            .featureFlags()
            .attr_forceTouchupInstallerAfterUpdate
            .eq_ignore_ascii_case("true")
    }
}
