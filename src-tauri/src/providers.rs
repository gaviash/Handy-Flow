//! What each post-processing provider can do (plan 17): the one place these
//! rules live. The backend asks here, and the settings page reads the same
//! answers from `AppSettings::provider_caps`; nothing else recodes them.

use crate::features::Feature;
use crate::settings::{PostProcessApiFormat, PostProcessProvider, APPLE_INTELLIGENCE_PROVIDER_ID};
use serde::{Deserialize, Serialize};
use specta::Type;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
pub struct ProviderCaps {
    pub id: String,
    /// The features this provider can serve.
    pub features: Vec<Feature>,
    pub needs_key: bool,
    pub removable: bool,
    /// Its API format can be switched.
    pub format_editable: bool,
    /// One fixed model, nothing to set up (Apple Intelligence).
    pub fixed_model: bool,
    /// May hold a decision model (Clef needs Chat Completions).
    pub decision_models: bool,
}

fn user_added(id: &str) -> bool {
    id == "custom" || id.starts_with("custom-")
}

pub fn needs_key(id: &str) -> bool {
    !user_added(id) && id != APPLE_INTELLIGENCE_PROVIDER_ID
}

pub fn removable(id: &str) -> bool {
    user_added(id)
}

pub fn format_editable(id: &str) -> bool {
    id == "custom"
}

pub fn fixed_model(id: &str) -> bool {
    id == APPLE_INTELLIGENCE_PROVIDER_ID
}

/// Whether a provider speaking `format` can serve `feature`. Apple
/// Intelligence only rewrites; speech needs an OpenAI-style audio endpoint.
pub fn serves(format: PostProcessApiFormat, id: &str, feature: Feature) -> bool {
    match feature {
        Feature::Rewrite => true,
        Feature::TranscriptionApi | Feature::TranscriptionFallback => {
            format == PostProcessApiFormat::OpenAi && !fixed_model(id)
        }
        _ => !fixed_model(id),
    }
}

/// Whether learning may reach this provider without the user picking it for
/// learning (the automatic validator, the secours copied when choosing
/// Clef): only Chat Completions, as before plan 17, part B.
pub fn learns_unasked(format: PostProcessApiFormat) -> bool {
    format == PostProcessApiFormat::OpenAi
}

pub fn decision_models(format: PostProcessApiFormat) -> bool {
    format == PostProcessApiFormat::OpenAi
}

pub fn caps(p: &PostProcessProvider) -> ProviderCaps {
    ProviderCaps {
        id: p.id.clone(),
        features: Feature::ALL
            .into_iter()
            .filter(|&f| serves(p.api_format, &p.id, f))
            .collect(),
        needs_key: needs_key(&p.id),
        removable: removable(&p.id),
        format_editable: format_editable(&p.id),
        fixed_model: fixed_model(&p.id),
        decision_models: decision_models(p.api_format),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_gather_the_rules_and_never_reach_the_settings_file() {
        let s = crate::settings::get_default_settings();
        let anthropic = caps(s.post_process_provider("anthropic").unwrap());
        assert_eq!(
            anthropic,
            ProviderCaps {
                id: "anthropic".into(),
                features: vec![
                    Feature::Rewrite,
                    Feature::RewriteFallback,
                    Feature::LearningValidator,
                    Feature::ValidatorFallback,
                    Feature::JudgeFallback,
                ],
                needs_key: true,
                removable: false,
                format_editable: false,
                fixed_model: false,
                decision_models: false,
            }
        );
        // Filled only in the copy get_app_settings returns: never read back.
        let mut stored = serde_json::to_value(&s).unwrap();
        stored["provider_caps"] = serde_json::to_value(vec![anthropic]).unwrap();
        let read: crate::settings::AppSettings = serde_json::from_value(stored).unwrap();
        assert!(read.provider_caps.is_empty());
        assert!(serde_json::to_value(&s)
            .unwrap()
            .get("provider_caps")
            .is_none());
    }
}
