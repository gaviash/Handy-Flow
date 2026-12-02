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
  // The last read of the style rules failed: the list shown may be stale.
  const [rulesFailed, setRulesFailed] = useState(false);
  // Counts the answers shown: "No rule yet." waits for the first.
  const [rulesRead, setRulesRead] = useState(0);
  // The last action's own read of the rules, settled: what a pending focus
  // waits for, and the only read that decides it.
  const [actionSettled, setActionSettled] = useState<{ ok: boolean } | null>(
    null,
  );
  const [stats, setStats] = useState<LearningStats | null>(null);
  // Reads asked, the last action's read, and the newest read shown of each
  // kind (Codex reviews of plan 5).
  const reads = useRef(0);
  const actionRead = useRef(0);
  const shownRead = useRef({ words: 0, rules: 0, stats: 0 });
  /** `action`: an action's own read, which no read asked before it undoes. */
  const refresh = (action = false) => {
    const n = ++reads.current;
    if (action) actionRead.current = n;
    // A read is fresh if asked after the last action and after the read
    // shown: one answered late never undoes an action, one never answered
    // never hides it. Only an answer is shown; a failure carries no list,
    // so it never holds back a newer answer.
    const fresh = (kind: "words" | "rules" | "stats") =>
      n >= actionRead.current && n >= shownRead.current[kind];
    const latest = (kind: "words" | "rules" | "stats") => {
      if (!fresh(kind)) return false;
      shownRead.current[kind] = n;
      return true;
    };
    const rulesDone = (r: StyleRuleView[] | null) => {
      if (action && n === actionRead.current) setActionSettled({ ok: !!r });
      if (r === null) {
        if (fresh("rules")) setRulesFailed(true);
        return;
      }
      if (!latest("rules")) return;
      setRules(r);
      setRulesFailed(false);
      setRulesRead((k) => k + 1);
    };
    return Promise.all([
      // Memory that couldn't be read at start still lists the user's words,
      // but says so.
      Promise.all([
        commands.getLearnedWords(),
        commands.learningMemoryUnreadable(),
      ]).then(
        ([r, unreadable]) => {
          if (!latest("words")) return;
          setRows(r);
          setFailed(unreadable);
        },
        () => fresh("words") && setFailed(true),
      ),
      commands.getStyleRules().then(rulesDone, () => rulesDone(null)),
      commands.getLearningStats().then((s) => latest("stats") && setStats(s)),
    ]);
  };
  useEffect(() => {
    // A word learned, refused or confirmed while the page is open shows up
    // at once: every memory write says "learning-changed", announced or not.
    const unlisten = listen("learning-changed", () => refresh());
    refresh();
    return () => {
      unlisten.then((f) => f());
    };
  }, []);
  return {
    rows,
    failed,
    rules,
    rulesFailed,
    rulesRead,
    actionSettled,
    stats,
    refresh,
  };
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
export const StyleRules: React.FC<Learning> = ({
  rules,
  rulesFailed,
  rulesRead,
  actionSettled,
  refresh,
}) => {
  const { t } = useTranslation();
  const k = (key: string) => `settings.postProcessing.learning.rules.${key}`;
  const groups = CATEGORIES.map((c) => ({
    category: c,
    rules: rules.filter((r) => groupOf(r.category) === c),
  })).filter((g) => g.rules.length > 0);
  // Where the focus goes once the list is read again: a rule's Remove, or
  // the block itself when that rule (or every rule) is gone.
  const [focusNext, setFocusNext] = useState<number | "block" | null>(null);
  const blockRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (focusNext === null || !actionSettled) return;
    // The action's own read decides, whatever other reads did meanwhile:
    // its list moves the focus, its failure gives it up.
    if (actionSettled.ok) {
      const next =
        (focusNext !== "block" &&
          document.querySelector<HTMLButtonElement>(
            `[data-remove-rule="${focusNext}"]`,
          )) ||
        blockRef.current;
      next?.focus();
    }
    setFocusNext(null);
  }, [actionSettled]);
  const act = async (
    call: () => Promise<{ status: "ok" | "error" }>,
    focus: number | "block",
  ) => {
    // A Rust error comes back as a status, anything else as an exception.
    const status = await call()
      .then((r) => r.status)
      .catch(() => "error");
    if (status === "error") {
      notify({ title: t(k("actionError")) });
      return;
    }
    setFocusNext(focus);
    await refresh(true);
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
        <div
          ref={blockRef}
          tabIndex={-1}
          className="w-full space-y-4 outline-none"
        >
          {rulesFailed && (
            <p role="alert" className="text-sm text-error">
              {t(k("readError"))}
            </p>
          )}
          {rules.length === 0 ? (
            // Not read yet is not "none".
            !rulesFailed &&
            rulesRead > 0 && (
              <p className="text-sm text-mid-gray">{t(k("empty"))}</p>
            )
          ) : (
            <>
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
                              {(r.supports > 0 || r.state !== "kept") &&
                                ` · ${t(k("supports"), { count: r.supports })}`}
                            </p>
                          </div>
                          <div className="flex shrink-0 gap-1.5">
                            {r.state !== "kept" && (
                              <Button
                                variant="secondary"
                                size="sm"
                                aria-label={t(k("keepRule"), { rule: r.rule })}
                                onClick={() =>
                                  act(() => commands.keepStyleRule(r.id), r.id)
                                }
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
                                act(
                                  () => commands.deleteStyleRule(r.id),
                                  after ? after.id : "block",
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
                variant="secondary"
                size="sm"
                onClick={async () => {
                  if (await ask(t(k("confirmClear"))))
                    act(() => commands.clearStyleRules(), "block");
                }}
              >
                {t(k("clear"))}
              </Button>
            </>
          )}
        </div>
      </SettingContainer>
    </>
  );
};
