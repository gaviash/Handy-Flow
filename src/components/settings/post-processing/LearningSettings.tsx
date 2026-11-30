import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { ask, save } from "@tauri-apps/plugin-dialog";
import { listen } from "@tauri-apps/api/event";
import {
  commands,
  type LearningStats,
  type StyleRule,
  type WordRow,
} from "@/bindings";
import { ToggleSwitch } from "../../ui/ToggleSwitch";
import { SettingContainer } from "../../ui/SettingContainer";
import { Button } from "../../ui/Button";
import { useSettings } from "../../../hooks/useSettings";
import { notify } from "@/stores/noticeStore";
import { EmptyMascot } from "../../shared/Mascot";

/** What Handy Flow learned: words, style rules and the last 30 days' counts. */
export function useLearning() {
  // `null` until the first read; `failed` when the last read failed.
  const [rows, setRows] = useState<WordRow[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [rules, setRules] = useState<StyleRule[]>([]);
  const [stats, setStats] = useState<LearningStats | null>(null);
  const refresh = () =>
    Promise.all([
      // Memory that couldn't be read at start still lists the user's words,
      // but says so.
      Promise.all([
        commands.getLearnedWords(),
        commands.learningMemoryUnreadable(),
      ])
        .then(([r, unreadable]) => {
          setRows(r);
          setFailed(unreadable);
        })
        .catch(() => setFailed(true)),
      commands.getStyleRules().then(setRules),
      commands.getLearningStats().then(setStats),
    ]);
  useEffect(() => {
    // A word learned, refused or confirmed while the page is open shows up
    // at once: every memory write says "learning-changed", announced or not.
    const unlisten = listen("learning-changed", () => refresh());
    refresh();
    return () => {
      unlisten.then((f) => f());
    };
  }, []);
  return { rows, failed, rules, stats, refresh };
}

type Learning = ReturnType<typeof useLearning>;

/** A style rule's state after its text: pending. */
const Note: React.FC<{ label: string }> = ({ label }) => (
  <span className="text-xs text-mid-gray"> ({label})</span>
);

/** Handy Adaptive (F121): whether corrections go to the learning validator. */
export const ValidatorToggle: React.FC = () => {
  const { t } = useTranslation();
  const { getSetting, updateSetting, isUpdating } = useSettings();
  return (
    <ToggleSwitch
      checked={getSetting("learning_judge_enabled") ?? true}
      onChange={(v) => updateSetting("learning_judge_enabled", v)}
      isUpdating={isUpdating("learning_judge_enabled")}
      label={t("settings.postProcessing.learning.judge.label")}
      description={`${t("settings.postProcessing.learning.judge.description")} ${t("settings.postProcessing.learning.judge.offNote")}`}
      descriptionMode="inline"
      grouped={true}
    />
  );
};

/** Style preferences drawn from corrections. */
export const StyleRules: React.FC<Learning> = ({ rules, refresh }) => {
  const { t } = useTranslation();
  return (
    <>
      <SettingContainer
        title={t("settings.postProcessing.learning.rules.label")}
        description={t("settings.postProcessing.learning.rules.description")}
        layout="stacked"
        grouped={true}
      >
        {rules.length === 0 ? (
          <p className="text-sm text-mid-gray">
            {t("settings.postProcessing.learning.rules.empty")}
          </p>
        ) : (
          <div className="w-full space-y-2">
            <ul className="w-full space-y-1">
              {rules.map((r) => (
                <li
                  key={r.rule}
                  className="flex items-center justify-between gap-2 text-sm"
                >
                  <span>
                    {r.rule}
                    {!r.active && (
                      <Note
                        label={t("settings.postProcessing.learning.pending")}
                      />
                    )}
                  </span>
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() =>
                      commands.deleteStyleRule(r.rule).then(refresh)
                    }
                  >
                    {t("settings.postProcessing.learning.words.delete")}
                  </Button>
                </li>
              ))}
            </ul>
            <Button
              variant="secondary"
              size="sm"
              onClick={async () => {
                if (
                  await ask(
                    t("settings.postProcessing.learning.rules.confirmClear"),
                  )
                )
                  commands.clearStyleRules().then(refresh);
              }}
            >
              {t("settings.postProcessing.learning.rules.clear")}
            </Button>
          </div>
        )}
      </SettingContainer>
    </>
  );
};
