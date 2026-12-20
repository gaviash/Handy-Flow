use crate::settings::{
    AppSettings, PostProcessApiFormat, PostProcessProvider, APPLE_INTELLIGENCE_PROVIDER_ID,
};
use serde::{Deserialize, Serialize};
use specta::Type;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Type)]
pub enum Reasoning {
    #[default]
    Off,
    Low,
    Medium,
    High,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq, Type)]
pub struct FeatureModel {
    pub provider_id: String,
    pub model: String,
    #[serde(default)]
    pub reasoning: Reasoning,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq, Type)]
pub struct FeatureModels {
    pub rewrite: FeatureModel,
    pub rewrite_fallback: FeatureModel,
    pub learning_validator: FeatureModel,
    pub transcription_api: FeatureModel,
    /// Asked once when the validator gives no answer (plan 4, task 8).
    #[serde(default)]
    pub learning_validator_fallback: FeatureModel,
    /// Asked once when the speech API fails; empty = the local model.
    #[serde(default)]
    pub transcription_fallback: FeatureModel,
    /// Asked once when the style judge's model gives no answer.
    #[serde(default)]
    pub judge_fallback: FeatureModel,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
pub struct ModelEntry {
    pub id: String,
    pub speech: bool,
    #[serde(default)]
    pub reasoning: bool,
    /// A decision model (Cloudflare Clef): probabilities, no text. Only the
    /// learning validator may use one.
    #[serde(default)]
    pub decision: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
pub enum Feature {
    Rewrite,
    RewriteFallback,
    LearningValidator,
    TranscriptionApi,
    ValidatorFallback,
    TranscriptionFallback,
    JudgeFallback,
}

impl Feature {
    pub(crate) const ALL: [Self; 7] = [
        Self::Rewrite,
        Self::RewriteFallback,
        Self::LearningValidator,
        Self::TranscriptionApi,
        Self::ValidatorFallback,
        Self::TranscriptionFallback,
        Self::JudgeFallback,
    ];

    fn speech(self) -> bool {
        matches!(self, Self::TranscriptionApi | Self::TranscriptionFallback)
    }

    fn choose(self, models: &mut FeatureModels) -> &mut FeatureModel {
        match self {
            Self::Rewrite => &mut models.rewrite,
            Self::RewriteFallback => &mut models.rewrite_fallback,
            Self::LearningValidator => &mut models.learning_validator,
            Self::TranscriptionApi => &mut models.transcription_api,
            Self::ValidatorFallback => &mut models.learning_validator_fallback,
            Self::TranscriptionFallback => &mut models.transcription_fallback,
            Self::JudgeFallback => &mut models.judge_fallback,
        }
    }

    fn choice(self, models: &FeatureModels) -> &FeatureModel {
        match self {
            Self::Rewrite => &models.rewrite,
            Self::RewriteFallback => &models.rewrite_fallback,
            Self::LearningValidator => &models.learning_validator,
            Self::TranscriptionApi => &models.transcription_api,
            Self::ValidatorFallback => &models.learning_validator_fallback,
            Self::TranscriptionFallback => &models.transcription_fallback,
            Self::JudgeFallback => &models.judge_fallback,
        }
    }
}

pub fn guess_reasoning(model: &str) -> bool {
    let lowercase = model.to_ascii_lowercase();
    let model = lowercase.rsplit('/').next().unwrap_or_default();
    [
        "gpt-oss",
        "o1",
        "o3",
        "o4",
        "gpt-5",
        "qwq",
        "qwen3",
        "deepseek-reasoner",
        "magistral",
        "gemini-2.5",
        "claude-3-7",
        "claude-sonnet-4",
        "claude-opus-4",
        "claude-haiku-4",
        "claude-sonnet-5",
        "claude-opus-5",
        "claude-haiku-5",
        "claude-fable-5",
        "claude-4",
    ]
    .iter()
    .any(|prefix| model.starts_with(prefix))
        || model.contains("-r1")
}

/// Cloudflare's Clef family and Scira's Amos answer with probabilities
/// (Clairic extracts fields: another API).
fn guess_decision(model: &str) -> bool {
    let model = model.to_ascii_lowercase();
    model
        .strip_prefix("@cf/cloudflare/clef")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
        || model
            .rsplit('/')
            .next()
            .is_some_and(|m| m.starts_with("amos-"))
}

fn guessed_model(provider_id: &str, id: String) -> ModelEntry {
    let name = id.to_ascii_lowercase();
    let speech = crate::cloud_asr::PROVIDERS
        .iter()
        .any(|(provider, models)| *provider == provider_id && models.contains(&id.as_str()))
        || name.starts_with("whisper-")
        || name.starts_with("gpt-4o-transcribe")
        || name.starts_with("gpt-4o-mini-transcribe");
    let decision = !speech && guess_decision(&id);
    ModelEntry {
        reasoning: !speech && !decision && guess_reasoning(&id),
        id,
        speech,
        decision,
    }
}

pub fn migrate(s: &mut AppSettings) -> bool {
    if s.features_migrated {
        return false;
    }

    let choice = |id: &str, models: &std::collections::HashMap<String, String>| FeatureModel {
        provider_id: id.to_owned(),
        model: models
            .get(id)
            .map(|model| model.trim().to_owned())
            .unwrap_or_default(),
        reasoning: Reasoning::Off,
    };
    let rewrite = choice(&s.post_process_provider_id, &s.post_process_models);
    let rewrite_fallback = choice(&s.post_process_fallback_provider_id, &s.post_process_models);
    let transcription_api = choice(&s.cloud_asr.provider_id, &s.cloud_asr.models);
    // Frozen rule of this one-time migration: not crate::providers, which
    // may open more features to a provider later (plan 17).
    let legacy_judge = |id: &str| {
        let provider = s.post_process_provider(id)?;
        let model = if id == "groq" {
            crate::adaptive::GROQ_SPARE_MODEL.to_owned()
        } else {
            choice(id, &s.post_process_models).model
        };
        (provider.api_format == PostProcessApiFormat::OpenAi
            && id != APPLE_INTELLIGENCE_PROVIDER_ID
            && has_key(s, id)
            && !model.is_empty())
        .then(|| FeatureModel {
            provider_id: id.to_owned(),
            reasoning: validator_default(&model),
            model,
        })
    };
    let learning_validator = legacy_judge(&s.learning_judge_provider_id)
        .or_else(|| legacy_judge("groq"))
        .or_else(|| {
            s.post_process_enabled
                .then(|| legacy_judge(&s.post_process_provider_id))
                .flatten()
        })
        .unwrap_or_default();

    let mut add = |provider: &str, model: &str, speech| {
        let model = model.trim();
        if !model.is_empty() {
            let entries = s.provider_models.entry(provider.to_owned()).or_default();
            let entry = ModelEntry {
                id: model.to_owned(),
                speech,
                reasoning: !speech && guess_reasoning(model),
                decision: false,
            };
            if let Some(existing) = entries.iter_mut().find(|existing| existing.id == model) {
                *existing = entry;
            } else {
                entries.push(entry);
            }
        }
    };
    for (provider, models) in crate::cloud_asr::PROVIDERS {
        for model in *models {
            add(provider, model, true);
        }
    }
    for (provider, model) in &s.post_process_models {
        add(
            provider,
            model.as_str(),
            guessed_model(provider, model.trim().to_owned()).speech,
        );
    }
    for (provider, model) in &s.cloud_asr.models {
        add(provider, model, true);
    }
    add(
        &learning_validator.provider_id,
        &learning_validator.model,
        false,
    );
    s.features = FeatureModels {
        rewrite,
        rewrite_fallback,
        learning_validator,
        transcription_api,
        learning_validator_fallback: FeatureModel::default(),
        transcription_fallback: FeatureModel::default(),
        judge_fallback: FeatureModel::default(),
    };
    s.features_migrated = true;
    true
}

fn validator_default(model: &str) -> Reasoning {
    if guess_reasoning(model) {
        Reasoning::Medium
    } else {
        Reasoning::Off
    }
}

fn has_key(s: &AppSettings, id: &str) -> bool {
    !crate::providers::needs_key(id)
        || s.post_process_api_keys
            .get(id)
            .is_some_and(|key| !key.trim().is_empty())
}

#[derive(Clone, Copy, Debug, Serialize, Type, PartialEq, Eq)]
pub enum FeatureProblem {
    NotChosen,
    NoProvider,
    NoKey,
    NoModel,
    RewriteOff,
    LearningOff,
    ValidatorOff,
    ContextOff,
    NotSpeechModel,
    NotChatModel,
    UnsupportedProvider,
}

/// Why a secours answered instead of the main model (plan 4, task 8 bis).
#[derive(Clone, Copy, Debug, Serialize, Type, PartialEq, Eq)]
pub enum SecoursReason {
    Quota,
    Timeout,
    Network,
    Server,
    Refused,
    Empty,
    NoAnswer,
}

#[derive(Clone, Copy, Debug, Serialize, Type, PartialEq, Eq)]
pub struct SecoursUse {
    /// Unix seconds.
    pub at: i64,
    pub reason: SecoursReason,
}

/// The HTTP status at the head of a provider error (`llm_client`,
/// `cloud_asr`), never one quoted in its body.
fn status_code(error: &str) -> Option<u16> {
    let rest = error
        .strip_prefix("API request failed with status ")
        .or_else(|| error.strip_prefix("HTTP "))?;
    rest.get(..3)?.parse().ok()
}

/// The reason in a provider error.
pub fn reason_of(error: &str) -> SecoursReason {
    match status_code(error) {
        Some(429) => SecoursReason::Quota,
        Some(500..=599) => SecoursReason::Server,
        Some(_) => SecoursReason::Refused,
        None if error.to_lowercase().contains("timed out") || error.contains("Timeout") => {
            SecoursReason::Timeout
        }
        None => SecoursReason::Network,
    }
}

static USED: std::sync::Mutex<Vec<(Feature, SecoursUse)>> = std::sync::Mutex::new(Vec::new());

fn secours_used_at(secours: Feature, reason: SecoursReason, at: i64) {
    let mut used = USED.lock().unwrap_or_else(|e| e.into_inner());
    used.retain(|(f, _)| *f != secours);
    used.push((secours, SecoursUse { at, reason }));
}

/// Notes that `secours` answered for its feature, for the log and the
/// settings line. Never the text (plan 3, K).
pub fn secours_used(secours: Feature, reason: SecoursReason) {
    log::info!("Secours {secours:?} used ({reason:?})");
    secours_used_at(secours, reason, chrono::Utc::now().timestamp());
}

/// A model that answered 429 is skipped this long, so each dictation doesn't
/// wait for it again. Per model: Groq's quotas are.
const QUOTA_S: i64 = 300;
static QUOTA: std::sync::Mutex<Vec<(String, String, i64)>> = std::sync::Mutex::new(Vec::new());

fn note_quota_at(provider: &str, model: &str, now: i64) {
    let mut q = QUOTA.lock().unwrap_or_else(|e| e.into_inner());
    q.retain(|(p, m, at)| !(p == provider && m == model) && now - at < QUOTA_S);
    q.push((provider.to_owned(), model.to_owned(), now));
}

fn at_quota_at(provider: &str, model: &str, now: i64) -> bool {
    QUOTA
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|(p, m, at)| p == provider && m == model && now - at <= QUOTA_S)
}

/// Remembers a 429 from `model`; any other error is ignored.
pub fn note_error(provider: &str, model: &str, error: &str) {
    if reason_of(error) == SecoursReason::Quota {
        log::warn!("Provider '{provider}' ({model}) is at quota; skipped for {QUOTA_S} s");
        note_quota_at(provider, model, chrono::Utc::now().timestamp());
    }
}

pub fn at_quota(provider: &str, model: &str) -> bool {
    at_quota_at(provider, model, chrono::Utc::now().timestamp())
}

#[derive(Serialize, Type)]
pub struct FeatureStatus {
    pub feature: Feature,
    pub provider_label: Option<String>,
    pub model: Option<String>,
    pub automatic: bool,
    pub problem: Option<FeatureProblem>,
    pub reasoning: Reasoning,
    pub model_reasons: bool,
    /// The last time this secours answered, since the app started.
    pub secours_used: Option<SecoursUse>,
    /// Its model answered 429 a few minutes ago: skipped for now.
    pub at_quota: bool,
}

fn model_entry<'a>(s: &'a AppSettings, choice: &FeatureModel) -> Option<&'a ModelEntry> {
    s.provider_models
        .get(&choice.provider_id)?
        .iter()
        .find(|m| m.id == choice.model)
}

fn validate_choice<'a>(
    s: &'a AppSettings,
    f: Feature,
    choice: &FeatureModel,
) -> Result<(&'a PostProcessProvider, &'a ModelEntry), FeatureProblem> {
    use FeatureProblem::*;
    if choice.provider_id.is_empty() {
        return Err(NotChosen);
    }
    let p = s
        .post_process_provider(&choice.provider_id)
        .ok_or(NoProvider)?;
    if !crate::providers::serves(p.api_format, &p.id, f) {
        return Err(UnsupportedProvider);
    }
    let m = model_entry(s, choice).ok_or(NoModel)?;
    match (f.speech(), m.speech) {
        (true, false) => Err(NotSpeechModel),
        (false, true) => Err(NotChatModel),
        _ if m.decision
            && (f != Feature::LearningValidator
                || !crate::providers::decision_models(p.api_format)) =>
        {
            Err(NotChatModel)
        }
        _ => Ok((p, m)),
    }
}

pub type Target = (PostProcessProvider, String, String, Reasoning);

fn resolved_choice(s: &AppSettings, f: Feature) -> (&FeatureModel, bool) {
    let choice = f.choice(&s.features);
    let automatic = f == Feature::LearningValidator && choice.provider_id.is_empty();
    (
        if automatic {
            &s.features.rewrite
        } else {
            choice
        },
        automatic,
    )
}

fn resolve(s: &AppSettings, f: Feature) -> Result<Target, FeatureProblem> {
    use FeatureProblem::*;
    let (choice, automatic) = resolved_choice(s, f);
    if automatic && !s.post_process_enabled {
        return Err(RewriteOff);
    }
    // The automatic validator never reaches a provider it couldn't before.
    if automatic
        && s.post_process_provider(&choice.provider_id)
            .is_some_and(|p| !crate::providers::learns_unasked(p.api_format))
    {
        return Err(UnsupportedProvider);
    }
    let (p, m) = validate_choice(s, f, choice)?;
    if !has_key(s, &p.id) {
        return Err(NoKey);
    }
    let key = s
        .post_process_api_keys
        .get(&p.id)
        .map(|k| k.trim().to_owned())
        .unwrap_or_default();
    let reasoning = if !m.reasoning {
        Reasoning::Off
    } else if automatic {
        Reasoning::Medium
    } else {
        choice.reasoning
    };
    Ok((p.clone(), key, m.id.clone(), reasoning))
}

pub fn feature_target(s: &AppSettings, f: Feature) -> Option<Target> {
    resolve(s, f).ok()
}

/// Whether the feature's usable model is a decision model.
pub fn is_decision(s: &AppSettings, f: Feature) -> bool {
    // The chosen model's kind, usable or not: Clef without its key still
    // hands the lessons to a chat model.
    model_entry(s, resolved_choice(s, f).0).is_some_and(|m| m.decision)
}

/// The style judge writes lessons: the validator's model when it writes
/// text, else the validator's secours, else the rewrite model.
pub fn chat_target(s: &AppSettings) -> Option<Target> {
    if !is_decision(s, Feature::LearningValidator) {
        return feature_target(s, Feature::LearningValidator);
    }
    feature_target(s, Feature::ValidatorFallback).or_else(|| feature_target(s, Feature::Rewrite))
}

pub fn feature_status(s: &AppSettings, f: Feature) -> FeatureStatus {
    use FeatureProblem::*;
    let (choice, automatic) = resolved_choice(s, f);
    let model_reasons = model_entry(s, choice).is_some_and(|m| m.reasoning);
    let problem = match f {
        Feature::LearningValidator if !s.learning_judge_enabled => Some(ValidatorOff),
        Feature::LearningValidator if !s.learning_enabled => Some(LearningOff),
        Feature::LearningValidator if !s.context_send_enabled => Some(ContextOff),
        Feature::Rewrite if !s.post_process_enabled => Some(RewriteOff),
        _ => resolve(s, f).err(),
    };
    FeatureStatus {
        feature: f,
        automatic,
        problem,
        model_reasons,
        provider_label: s
            .post_process_provider(&choice.provider_id)
            .map(|p| p.label.clone()),
        model: (!choice.model.is_empty()).then(|| choice.model.clone()),
        reasoning: if !model_reasons {
            Reasoning::Off
        } else if automatic {
            Reasoning::Medium
        } else {
            choice.reasoning
        },
        secours_used: USED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|(used, _)| *used == f)
            .map(|(_, u)| *u),
        at_quota: at_quota(&choice.provider_id, &choice.model),
    }
}

fn set_feature_model_in(
    s: &mut AppSettings,
    feature: Feature,
    mut choice: FeatureModel,
) -> Result<(), String> {
    if choice.provider_id.is_empty() {
        choice = FeatureModel::default();
    } else {
        let (_, entry) =
            validate_choice(s, feature, &choice).map_err(|problem| format!("{problem:?}"))?;
        if !entry.reasoning {
            choice.reasoning = Reasoning::Off;
        }
        // Task 8: a decision validator keeps the chat model it replaces as
        // its secours, unless the user chose one.
        if entry.decision
            && s.features
                .learning_validator_fallback
                .provider_id
                .is_empty()
        {
            let (old, automatic) = resolved_choice(s, Feature::LearningValidator);
            let mut old = old.clone();
            // A copy nobody asked for: never to a provider learning can't reach unasked.
            if validate_choice(s, Feature::ValidatorFallback, &old)
                .is_ok_and(|(p, _)| crate::providers::learns_unasked(p.api_format))
            {
                // The automatic validator asked the rewrite model with medium
                // reasoning; a chosen one keeps its own level.
                if automatic {
                    let reasons = model_entry(s, &old).is_some_and(|m| m.reasoning);
                    old.reasoning = if reasons {
                        Reasoning::Medium
                    } else {
                        Reasoning::Off
                    };
                }
                s.features.learning_validator_fallback = old;
            }
        }
    }
    *feature.choose(&mut s.features) = choice;
    Ok(())
}

fn remove_provider_model_in(
    s: &mut AppSettings,
    provider_id: &str,
    model_id: &str,
) -> Vec<Feature> {
    if let Some(models) = s.provider_models.get_mut(provider_id) {
        models.retain(|m| m.id != model_id);
    }
    let mut reset = Vec::new();
    for feature in Feature::ALL {
        let choice = feature.choose(&mut s.features);
        if choice.provider_id == provider_id && choice.model == model_id {
            *choice = FeatureModel::default();
            reset.push(feature);
        }
    }
    reset
}

fn provider_users(s: &AppSettings, provider_id: &str) -> Vec<Feature> {
    Feature::ALL
        .into_iter()
        .filter(|feature| feature.choice(&s.features).provider_id == provider_id)
        .collect()
}

fn remove_custom_provider_in(s: &mut AppSettings, provider_id: &str) -> Result<(), Vec<Feature>> {
    let used = provider_users(s, provider_id);
    if !used.is_empty() || !crate::providers::removable(provider_id) {
        return Err(used);
    }
    s.post_process_providers
        .retain(|provider| provider.id != provider_id);
    s.provider_models.remove(provider_id);
    Ok(())
}

use crate::settings::{get_settings, write_settings};
use tauri::AppHandle;

static EDIT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn edit_settings<T, E>(
    app: &AppHandle,
    edit: impl FnOnce(&mut AppSettings) -> Result<T, E>,
) -> Result<T, E> {
    let _lock = EDIT_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut settings = get_settings(app);
    let result = edit(&mut settings)?;
    write_settings(app, settings);
    Ok(result)
}

#[tauri::command]
#[specta::specta]
pub fn get_feature_statuses(app: AppHandle) -> Vec<FeatureStatus> {
    let settings = get_settings(&app);
    Feature::ALL
        .into_iter()
        .map(|feature| feature_status(&settings, feature))
        .collect()
}

#[tauri::command]
#[specta::specta]
pub fn set_feature_model(
    app: AppHandle,
    feature: Feature,
    choice: FeatureModel,
) -> Result<(), String> {
    edit_settings(&app, |settings| {
        set_feature_model_in(settings, feature, choice)
    })
}

#[tauri::command]
#[specta::specta]
pub fn set_provider_models(
    app: AppHandle,
    provider_id: String,
    models: Vec<ModelEntry>,
) -> Result<(), String> {
    edit_settings(&app, |settings| {
        if settings.post_process_provider(&provider_id).is_none() {
            return Err("NoProvider".into());
        }
        let mut ids = std::collections::HashSet::new();
        let models: Vec<_> = models
            .into_iter()
            .filter_map(|mut model| {
                model.id = model.id.trim().to_owned();
                let known = settings
                    .provider_models
                    .get(&provider_id)
                    .is_some_and(|entries| entries.iter().any(|entry| entry.id == model.id));
                if !known && !model.speech && !model.reasoning && !model.decision {
                    model = guessed_model(&provider_id, model.id);
                }
                model.decision &= !model.speech;
                model.reasoning &= !model.speech && !model.decision;
                (!model.id.is_empty() && ids.insert(model.id.clone())).then_some(model)
            })
            .collect();
        settings.provider_models.insert(provider_id.clone(), models);
        for feature in provider_users(settings, &provider_id) {
            let choice = feature.choice(&settings.features);
            if choice.model.is_empty() {
                continue;
            }
            let (_, entry) =
                validate_choice(settings, feature, choice).map_err(|_| "ModelInUse".to_owned())?;
            if !entry.reasoning {
                feature.choose(&mut settings.features).reasoning = Reasoning::Off;
            }
        }
        Ok(())
    })
}

#[tauri::command]
#[specta::specta]
pub fn remove_provider_model(
    app: AppHandle,
    provider_id: String,
    model_id: String,
) -> Result<Vec<Feature>, String> {
    edit_settings(&app, |settings| {
        Ok(remove_provider_model_in(settings, &provider_id, &model_id))
    })
}

#[tauri::command]
#[specta::specta]
pub fn upsert_provider(
    app: AppHandle,
    provider_id: Option<String>,
    label: String,
    base_url: String,
) -> Result<String, String> {
    let label = label.trim();
    let base_url = base_url.trim();
    let url = reqwest::Url::parse(base_url).map_err(|_| "InvalidUrl")?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("InvalidUrl".into());
    }
    edit_settings(&app, |settings| {
        if let Some(id) = provider_id {
            let p = settings
                .post_process_provider_mut(&id)
                .ok_or("NoProvider")?;
            if !p.allow_base_url_edit {
                return Err("InvalidUrl".into());
            }
            p.base_url = base_url.to_owned();
            return Ok(id);
        }
        if label.is_empty() {
            return Err("MissingLabel".into());
        }
        let id = (1..)
            .map(|n| format!("custom-{n}"))
            .find(|id| settings.post_process_provider(id).is_none())
            .expect("finite provider list");
        settings.post_process_providers.push(PostProcessProvider {
            id: id.clone(),
            label: label.to_owned(),
            base_url: base_url.to_owned(),
            allow_base_url_edit: true,
            models_endpoint: Some("/models".into()),
            supports_structured_output: false,
            api_format: PostProcessApiFormat::OpenAi,
        });
        Ok(id)
    })
}

fn set_api_format_in(
    s: &mut AppSettings,
    provider_id: &str,
    api_format: PostProcessApiFormat,
) -> Result<(), String> {
    if !crate::providers::format_editable(provider_id) {
        return Err("UnsupportedProvider".into());
    }
    if provider_users(s, provider_id).into_iter().any(|feature| {
        !crate::providers::serves(api_format, provider_id, feature)
            || (!crate::providers::decision_models(api_format)
                && model_entry(s, feature.choice(&s.features)).is_some_and(|m| m.decision))
    }) {
        return Err("FormatInUse".into());
    }
    let provider = s
        .post_process_provider_mut(provider_id)
        .ok_or("NoProvider")?;
    provider.api_format = api_format;
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn change_post_process_api_format_setting(
    app: AppHandle,
    provider_id: String,
    api_format: PostProcessApiFormat,
) -> Result<(), String> {
    edit_settings(&app, |s| set_api_format_in(s, &provider_id, api_format))
}

#[tauri::command]
#[specta::specta]
pub fn change_post_process_api_key_setting(
    app: AppHandle,
    provider_id: String,
    api_key: String,
) -> Result<(), String> {
    let _lock = EDIT_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    if get_settings(&app)
        .post_process_provider(&provider_id)
        .is_none()
    {
        return Err("NoProvider".into());
    }
    crate::settings::update_provider_key(&app, &provider_id, &api_key)
}

#[tauri::command]
#[specta::specta]
pub fn remove_custom_provider(app: AppHandle, provider_id: String) -> Result<(), Vec<Feature>> {
    edit_settings(&app, |settings| {
        remove_custom_provider_in(settings, &provider_id)?;
        crate::settings::update_provider_key(&app, &provider_id, "").map_err(|_| Vec::new())?;
        Ok(())
    })
}

fn provider_connection(s: &AppSettings, id: &str) -> Result<(PostProcessProvider, String), String> {
    let provider = s.post_process_provider(id).ok_or("NoProvider")?;
    if !has_key(s, id) {
        return Err("NoKey".into());
    }
    let key = s.post_process_api_keys.get(id).cloned().unwrap_or_default();
    Ok((provider.clone(), key))
}

#[tauri::command]
#[specta::specta]
pub async fn refresh_provider_models(
    app: AppHandle,
    provider_id: String,
) -> Result<Vec<ModelEntry>, String> {
    let settings = get_settings(&app);
    let (provider, key) = provider_connection(&settings, &provider_id)?;
    let ids = if crate::providers::fixed_model(&provider_id) {
        vec![crate::settings::APPLE_INTELLIGENCE_DEFAULT_MODEL_ID.to_owned()]
    } else {
        crate::llm_client::fetch_models(&provider, key).await?
    };
    Ok(ids
        .into_iter()
        .map(|id| guessed_model(&provider_id, id))
        .collect())
}

#[tauri::command]
#[specta::specta]
pub async fn test_provider(app: AppHandle, provider_id: String) -> Result<String, String> {
    let settings = get_settings(&app);
    let (provider, key) = provider_connection(&settings, &provider_id)?;
    if crate::providers::fixed_model(&provider_id) {
        return Ok("ok".into());
    }
    if provider.models_endpoint.is_some() {
        crate::llm_client::fetch_models(&provider, key).await?;
    } else {
        let model = settings
            .provider_models
            .get(&provider_id)
            .and_then(|models| models.iter().find(|model| !model.speech))
            .ok_or("NoModel")?;
        let response = tokio::time::timeout(
            std::time::Duration::from_secs(15),
            crate::llm_client::send_chat_completion(
                &provider,
                key,
                &model.id,
                "Reply OK.".into(),
                None,
            ),
        )
        .await
        .map_err(|_| "Timeout")?;
        if let Err(error) = response {
            return Err(if error.contains("status 401") {
                "HTTP 401"
            } else if error.contains("status 403") {
                "HTTP 403"
            } else {
                "ConnectionFailed"
            }
            .into());
        }
    }
    Ok("ok".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(provider_id: &str, model: &str) -> FeatureModel {
        FeatureModel {
            provider_id: provider_id.into(),
            model: model.into(),
            ..Default::default()
        }
    }

    fn legacy() -> AppSettings {
        let mut s = AppSettings::default();
        s.post_process_enabled = true;
        s.post_process_provider_id = "openai".into();
        s.post_process_fallback_provider_id = "groq".into();
        s.post_process_models
            .insert("openai".into(), "gpt-5-mini".into());
        s.post_process_models.insert("groq".into(), "llama".into());
        s.post_process_api_keys
            .insert("openai".into(), "test-key".into());
        s.post_process_api_keys
            .insert("groq".into(), "test-key".into());
        s.cloud_asr.provider_id = "groq".into();
        s
    }

    #[test]
    fn migration_keeps_the_rewrite_its_fallback_and_speech_api() {
        let mut s = legacy();
        migrate(&mut s);
        assert_eq!(s.features.rewrite, choice("openai", "gpt-5-mini"));
        assert_eq!(s.features.rewrite_fallback, choice("groq", "llama"));
        assert_eq!(
            s.features.transcription_api,
            choice("groq", "whisper-large-v3")
        );
        assert!(
            model_entry(&s, &s.features.transcription_api)
                .unwrap()
                .speech
        );
        assert!(model_entry(&s, &s.features.rewrite).unwrap().reasoning);
        assert_eq!(s.post_process_models["groq"], "llama");
    }

    #[test]
    fn migration_freezes_the_judge_groq_spare_model_once() {
        let mut s = legacy();
        assert!(migrate(&mut s));
        assert_eq!(
            s.features.learning_validator,
            FeatureModel {
                reasoning: Reasoning::Medium,
                ..choice("groq", crate::adaptive::GROQ_SPARE_MODEL)
            }
        );
        s.features.learning_validator = choice("openai", "gpt-5-mini");
        assert!(!migrate(&mut s));
        assert_eq!(
            s.features.learning_validator,
            choice("openai", "gpt-5-mini")
        );
    }

    #[test]
    fn automatic_validator_follows_the_rewrite_live_and_respects_its_switch() {
        let mut s = legacy();
        s.post_process_enabled = false;
        s.post_process_api_keys.remove("groq");
        migrate(&mut s);
        assert_eq!(s.features.learning_validator, FeatureModel::default());
        assert!(feature_target(&s, Feature::LearningValidator).is_none());
        s.post_process_enabled = true;
        assert_eq!(
            feature_target(&s, Feature::LearningValidator).unwrap().2,
            "gpt-5-mini"
        );
        s.provider_models
            .get_mut("openai")
            .unwrap()
            .push(guessed_model("openai", "gpt-4o-mini".into()));
        s.features.rewrite.model = "gpt-4o-mini".into();
        assert_eq!(
            feature_target(&s, Feature::LearningValidator).unwrap().2,
            "gpt-4o-mini"
        );
        assert_eq!(
            feature_target(&s, Feature::LearningValidator).unwrap().3,
            Reasoning::Off
        );
    }

    #[test]
    fn validator_can_differ_from_rewrite_even_when_rewriting_is_off() {
        let mut s = legacy();
        migrate(&mut s);
        s.post_process_enabled = false;
        let (provider, _, model, reasoning) =
            feature_target(&s, Feature::LearningValidator).unwrap();
        assert_eq!(provider.id, "groq");
        assert_eq!(model, crate::adaptive::GROQ_SPARE_MODEL);
        assert_eq!(reasoning, Reasoning::Medium);
        s.context_send_enabled = false;
        assert_eq!(
            feature_status(&s, Feature::LearningValidator).problem,
            Some(FeatureProblem::ContextOff)
        );
    }

    #[test]
    fn speech_feature_only_accepts_speech_models_and_reports_missing_keys() {
        let mut s = legacy();
        migrate(&mut s);
        assert!(
            set_feature_model_in(&mut s, Feature::TranscriptionApi, choice("groq", "llama"))
                .is_err()
        );
        s.post_process_api_keys.remove("groq");
        assert_eq!(
            feature_status(&s, Feature::TranscriptionApi).problem,
            Some(FeatureProblem::NoKey)
        );
        s.features.transcription_api = choice("groq", "llama");
        assert_eq!(
            feature_status(&s, Feature::TranscriptionApi).problem,
            Some(FeatureProblem::NotSpeechModel)
        );
        assert!(feature_target(&s, Feature::TranscriptionApi).is_none());
    }

    #[test]
    fn remove_provider_refuses_active_features_and_remove_model_clears_them() {
        let mut s = legacy();
        s.post_process_provider_id = "custom".into();
        s.post_process_models
            .insert("custom".into(), "local".into());
        migrate(&mut s);
        assert_eq!(
            remove_custom_provider_in(&mut s, "custom"),
            Err(vec![Feature::Rewrite])
        );
        assert_eq!(
            remove_provider_model_in(&mut s, "custom", "local"),
            vec![Feature::Rewrite]
        );
        assert_eq!(s.features.rewrite, FeatureModel::default());
        assert_eq!(remove_custom_provider_in(&mut s, "custom"), Ok(()));
        assert!(s.post_process_provider("custom").is_none());
    }

    /// Plan 17: what each provider may do, frozen before the rules moved.
    #[test]
    fn provider_rules_are_frozen() {
        use Feature::*;
        let mut s = legacy();
        migrate(&mut s);
        for id in ["custom-x", APPLE_INTELLIGENCE_PROVIDER_ID] {
            s.post_process_providers.push(PostProcessProvider {
                id: id.into(),
                ..s.post_process_provider("custom").unwrap().clone()
            });
        }
        s.post_process_api_keys.clear();
        let all = &Feature::ALL[..];
        let served: [(&str, &[Feature]); 6] = [
            ("openai", all),
            ("groq", all),
            ("custom", all),
            ("custom-x", all),
            (
                "anthropic",
                &[
                    Rewrite,
                    RewriteFallback,
                    LearningValidator,
                    ValidatorFallback,
                    JudgeFallback,
                ],
            ),
            (APPLE_INTELLIGENCE_PROVIDER_ID, &[Rewrite]),
        ];
        for (id, features) in served {
            for f in Feature::ALL {
                let refused = matches!(
                    validate_choice(&s, f, &choice(id, "x")),
                    Err(FeatureProblem::UnsupportedProvider)
                );
                assert_eq!(!refused, features.contains(&f), "{id} {f:?}");
            }
            let keyless = id.starts_with("custom") || id == APPLE_INTELLIGENCE_PROVIDER_ID;
            assert_eq!(has_key(&s, id), keyless, "{id}");
        }
        for id in ["openai", "anthropic", APPLE_INTELLIGENCE_PROVIDER_ID] {
            assert!(remove_custom_provider_in(&mut s, id).is_err(), "{id}");
        }
        for id in ["custom-x", "openai"] {
            assert_eq!(
                set_api_format_in(&mut s, id, PostProcessApiFormat::Anthropic),
                Err("UnsupportedProvider".into())
            );
        }
        // An absent custom still used by the speech API: in use before missing.
        s.features.transcription_api = choice("custom", "w");
        s.post_process_providers.retain(|p| p.id != "custom");
        assert_eq!(
            set_api_format_in(&mut s, "custom", PostProcessApiFormat::Anthropic),
            Err("FormatInUse".into())
        );
        assert_eq!(
            set_api_format_in(&mut s, "custom", PostProcessApiFormat::OpenAi),
            Err("NoProvider".into())
        );
        assert_eq!(remove_custom_provider_in(&mut s, "custom-x"), Ok(()));
    }

    #[test]
    fn rejects_format_changes_that_would_break_the_speech_api() {
        let mut s = legacy();
        s.cloud_asr.provider_id = "custom".into();
        s.cloud_asr
            .models
            .insert("custom".into(), "local-whisper".into());
        migrate(&mut s);
        assert_eq!(
            set_api_format_in(&mut s, "custom", PostProcessApiFormat::Anthropic),
            Err("FormatInUse".into())
        );
        assert!(feature_target(&s, Feature::TranscriptionApi).is_some());
    }

    /// Plan 17, part B: Claude learns where the user picked it, never by default.
    #[test]
    fn claude_serves_learning_only_where_chosen() {
        use Feature::*;
        let claude = choice("anthropic", "claude-haiku-5-5");
        let clef = choice("cloudflare", "@cf/cloudflare/clef-omni");
        let mut s = with_clef(legacy());
        s.post_process_enabled = false;
        s.post_process_api_keys.remove("groq");
        migrate(&mut s);
        s.post_process_enabled = true;
        s.post_process_api_keys
            .insert("anthropic".into(), "test-key".into());
        s.provider_models.insert(
            "anthropic".into(),
            vec![guessed_model("anthropic", claude.model.clone())],
        );
        for f in [TranscriptionApi, TranscriptionFallback] {
            assert_eq!(
                set_feature_model_in(&mut s, f, claude.clone()),
                Err("UnsupportedProvider".into())
            );
        }
        // Claude rewrites: the automatic validator stays on the PC, and
        // choosing Clef doesn't hand Claude to the validator's secours.
        s.features.rewrite = claude.clone();
        assert_eq!(
            resolve(&s, LearningValidator).err(),
            Some(FeatureProblem::UnsupportedProvider)
        );
        set_feature_model_in(&mut s, LearningValidator, clef.clone()).unwrap();
        assert_eq!(
            s.features.learning_validator_fallback,
            FeatureModel::default()
        );
        // Picked: each learning feature calls Claude.
        for f in [LearningValidator, ValidatorFallback, JudgeFallback] {
            set_feature_model_in(&mut s, f, claude.clone()).unwrap();
            assert_eq!(feature_target(&s, f).unwrap().0.id, "anthropic", "{f:?}");
        }
        // Clef replacing a chosen Claude doesn't keep it as the secours either.
        s.features.learning_validator_fallback = FeatureModel::default();
        set_feature_model_in(&mut s, LearningValidator, clef).unwrap();
        assert_eq!(
            s.features.learning_validator_fallback,
            FeatureModel::default()
        );
        // Clef needs Chat Completions: never a decision model on Claude, and
        // a custom server holding Clef keeps its format.
        s.provider_models.get_mut("anthropic").unwrap()[0].decision = true;
        assert_eq!(
            validate_choice(&s, LearningValidator, &claude).err(),
            Some(FeatureProblem::NotChatModel)
        );
        s.provider_models.insert(
            "custom".into(),
            vec![guessed_model("custom", "@cf/cloudflare/clef-omni".into())],
        );
        s.features.learning_validator = choice("custom", "@cf/cloudflare/clef-omni");
        assert_eq!(
            set_api_format_in(&mut s, "custom", PostProcessApiFormat::Anthropic),
            Err("FormatInUse".into())
        );
    }

    fn with_clef(mut s: AppSettings) -> AppSettings {
        s.post_process_api_keys
            .insert("cloudflare".into(), "test-key".into());
        s.provider_models.insert(
            "cloudflare".into(),
            vec![
                guessed_model("cloudflare", "@cf/cloudflare/clef-omni".into()),
                guessed_model("cloudflare", "@cf/google/gemma-3-12b-it".into()),
            ],
        );
        s
    }

    #[test]
    fn decision_models_are_detected_and_never_speech_or_reasoning() {
        for id in [
            "@cf/cloudflare/clef-omni",
            "@cf/cloudflare/clef",
            "amos-small",
        ] {
            let m = guessed_model("cloudflare", id.into());
            assert!(m.decision && !m.speech && !m.reasoning, "{id}");
        }
        for id in [
            "@cf/meta/llama-3.1-8b-instruct",
            "whisper-large-v3",
            "clefs",
            // Clairic extracts fields: not the questions the validator asks.
            "@cf/cloudflare/clairic-1",
        ] {
            assert!(!guessed_model("cloudflare", id.into()).decision, "{id}");
        }
        // Settings saved before plan 4 task 8 have no `decision` field.
        let old: ModelEntry = serde_json::from_str(r#"{"id":"llama","speech":false}"#).unwrap();
        assert!(!old.decision);
    }

    #[test]
    fn a_decision_model_serves_the_learning_validator_only() {
        let mut s = with_clef(legacy());
        migrate(&mut s);
        let clef = choice("cloudflare", "@cf/cloudflare/clef-omni");
        for f in [
            Feature::Rewrite,
            Feature::RewriteFallback,
            Feature::ValidatorFallback,
        ] {
            assert!(
                set_feature_model_in(&mut s, f, clef.clone()).is_err(),
                "{f:?}"
            );
        }
        assert!(set_feature_model_in(&mut s, Feature::TranscriptionApi, clef.clone()).is_err());
        assert!(set_feature_model_in(&mut s, Feature::LearningValidator, clef).is_ok());
        assert!(is_decision(&s, Feature::LearningValidator));
        assert!(!is_decision(&s, Feature::Rewrite));
    }

    #[test]
    fn a_decision_validator_keeps_the_chat_one_as_its_secours() {
        let mut s = with_clef(legacy());
        migrate(&mut s);
        let chat = s.features.learning_validator.clone();
        assert!(!chat.provider_id.is_empty());
        let clef = choice("cloudflare", "@cf/cloudflare/clef-omni");
        set_feature_model_in(&mut s, Feature::LearningValidator, clef.clone()).unwrap();
        assert_eq!(s.features.learning_validator_fallback, chat);
        // A level the user set on the chat model is kept.
        let mut off = with_clef(legacy());
        migrate(&mut off);
        off.features.learning_validator.reasoning = Reasoning::Off;
        let old = off.features.learning_validator.clone();
        set_feature_model_in(&mut off, Feature::LearningValidator, clef.clone()).unwrap();
        assert_eq!(off.features.learning_validator_fallback, old);
        // A secours the user chose is never replaced.
        let gemma = choice("cloudflare", "@cf/google/gemma-3-12b-it");
        set_feature_model_in(&mut s, Feature::ValidatorFallback, gemma.clone()).unwrap();
        set_feature_model_in(&mut s, Feature::LearningValidator, FeatureModel::default()).unwrap();
        set_feature_model_in(&mut s, Feature::LearningValidator, clef).unwrap();
        assert_eq!(s.features.learning_validator_fallback, gemma);
    }

    #[test]
    fn an_automatic_validator_hands_the_rewrite_model_to_its_secours() {
        let mut s = with_clef(legacy());
        s.post_process_enabled = false;
        s.post_process_api_keys.remove("groq");
        migrate(&mut s);
        s.post_process_enabled = true;
        assert_eq!(s.features.learning_validator, FeatureModel::default());
        let clef = choice("cloudflare", "@cf/cloudflare/clef-omni");
        set_feature_model_in(&mut s, Feature::LearningValidator, clef).unwrap();
        assert_eq!(
            s.features.learning_validator_fallback,
            FeatureModel {
                reasoning: Reasoning::Medium,
                ..choice("openai", "gpt-5-mini")
            }
        );
        // A model the user marked as reasoning, unknown by name: Medium too,
        // as the automatic validator used it.
        let mut s = with_clef(legacy());
        s.post_process_enabled = false;
        s.post_process_api_keys.remove("groq");
        migrate(&mut s);
        s.post_process_enabled = true;
        s.provider_models
            .get_mut("openai")
            .unwrap()
            .push(ModelEntry {
                id: "house-thinker".into(),
                speech: false,
                reasoning: true,
                decision: false,
            });
        s.features.rewrite = choice("openai", "house-thinker");
        let clef = choice("cloudflare", "@cf/cloudflare/clef-omni");
        set_feature_model_in(&mut s, Feature::LearningValidator, clef).unwrap();
        assert_eq!(
            s.features.learning_validator_fallback.reasoning,
            Reasoning::Medium
        );
    }

    #[test]
    fn the_style_judge_keeps_a_chat_model() {
        let mut s = with_clef(legacy());
        migrate(&mut s);
        let chat = feature_target(&s, Feature::LearningValidator).unwrap();
        // Today: the judge asks the validator's model.
        assert_eq!(chat_target(&s).unwrap().2, chat.2);
        let clef = choice("cloudflare", "@cf/cloudflare/clef-omni");
        set_feature_model_in(&mut s, Feature::LearningValidator, clef).unwrap();
        // A decision validator: its chat secours writes the lessons.
        assert_eq!(chat_target(&s).unwrap().2, chat.2);
        // Clef without its key is still a decision model: the secours writes.
        s.post_process_api_keys.remove("cloudflare");
        assert!(is_decision(&s, Feature::LearningValidator));
        assert_eq!(chat_target(&s).unwrap().2, chat.2);
        // No secours: the rewrite model does.
        s.features.learning_validator_fallback = FeatureModel::default();
        assert_eq!(chat_target(&s).unwrap().2, "gpt-5-mini");
    }

    #[test]
    fn each_secours_takes_the_kind_of_model_its_feature_needs() {
        let mut s = with_clef(legacy());
        migrate(&mut s);
        let whisper = choice("groq", "whisper-large-v3");
        let llama = choice("groq", "llama");
        assert!(
            set_feature_model_in(&mut s, Feature::TranscriptionFallback, whisper.clone()).is_ok()
        );
        assert!(
            set_feature_model_in(&mut s, Feature::TranscriptionFallback, llama.clone()).is_err()
        );
        assert!(set_feature_model_in(&mut s, Feature::JudgeFallback, whisper).is_err());
        assert!(set_feature_model_in(&mut s, Feature::JudgeFallback, llama).is_ok());
        let clef = choice("cloudflare", "@cf/cloudflare/clef-omni");
        assert!(set_feature_model_in(&mut s, Feature::JudgeFallback, clef).is_err());
        // An older settings file has neither secours: none, as before.
        let old: FeatureModels = serde_json::from_value(serde_json::json!({
            "rewrite": choice("openai", "gpt-5-mini"),
            "rewrite_fallback": FeatureModel::default(),
            "learning_validator": FeatureModel::default(),
            "transcription_api": choice("groq", "whisper-large-v3"),
        }))
        .unwrap();
        assert_eq!(old.transcription_fallback, FeatureModel::default());
        assert_eq!(old.judge_fallback, FeatureModel::default());
    }

    #[test]
    fn a_model_at_quota_is_skipped_for_a_while() {
        note_quota_at("groq-test", "whisper", 1_000);
        assert!(at_quota_at("groq-test", "whisper", 1_000 + 60));
        // Groq's quotas are per model: another model of the provider still answers.
        assert!(!at_quota_at("groq-test", "llama", 1_000 + 60));
        assert!(!at_quota_at("groq-test", "whisper", 1_000 + QUOTA_S + 1));
    }

    #[test]
    fn why_a_secours_was_used_comes_from_the_error() {
        use SecoursReason::*;
        let r = |e: &str| reason_of(e);
        assert_eq!(
            r("API request failed with status 429 Too Many Requests: {}"),
            Quota
        );
        assert_eq!(
            r("API request failed with status 503 Service Unavailable: x"),
            Server
        );
        assert_eq!(r("timed out"), Timeout);
        assert_eq!(r("HTTP request failed: connection reset"), Network);
        assert_eq!(
            r("API request failed with status 400 Bad Request: x"),
            Refused
        );
        // The speech API's own wording.
        assert_eq!(r("HTTP 429 Too Many Requests: slow down"), Quota);
        assert_eq!(r("HTTP 502 Bad Gateway"), Server);
        assert_eq!(r("timed out after 20s"), Timeout);
        assert_eq!(r("request failed: dns error"), Network);
        // Only the status line counts, never a body quoting another status.
        assert_eq!(
            r(r#"API request failed with status 400 Bad Request: {"message":"HTTP 429 seen"}"#),
            Refused
        );
        assert_eq!(r("HTTP 400 Bad Request: status 503 upstream"), Refused);
    }

    #[test]
    fn a_used_secours_shows_when_and_why() {
        let mut s = legacy();
        migrate(&mut s);
        assert_eq!(
            feature_status(&s, Feature::JudgeFallback).secours_used,
            None
        );
        secours_used_at(Feature::JudgeFallback, SecoursReason::Quota, 42);
        assert_eq!(
            feature_status(&s, Feature::JudgeFallback).secours_used,
            Some(SecoursUse {
                at: 42,
                reason: SecoursReason::Quota
            })
        );
        assert_eq!(feature_status(&s, Feature::Rewrite).secours_used, None);
    }

    #[test]
    fn guess_reasoning_knows_the_families() {
        for model in [
            "openai/gpt-oss-120b",
            "o4-mini",
            "gpt-5-mini",
            "deepseek-r1-distill-llama",
            "qwen3-32b",
            "claude-opus-4-6",
        ] {
            assert!(guess_reasoning(model), "{model}");
        }
        for model in ["llama-3.3-70b-versatile", "gpt-4o-mini", "whisper-large-v3"] {
            assert!(!guess_reasoning(model), "{model}");
        }
    }
}
