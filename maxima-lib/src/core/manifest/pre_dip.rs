#![allow(non_snake_case)]

use crate::core::manifest::{GameManifest, ManifestError, bytes_to_string, remove_leading_slash};
use derive_getters::Getters;
use serde::Deserialize;
use std::path::Path;

#[derive(Default, Debug, Clone, Deserialize, PartialEq)]
pub struct PreDiPContentIDs {
    #[serde(rename = "contentID", default)]
    pub items: Vec<String>,
}

#[derive(Default, Debug, Clone, Deserialize, PartialEq)]
pub struct PreDiPUninstall {
    pub path: String,
}

#[derive(Default, Debug, Clone, Deserialize, PartialEq)]
pub struct PreDiPInstallManifest {
    #[serde(rename = "filePath")]
    pub file_path: String,
}

macro_rules! predip_type {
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
            pub struct [<PreDiP $message_name>] {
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

predip_type!(
    FeatureFlags;
    attr {
        // Attribute names on <featureFlags> vary across installerdata.xml
        // schema versions (e.g. `treatUpdatesAsMandatory` vs
        // `treatUpdatesAsMandatoryEnabled`, `enableDifferentialUpdate` vs
        // `UnableDifferentialUpdate`), so default each to an empty string
        // when absent rather than failing to deserialize.
        #[serde(default)]
        forceTouchupInstallerAfterUpdate: String,
        #[serde(default)]
        autoUpdateEnabled: String,
        #[serde(default)]
        treatUpdatesAsMandatoryEnabled: String,
        #[serde(default)]
        useGameVersionFromManifestEnabled: String,
        #[serde(default)]
        UnableDifferentialUpdate: String,
    },
    data {}
);

predip_type!(
    Os;
    attr {
        minVersion: String,
    },
    data {}
);

predip_type!(
    Executable;
    attr {},
    data {
        filePath: String,
        parameters: String,
        // Not every installerdata.xml specifies update/repair parameters.
        #[serde(default)]
        updateParameters: String,
        #[serde(default)]
        repairParameters: String,
    }
);

predip_type!(
    LocaleInfo;
    attr {
        locale: String,
    },
    data {
        title: String,
        // Some installerdata.xml files contain multiple <eula> entries
        // within a single <localeInfo> block, which a plain `String` field
        // can't deserialize.
        #[serde(default)]
        eula: Vec<String>,
        #[serde(default)]
        exclude: Vec<String>,
    }
);

predip_type!(
    Metadata;
    attr {},
    data {
        // Not every installerdata.xml includes a <featureFlags> element;
        // fall back to defaults (all-empty strings) when it's absent.
        #[serde(default)]
        featureFlags: PreDiPFeatureFlags,
        os: PreDiPOs,
        #[serde(default)]
        ignore: Vec<String>,
        #[serde(default)]
        localeInfo: Vec<PreDiPLocaleInfo>,
    }
);

predip_type!(
    Manifest;
    attr {
        gameVersion: String,
        manifestVersion: String,
    },
    data {
        #[serde(rename = "contentIDs")]
        contentIds: PreDiPContentIDs,
        // Not every installerdata.xml includes an <uninstall> element.
        #[serde(default)]
        uninstall: Option<PreDiPUninstall>,
        metadata: PreDiPMetadata,
        executable: PreDiPExecutable,
        installManifest: PreDiPInstallManifest,
    }
);

impl PreDiPManifest {
    pub async fn read(path: &Path) -> Result<Self, ManifestError> {
        let bytes = tokio::fs::read(path).await?;
        let string = bytes_to_string(bytes).ok_or(ManifestError::Decode)?;
        Ok(quick_xml::de::from_str(&string)?)
    }

    pub fn locale(&self) -> &str {
        self.metadata
            .localeInfo
            .iter()
            .find(|l| l.attr_locale == "en_US")
            .map(|l| l.attr_locale.as_str())
            .or_else(|| {
                self.metadata
                    .localeInfo
                    .first()
                    .map(|l| l.attr_locale.as_str())
            })
            .unwrap_or("en_US")
    }
}

#[async_trait::async_trait]
impl GameManifest for PreDiPManifest {
    fn locale(&self) -> &str {
        self.locale()
    }

    fn version(&self) -> &str {
        &self.attr_gameVersion
    }

    fn touchup_path(&self) -> &str {
        remove_leading_slash(&self.executable.filePath)
    }

    fn touchup_parameters(&self) -> &str {
        &self.executable.parameters
    }

    fn execute_path(&self, _: bool) -> Option<String> {
        None // pre-dip games don't have an exe field, usually they put the exe in the "exclude" section for some reason
    }

    fn needs_touchup_on_locate(&self) -> bool {
        false // pre-DiP games never had this concept
    }
}
