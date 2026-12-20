import { useEffect, useId, useState } from "react";
import { ChevronRight } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  commands,
  type Feature,
  type FeatureModel,
  type FeatureModels,
  type FeatureStatus,
  type Reasoning,
} from "@/bindings";
import { Button } from "@/components/ui/Button";
import { useSettings } from "@/hooks/useSettings";
import { notify } from "@/stores/noticeStore";
import { useSettingsStore } from "@/stores/settingsStore";

const keys = {
  Rewrite: "rewrite",
  RewriteFallback: "rewrite_fallback",
  LearningValidator: "learning_validator",
  TranscriptionApi: "transcription_api",
  ValidatorFallback: "learning_validator_fallback",
  TranscriptionFallback: "transcription_fallback",
  JudgeFallback: "judge_fallback",
} as const satisfies Record<Feature, keyof FeatureModels>;

const emptyChoice: FeatureModel = {
  provider_id: "",
  model: "",
  reasoning: "Off",
};
const reasoningLevels: Reasoning[] = ["Off", "Low", "Medium", "High"];
export const featureSelectClass =
  "w-full min-w-0 rounded-md border border-line-strong bg-wash px-2 py-1.5 text-sm text-text focus-visible:outline-2 focus-visible:outline-logo-primary disabled:opacity-60";

export function useFeatureStatuses() {
  const settings = useSettingsStore((state) => state.settings);
  const saving = useSettingsStore((state) =>
    Object.values(state.isUpdating).some(Boolean),
  );
  const [statuses, setStatuses] = useState<FeatureStatus[]>([]);
  // A secours used or a quota over changes nothing in the settings: read
  // the statuses again now and then.
  const [tick, setTick] = useState(0);
  useEffect(() => {
    const id = setInterval(() => setTick((n) => n + 1), 30_000);
    return () => clearInterval(id);
  }, []);
  useEffect(() => {
    if (!settings || saving) return;
    let current = true;
    void commands.getFeatureStatuses().then(
      (result) => {
        if (current) setStatuses(result);
      },
      () => {
        if (current) setStatuses([]);
      },
    );
    return () => {
      current = false;
    };
  }, [settings, saving, tick]);
  return statuses;
}

/** Without a usable model the validator still decides on the PC (lexicon). */
const LOCAL_FALLBACK = new Set([
  "NotChosen",
  "NoProvider",
  "NoKey",
  "NoModel",
  "NotChatModel",
  "UnsupportedProvider",
]);

const LIVE = new Set<Feature>([
  "Rewrite",
  "RewriteFallback",
  "TranscriptionApi",
  "TranscriptionFallback",
]);

/** The validator's own switches stop the judge too. */
const JUDGE_OFF = new Set(["ValidatorOff", "LearningOff", "ContextOff"]);

/** One line on what a feature uses, or why it doesn't run. */
export function featureStatusText(
  t: (key: string, options?: Record<string, unknown>) => string,
  status: FeatureStatus,
): string {
  const problem = status.problem;
  if (
    problem &&
    status.feature === "LearningValidator" &&
    LOCAL_FALLBACK.has(problem)
  )
    return t("settings.features.validatorLocal");
  const description =
    problem === "NotChosen"
      ? t(`settings.features.empty.${status.feature}`)
      : problem
        ? t(`settings.features.problem.${problem}`)
        : t(`settings.features.${status.automatic ? "automaticUse" : "uses"}`, {
            provider: status.provider_label,
            model: status.model,
          });
  const parts = [description];
  if (!problem && status.model_reasons)
    parts.push(
      t("settings.features.reasoningStatus", {
        level: t(`settings.features.level.${status.reasoning}`),
      }),
    );
  // Only the live features skip a model at quota; the background ones retry.
  if (!problem && status.at_quota && LIVE.has(status.feature))
    parts.push(t("settings.features.atQuota"));
  return parts.join(" · ");
}

function FeatureStatusLine({
  status,
  named = false,
}: {
  status?: FeatureStatus;
  /** Prefix the feature's name, where the line stands alone. */
  named?: boolean;
}) {
  const { t } = useTranslation();
  if (!status) return null;
  const text = featureStatusText(t, status);
  return (
    <p role="status" className="text-sm text-ink-2">
      {named
        ? t("settings.models.featureProblem", {
            name: t(`settings.features.name.${status.feature}`),
            status: text,
          })
        : text}
    </p>
  );
}

export function FeatureSummary({
  feature,
  onShowModels,
  named,
}: {
  feature: Feature;
  onShowModels?: () => void;
  named?: boolean;
}) {
  const { t } = useTranslation();
  const status = useFeatureStatuses().find((item) => item.feature === feature);
  return (
    <div className="row-setting flex flex-wrap items-center justify-between gap-2 px-4 py-3">
      <FeatureStatusLine status={status} named={named} />
      {onShowModels && (
        <Button
          type="button"
          size="sm"
          variant="outline"
          onClick={onShowModels}
        >
          {t("settings.features.changeInModels")}
        </Button>
      )}
    </div>
  );
}

type FeatureChoiceProps = {
  feature: Feature;
  /** Shown as the fieldset's name (the card already names the feature). */
  label: string;
  pending: boolean;
  save: (feature: Feature, choice: FeatureModel) => Promise<void>;
  status?: FeatureStatus;
  appleUnavailable: boolean;
  secours?: boolean;
};

/** Provider, model and reasoning for one feature or one secours. */
function FeatureChoice({
  feature,
  label,
  pending,
  save,
  status,
  appleUnavailable,
  secours = false,
}: FeatureChoiceProps) {
  const { t } = useTranslation();
  const { settings } = useSettings();
  const [draft, setDraft] = useState<string>();
  useEffect(() => setDraft(undefined), [settings]);
  const choice = settings?.features?.[keys[feature]] ?? emptyChoice;
  const providerId = draft ?? choice.provider_id;
  const validator = feature === "LearningValidator";
  const learning =
    validator || feature === "ValidatorFallback" || feature === "JudgeFallback";
  const speech =
    feature === "TranscriptionApi" || feature === "TranscriptionFallback";
  // What each provider serves is decided in Rust (providers.rs).
  // provider_caps follows post_process_providers, index for index.
  const providers = (settings?.post_process_providers ?? []).filter(
    (_, index) => settings?.provider_caps?.[index]?.features.includes(feature),
  );
  // Only the validator takes a decision model (Clef), on Chat Completions:
  // the others write text.
  const clef =
    validator &&
    !!settings?.provider_caps?.find((caps) => caps.id === providerId)
      ?.decision_models;
  const models = (settings?.provider_models?.[providerId] ?? [])
    .filter((model) => model.speech === speech && (clef || !model.decision))
    .sort((a, b) => a.id.localeCompare(b.id));
  const selectedModel = providerId === choice.provider_id ? choice.model : "";
  const selected = models.find((model) => model.id === selectedModel);
  const options = (entries: typeof models) =>
    entries.map((model) => (
      <option key={model.id} value={model.id}>
        {model.reasoning
          ? t("settings.features.reasoningModel", { model: model.id })
          : model.decision
            ? t("settings.features.decisionModel", { model: model.id })
            : model.id}
      </option>
    ));
  const recommended = learning
    ? models.filter((m) => m.reasoning || m.decision)
    : [];
  return (
    <fieldset
      disabled={pending || !settings}
      aria-label={label}
      className="space-y-2"
    >
      <div className="grid gap-2 sm:grid-cols-2">
        <label className="min-w-0 space-y-1 text-sm">
          <span>{t("settings.features.provider")}</span>
          <select
            className={featureSelectClass}
            value={providerId}
            onChange={(event) => {
              const id = event.target.value;
              setDraft(id);
              if (!id) void save(feature, emptyChoice);
            }}
          >
            <option value="">{t(`settings.features.empty.${feature}`)}</option>
            {providers.map((provider) => (
              <option key={provider.id} value={provider.id}>
                {provider.label}
              </option>
            ))}
          </select>
        </label>
        {providerId && (
          <label className="min-w-0 space-y-1 text-sm">
            <span>{t("settings.features.model")}</span>
            <select
              className={featureSelectClass}
              value={selected ? selectedModel : ""}
              onChange={(event) => {
                const model = models.find(
                  (entry) => entry.id === event.target.value,
                );
                if (model)
                  void save(feature, {
                    provider_id: providerId,
                    model: model.id,
                    reasoning: learning && model.reasoning ? "Medium" : "Off",
                  });
              }}
            >
              <option value="" disabled>
                {t(
                  `settings.features.${models.length ? "chooseModel" : "noModels"}`,
                )}
              </option>
              {recommended.length > 0 && (
                <optgroup label={t("settings.features.recommended")}>
                  {options(recommended)}
                </optgroup>
              )}
              {options(
                learning
                  ? models.filter(
                      (model) => !model.reasoning && !model.decision,
                    )
                  : models,
              )}
            </select>
          </label>
        )}
        {selected?.reasoning && (
          <label className="min-w-0 space-y-1 text-sm">
            <span>{t("settings.features.reasoning")}</span>
            <select
              className={featureSelectClass}
              value={choice.reasoning ?? "Off"}
              onChange={(e) => {
                const reasoning = reasoningLevels.find(
                  (level) => level === e.target.value,
                );
                if (reasoning) void save(feature, { ...choice, reasoning });
              }}
            >
              {reasoningLevels.map((level) => (
                <option key={level} value={level}>
                  {t(`settings.features.level.${level}`)}
                </option>
              ))}
            </select>
          </label>
        )}
      </div>
      {appleUnavailable ? (
        <p role="status" className="text-sm text-warning">
          {t("settings.postProcessing.api.appleIntelligence.unavailable")}
        </p>
      ) : (
        // An unset secours already reads "None" or "Local model" above.
        !(secours && status?.problem === "NotChosen") && (
          <FeatureStatusLine status={status} />
        )
      )}
    </fieldset>
  );
}

/** When a secours last answered for its feature, and why. */
function SecoursUsed({ status }: { status?: FeatureStatus }) {
  const { t, i18n } = useTranslation();
  const used = status?.secours_used;
  if (!used) return null;
  const time = new Date(used.at * 1000).toLocaleTimeString(i18n.language, {
    hour: "2-digit",
    minute: "2-digit",
  });
  return (
    <p className="text-xs text-ink-2">
      {t("settings.features.secoursUsed", {
        time,
        reason: t(`settings.features.secoursReason.${used.reason}`),
      })}
    </p>
  );
}

/** The model the style judge writes with: the validator's when it writes
 * text, else the validator's secours, else the rewrite's (features::chat_target). */
function JudgeModel({ statuses }: { statuses: FeatureStatus[] }) {
  const { t } = useTranslation();
  const { settings } = useSettings();
  const of = (feature: Feature) => statuses.find((s) => s.feature === feature);
  const validator = settings?.features?.learning_validator;
  const decision = settings?.provider_models?.[
    validator?.provider_id ?? ""
  ]?.find((model) => model.id === validator?.model)?.decision;
  const secours = of("ValidatorFallback");
  const validatorStatus = of("LearningValidator");
  const off =
    !!validatorStatus?.problem && JUDGE_OFF.has(validatorStatus.problem);
  const [via, status] =
    !decision || off
      ? (["validator", of("LearningValidator")] as const)
      : secours && !secours.problem
        ? (["secours", secours] as const)
        : (["rewrite", of("Rewrite")] as const);
  return (
    <div className="space-y-1">
      {status && (
        <p role="status" className="text-sm text-ink-2">
          {t(`settings.features.judgeVia.${via}`, {
            // The judge keeps retrying a model at quota: no "skipped" note.
            status: featureStatusText(t, { ...status, at_quota: false }),
          })}
        </p>
      )}
      <p className="text-xs text-ink-2">
        {t("settings.features.judgeFollows")}
      </p>
    </div>
  );
}

/** Each feature with its secours, one card each (plan 4, task 8 bis). */
const CARDS: { name: string; main?: Feature; secours: Feature }[] = [
  { name: "Rewrite", main: "Rewrite", secours: "RewriteFallback" },
  {
    name: "TranscriptionApi",
    main: "TranscriptionApi",
    secours: "TranscriptionFallback",
  },
  {
    name: "LearningValidator",
    main: "LearningValidator",
    secours: "ValidatorFallback",
  },
  // The judge writes with the validator's chat model: only its secours is set here.
  { name: "StyleJudge", secours: "JudgeFallback" },
];

function FeatureCard({
  card,
  statuses,
  pending,
  save,
  appleUnavailable,
}: {
  card: (typeof CARDS)[number];
  statuses: FeatureStatus[];
  pending: boolean;
  save: FeatureChoiceProps["save"];
  appleUnavailable: boolean;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const id = useId();
  const of = (feature?: Feature) =>
    statuses.find((status) => status.feature === feature);
  const secours = of(card.secours);
  const name = t(`settings.features.name.${card.name}`);
  const secoursName = t(`settings.features.name.${card.secours}`);
  return (
    <section
      aria-labelledby={`${id}-title`}
      className="space-y-3 rounded-[14px] border border-line bg-raised p-4"
    >
      <h3 id={`${id}-title`} className="text-sm font-semibold">
        {name}
      </h3>
      {card.main ? (
        <FeatureChoice
          feature={card.main}
          label={name}
          pending={pending}
          save={save}
          status={of(card.main)}
          appleUnavailable={card.main === "Rewrite" && appleUnavailable}
        />
      ) : (
        <JudgeModel statuses={statuses} />
      )}
      {card.main && t(`settings.features.help.${card.main}`, "") && (
        <p className="text-xs text-ink-2">
          {t(`settings.features.help.${card.main}`)}
        </p>
      )}
      <div className="border-t border-line pt-3">
        <button
          type="button"
          aria-expanded={open}
          aria-controls={`${id}-secours`}
          onClick={() => setOpen((value) => !value)}
          className="flex w-full min-w-0 cursor-pointer items-center gap-2 rounded-md text-start text-sm text-ink-2 hover:text-text focus-visible:outline-2 focus-visible:outline-logo-primary"
        >
          <ChevronRight
            aria-hidden="true"
            size={16}
            className={`shrink-0 transition-transform duration-200 ease-[var(--ease-glide)] motion-reduce:transition-none ${open ? "rotate-90" : ""}`}
          />
          <span className="min-w-0">
            {t("settings.features.secoursLine", {
              status: secours ? featureStatusText(t, secours) : "…",
            })}
          </span>
        </button>
        <SecoursUsed status={secours} />
        {open && (
          <div id={`${id}-secours`} className="pt-3">
            <FeatureChoice
              feature={card.secours}
              label={secoursName}
              pending={pending}
              save={save}
              status={secours}
              appleUnavailable={false}
              secours
            />
            <p className="pt-2 text-xs text-ink-2">
              {t(`settings.features.help.${card.secours}`)}
            </p>
          </div>
        )}
      </div>
    </section>
  );
}

export function FeatureModelsCard() {
  const { t } = useTranslation();
  const { settings, refreshSettings } = useSettings();
  const statuses = useFeatureStatuses();
  const [pending, setPending] = useState(false);
  const [appleUnavailable, setAppleUnavailable] = useState(false);
  const appleSelected =
    settings?.features?.rewrite.provider_id === "apple_intelligence";
  useEffect(() => {
    if (!appleSelected) return;
    let current = true;
    void commands.checkAppleIntelligenceAvailable().then(
      (available) => {
        if (current) setAppleUnavailable(!available);
      },
      () => {
        if (current) setAppleUnavailable(true);
      },
    );
    return () => {
      current = false;
    };
  }, [appleSelected]);
  const save = async (feature: Feature, choice: FeatureModel) => {
    setPending(true);
    try {
      const result = await commands.setFeatureModel(feature, choice);
      if (result.status === "error") throw new Error(result.error);
      await refreshSettings();
    } catch {
      notify({ level: "error", title: t("settings.features.saveError") });
    } finally {
      setPending(false);
    }
  };

  return (
    <div className="space-y-2">
      <h2 className="px-4 text-xs font-medium tracking-[.06em] text-ink-3 uppercase">
        {t("settings.features.title")}
      </h2>
      <div className="space-y-3">
        {CARDS.map((card) => (
          <FeatureCard
            key={card.name}
            card={card}
            statuses={statuses}
            pending={pending}
            save={save}
            appleUnavailable={appleSelected && appleUnavailable}
          />
        ))}
      </div>
    </div>
  );
}
