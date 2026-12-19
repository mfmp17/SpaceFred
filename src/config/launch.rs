//! Single-string or ordered multi-app `[[workspaces]] launch` configuration.

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use super::{same_bundle_id, validate_bundle_id};
use crate::WorkspaceId;

/// One or more macOS bundle identifiers configured to launch when switching to a workspace.
///
/// Accepts either `launch = "com.brave.Browser"` or
/// `launch = ["com.mitchellh.ghostty", "com.apple.Notes"]`, and serializes back as a plain string
/// whenever `len() == 1` so existing single-app configs and CLI outputs never change shape.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkspaceLaunch(Vec<String>);

impl WorkspaceLaunch {
    /// Validates and constructs an ordered launch list for `workspace`.
    pub fn try_new(workspace: WorkspaceId, bundles: Vec<String>) -> Result<Self, String> {
        let spec = Self(bundles);
        spec.validate(workspace)?;
        Ok(spec)
    }

    pub(crate) fn validate(&self, workspace: WorkspaceId) -> Result<(), String> {
        if self.0.is_empty() {
            return Err(format!("workspace {workspace} launch cannot be empty"));
        }
        for (index, bundle_id) in self.0.iter().enumerate() {
            validate_bundle_id(bundle_id)
                .map_err(|reason| format!("workspace {workspace} launch {reason}"))?;
            if self.0[..index]
                .iter()
                .any(|earlier| same_bundle_id(earlier, bundle_id))
            {
                return Err(format!(
                    "workspace {workspace} launch lists {bundle_id:?} more than once"
                ));
            }
        }
        Ok(())
    }

    #[must_use]
    pub fn as_slice(&self) -> &[String] {
        &self.0
    }

    #[must_use]
    pub fn first(&self) -> Option<&str> {
        self.0.first().map(String::as_str)
    }

    #[must_use]
    pub(crate) fn into_vec(self) -> Vec<String> {
        self.0
    }
}

impl Serialize for WorkspaceLaunch {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0.as_slice() {
            [only] => serializer.serialize_str(only),
            many => many.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for WorkspaceLaunch {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct LaunchVisitor;

        impl<'de> de::Visitor<'de> for LaunchVisitor {
            type Value = WorkspaceLaunch;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a bundle identifier string or array of bundle identifiers")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                Ok(WorkspaceLaunch(vec![value.to_owned()]))
            }

            fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
                Ok(WorkspaceLaunch(vec![value]))
            }

            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut bundles = Vec::with_capacity(seq.size_hint().unwrap_or(0));
                while let Some(bundle_id) = seq.next_element::<String>()? {
                    bundles.push(bundle_id);
                }
                Ok(WorkspaceLaunch(bundles))
            }
        }

        deserializer.deserialize_any(LaunchVisitor)
    }
}
