import React, { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ask, save } from "@tauri-apps/plugin-dialog";
import { listen } from "@tauri-apps/api/event";
import {
  commands,
  type Content,
  type LearningStats,
  type StyleRuleView,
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
  const [rules, setRules] = useState<StyleRuleView[]>([]);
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

/** The categories a rule belongs to, in the order Settings lists them. Code
 * shares its rules with AI chats (plan 5). */
const CATEGORIES: Content[] = [
  "email",
  "work_chat",
  "personal_chat",
  "ai",
  "document",
  "other",
];
const groupOf = (c: Content): Content => (c === "code" ? "ai" : c);

/** Style preferences drawn from corrections, one list per category. */
export const StyleRules: React.FC<Learning> = ({ rules, refresh }) => {
  const { t } = useTranslation();
  const k = (key: string) => `settings.postProcessing.learning.rules.${key}`;
  const groups = CATEGORIES.map((c) => ({
    category: c,
    rules: rules.filter((r) => groupOf(r.category) === c),
  })).filter((g) => g.rules.length > 0);
  // Where the focus goes once a removed rule has left the list.
  const [focusNext, setFocusNext] = useState<number | "clear" | null>(null);
  const clearRef = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (focusNext === null) return;
    const next =
      focusNext === "clear"
        ? clearRef.current
        : document.querySelector<HTMLButtonElement>(
            `[data-remove-rule="${focusNext}"]`,
          );
    next?.focus();
    setFocusNext(null);
  }, [rules]);
  const act = async (
    call: Promise<{ status: "ok" | "error" }>,
    after?: () => void,
  ) => {
    if ((await call).status === "error") {
      notify({ title: t(k("actionError")) });
      return;
    }
    after?.();
    refresh();
  };
  const shown = groups.flatMap((g) => g.rules);
  return (
    <>
      <SettingContainer
        title={t(k("label"))}
        description={t(k("description"))}
        layout="stacked"
        grouped={true}
      >
        {rules.length === 0 ? (
          <p className="text-sm text-mid-gray">{t(k("empty"))}</p>
        ) : (
          <div className="w-full space-y-4">
            <p className="text-xs text-mid-gray">{t(k("help"))}</p>
            {groups.map((g) => (
              <div key={g.category} className="space-y-1.5">
                <h4
                  id={`style-rules-${g.category}`}
                  className="text-xs font-medium text-mid-gray"
                >
                  {t(k(`categories.${g.category}`))}
                </h4>
                <ul
                  aria-labelledby={`style-rules-${g.category}`}
                  className="w-full space-y-2"
                >
                  {g.rules.map((r) => {
                    const i = shown.indexOf(r);
                    const after = shown[i + 1] ?? shown[i - 1];
                    return (
                      <li
                        key={r.id}
                        className="flex items-start justify-between gap-3 text-sm"
                      >
                        <div className="min-w-0">
                          <p className="break-words">{r.rule}</p>
                          <p className="text-xs text-mid-gray">
                            {t(k(`state.${r.state}`))}
                            {/* A rule the user kept may have no dictation. */}
                            {r.supports > 0 &&
                              ` · ${t(k("supports"), { count: r.supports })}`}
                          </p>
                        </div>
                        <div className="flex shrink-0 gap-1.5">
                          {r.state !== "kept" && (
                            <Button
                              variant="secondary"
                              size="sm"
                              aria-label={t(k("keepRule"), { rule: r.rule })}
                              onClick={() => act(commands.keepStyleRule(r.id))}
                            >
                              {t(k("keep"))}
                            </Button>
                          )}
                          <Button
                            variant="secondary"
                            size="sm"
                            data-remove-rule={r.id}
                            aria-label={t(k("removeRule"), { rule: r.rule })}
                            onClick={() =>
                              act(commands.deleteStyleRule(r.id), () =>
                                setFocusNext(after ? after.id : "clear"),
                              )
                            }
                          >
                            {t(k("remove"))}
                          </Button>
                        </div>
                      </li>
                    );
                  })}
                </ul>
              </div>
            ))}
            <Button
              ref={clearRef}
              variant="secondary"
              size="sm"
              onClick={async () => {
                if (await ask(t(k("confirmClear"))))
                  commands.clearStyleRules().then(refresh);
              }}
            >
              {t(k("clear"))}
            </Button>
          </div>
        )}
      </SettingContainer>
    </>
  );
};
