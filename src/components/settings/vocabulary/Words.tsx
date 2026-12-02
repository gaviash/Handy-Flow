import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { ask, open, save } from "@tauri-apps/plugin-dialog";
import { commands, type WordKind, type WordRow } from "@/bindings";
import { notify } from "@/stores/noticeStore";
import { useSettings } from "@/hooks/useSettings";
import { isComposingKeyEvent } from "@/lib/utils/keyboard";
import { Input } from "../../ui/Input";
import { Button } from "../../ui/Button";
import { Segmented } from "../../ui/Segmented";
import { SettingContainer } from "../../ui/SettingContainer";
import { EmptyMascot } from "../../shared/Mascot";
import { Spinner } from "../../ui/Spinner";
import type { LearningStats } from "@/bindings";

const k = (key: string) => `settings.advanced.customWords.${key}`;
const w_ = (key: string) => `settings.postProcessing.learning.words.${key}`;

const now = () => Date.now() / 1000;
/** Learned or used in the last day: it glows once on arrival. */
const isFresh = (lastSeen: number) => now() - lastSeen < 86_400;
/** A pending word: full ink until its last week, then fading down to 45%. */
const inkLeft = (expiresAt: number | null) => {
  if (expiresAt === null) return 1;
  const daysLeft = (expiresAt - now()) / 86_400;
  return daysLeft >= 7 ? 1 : 0.45 + (0.55 * Math.max(daysLeft, 0)) / 7;
};

const normalize = (word: string) =>
  word.replace(/[<>]/g, "").replace(/\s+/g, " ").trim();
/** "Quen, Coen" → ["Quen", "Coen"]. */
const splitForms = (text: string) =>
  text.split(",").map(normalize).filter(Boolean);

/** A word's state after its spelling. */
const Note: React.FC<{ label: string }> = ({ label }) => (
  <span className="text-xs text-mid-gray"> ({label})</span>
);

/** One list of every word (W8): the user's own and the learned ones, each
 * with its state; add a word, its heard forms or a formula; import, export. */
export const Words: React.FC<{
  /** `null` until the first read. */
  rows: WordRow[] | null;
  /** The last read failed. */
  failed: boolean;
  stats: LearningStats | null;
  /** `true` after an action: no read asked before it undoes it. */
  refresh: (action?: boolean) => Promise<unknown>;
}> = ({ rows: read, failed, stats, refresh }) => {
  const { t, i18n } = useTranslation();
  const { refreshSettings } = useSettings();
  const [kind, setKind] = useState<WordKind>("term");
  const [term, setTerm] = useState("");
  const [heard, setHeard] = useState("");
  const [busy, setBusy] = useState(false);
  // The loading text comes in after its live region is mounted.
  const [speaking, setSpeaking] = useState(false);
  useEffect(() => {
    const frame = requestAnimationFrame(() => setSpeaking(true));
    return () => cancelAnimationFrame(frame);
  }, []);
  const rows = read ?? [];
  const word = normalize(term);
  const forms = splitForms(heard);
  const spoken = kind === "spoken";
  const canAdd =
    word.length > 0 && word.length <= 50 && (!spoken || forms.length > 0);
  // The user's own words first, then the learned ones.
  const sorted = [
    ...rows.filter((r) => r.word.source === "manual"),
    ...rows.filter((r) => r.word.source !== "manual"),
  ];
  const learned =
    rows.length - rows.filter((r) => r.word.source === "manual").length;

  const reload = () => Promise.all([refresh(true), refreshSettings()]);

  const add = async () => {
    if (!canAdd || busy) return;
    const known = rows.find(
      (r) =>
        r.word.source === "manual" &&
        r.word.term.toLowerCase() === word.toLowerCase(),
    );
    if (known && forms.length === 0) {
      notify({ title: t(k("duplicate"), { word }) });
      return;
    }
    setBusy(true);
    const result = await commands.addUserWord(word, forms, kind);
    setBusy(false);
    if (result.status === "error") {
      const e = result.error;
      notify({
        title: t(k(`errors.${e.kind}`), {
          word: e.kind === "contradicts" ? e.word : word,
        }),
      });
      return;
    }
    if (result.data.length > 0)
      notify({
        title: t(k("commonWarning"), { forms: result.data.join(", ") }),
      });
    setTerm("");
    setHeard("");
    await reload();
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (isComposingKeyEvent(e.nativeEvent)) return;
    if (e.key === "Enter") {
      e.preventDefault();
      void add();
    }
  };

  const importList = async () => {
    const path = await open({
      multiple: false,
      filters: [{ name: "Text", extensions: ["txt"] }],
    });
    if (typeof path !== "string") return;
    const result = await commands.importWordList(path);
    if (result.status === "error") {
      const saved = result.error !== "not_saved";
      notify({ title: t(k(saved ? "importError" : "importNotSaved")) });
      return;
    }
    notify({ title: t(k("imported"), { ...result.data }) });
    await reload();
  };

  const exportList = async () => {
    const path = await save({ defaultPath: "handy-words.txt" });
    if (!path) return;
    const result = await commands.exportWordList(path);
    if (result.status === "error") notify({ title: t(k("exportError")) });
  };

  const exportAll = async () => {
    const path = await save({ defaultPath: "handy-learned-words.json" });
    if (!path) return;
    const result = await commands
      .exportLearnedWords(path)
      .catch(() => ({ status: "error" as const }));
    if (result.status === "error") notify({ title: t(w_("exportError")) });
  };

  const forgetLearned = async () => {
    if (await ask(t(w_("confirmClear"))))
      await commands.clearLearnedWords().then(() => refresh(true));
  };

  const remove = (term: string) =>
    void commands.deleteLearnedWord(term).then(reload);

  return (
    <>
      <SettingContainer
        title={t(k("addTitle"))}
        description={t(k("description"))}
        descriptionMode="inline"
        grouped
        layout="stacked"
      >
        <div className="w-full space-y-2">
          <Segmented
            ariaLabel={t(k("kindLabel"))}
            value={kind}
            onChange={setKind}
            options={[
              { value: "term", label: t(k("kindWord")) },
              { value: "spoken", label: t(k("kindSpoken")) },
            ]}
          />
          <div className="flex flex-wrap items-center gap-2">
            <Input
              type="text"
              className="max-w-40"
              value={term}
              onChange={(e) => setTerm(e.target.value)}
              onKeyDown={onKeyDown}
              placeholder={t(k(spoken ? "writtenPlaceholder" : "placeholder"))}
              aria-label={t(k(spoken ? "writtenPlaceholder" : "placeholder"))}
              variant="compact"
              disabled={busy}
            />
            <Input
              type="text"
              className="min-w-48 max-w-72 flex-1"
              value={heard}
              onChange={(e) => setHeard(e.target.value)}
              onKeyDown={onKeyDown}
              placeholder={t(
                k(spoken ? "saidPlaceholder" : "heardPlaceholder"),
              )}
              aria-label={t(k(spoken ? "saidPlaceholder" : "heardPlaceholder"))}
              variant="compact"
              disabled={busy}
            />
            <Button
              onClick={() => void add()}
              disabled={!canAdd || busy}
              variant="primary"
              size="md"
            >
              {t(k("add"))}
            </Button>
          </div>
        </div>
      </SettingContainer>
      <div className="px-4 py-3 space-y-2">
        {stats && (
          <p className="text-xs text-mid-gray">
            {t("settings.postProcessing.learning.stats", { ...stats })}
          </p>
        )}
        {failed && (
          <p role="alert" className="text-sm text-error">
            {t(w_("readError"))}
          </p>
        )}
        {/* Mounted empty first, so a screen reader hears what comes in. */}
        <p
          role="status"
          data-words-status
          className="flex items-center gap-2 text-sm text-mid-gray empty:sr-only"
        >
          {read === null && !failed && speaking && (
            <>
              <Spinner />
              {t(w_("loading"))}
            </>
          )}
        </p>
        {read === null ? null : sorted.length === 0 ? (
          failed ? null : (
            <div className="py-2 text-center">
              <EmptyMascot page="learned-words" size={36} />
              <p className="text-sm text-mid-gray">{t(w_("emptyAll"))}</p>
            </div>
          )
        ) : (
          <ul className="space-y-1">
            {sorted.map(({ word: w, expires_at }) => (
              <li
                key={w.term}
                className="flex items-center justify-between gap-2 text-sm"
                title={
                  expires_at === null
                    ? undefined
                    : t(w_("expires"), {
                        date: new Date(expires_at * 1000).toLocaleDateString(
                          i18n.language,
                          { day: "numeric", month: "long" },
                        ),
                      })
                }
              >
                <span
                  className="min-w-0 break-words"
                  style={{ opacity: inkLeft(expires_at) }}
                >
                  <span
                    className={`font-semibold inline-block ${
                      isFresh(w.last_seen) ? "animate-learned" : ""
                    }`}
                  >
                    {w.term}
                  </span>
                  {w.source === "manual" && <Note label={t(w_("mine"))} />}
                  {(w.source ?? "user_edits") === "user_edits" && w.active && (
                    <Note label={t(w_("learned"))} />
                  )}
                  {!w.active && (
                    <Note
                      label={t("settings.postProcessing.learning.pending")}
                    />
                  )}
                  {w.trial && <Note label={t(w_("onTrial"))} />}
                  {w.source === "app_context" && (
                    <Note label={t(w_("fromContext"))} />
                  )}
                  {w.heard.length > 0 && (
                    <span className="text-mid-gray">
                      {" "}
                      {t(w_(w.kind === "spoken" ? "said" : "heard"), {
                        heard: w.heard.join(", "),
                      })}
                    </span>
                  )}
                </span>
                <div className="flex shrink-0 gap-1">
                  {w.trial && (
                    <Button
                      variant="secondary"
                      size="sm"
                      onClick={() =>
                        void commands
                          .confirmWord(w.term)
                          .then(() => refresh(true))
                      }
                    >
                      {t(w_("confirm"))}
                    </Button>
                  )}
                  <Button
                    variant="secondary"
                    size="sm"
                    aria-label={t(w_("deleteWord"), { word: w.term })}
                    onClick={() => remove(w.term)}
                  >
                    {t(w_("delete"))}
                  </Button>
                </div>
              </li>
            ))}
          </ul>
        )}
        <div className="flex flex-wrap gap-2">
          <Button variant="secondary" size="sm" onClick={() => void refresh()}>
            {t("settings.postProcessing.context.last.refresh")}
          </Button>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => void importList()}
          >
            {t(k("import"))}
          </Button>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => void exportList()}
          >
            {t(k("export"))}
          </Button>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => void exportAll()}
          >
            {t(w_("exportAll"))}
          </Button>
          <Button
            variant="secondary"
            size="sm"
            disabled={learned === 0}
            onClick={() => void forgetLearned()}
          >
            {t(w_("clearLearned"))}
          </Button>
        </div>
      </div>
    </>
  );
};
