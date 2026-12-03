import React, { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  commands,
  type Content,
  type PrefError,
  type StylePreference,
} from "@/bindings";
import { SettingContainer } from "../../ui/SettingContainer";
import { Button } from "../../ui/Button";
import { Input } from "../../ui/Input";
import { Select } from "../../ui/Select";
import { useSettings } from "../../../hooks/useSettings";
import { keepStylePreferences, useSettingsStore } from "@/stores/settingsStore";
import { notify } from "@/stores/noticeStore";
import { isComposingKeyEvent } from "@/lib/utils/keyboard";

/** A preference's scope: every app ("all") or one category of plan 5. */
const SCOPES = [
  "all",
  "email",
  "work_chat",
  "personal_chat",
  "ai",
  "document",
  "other",
] as const;
type Scope = (typeof SCOPES)[number];
const toScope = (s: Content | null): Scope =>
  s === null ? "all" : s === "code" ? "ai" : s;
const fromScope = (s: Scope): Content | null => (s === "all" ? null : s);

/** Shown when the list is empty; a click puts one in the field. */
const SUGGESTIONS = ["lead", "short", "noFiller", "noDash", "bullets"];
const PREF_CHARS = 200;
const ADD_ID = "style-pref-new";
const EDIT_ID = "style-pref-edit";
/** Trimmed as Rust trims it (JavaScript keeps U+0085). */
const trimmed = (s: string) => s.replace(/^[\s\u0085]+|[\s\u0085]+$/g, "");

/** Plan 6: how the user wants Handy Flow to write, in their own words. */
export const StylePreferences: React.FC = () => {
  const { t } = useTranslation();
  const k = (key: string) => `settings.postProcessing.learning.prefs.${key}`;
  const { getSetting } = useSettings();
  const prefs: StylePreference[] = getSetting("style_preferences") ?? [];
  const [text, setText] = useState("");
  const [scope, setScope] = useState<Scope>("all");
  // The row being edited, and its draft.
  const [editing, setEditing] = useState<number | null>(null);
  const [draft, setDraft] = useState("");
  const [draftScope, setDraftScope] = useState<Scope>("all");
  // The refused preference's index and why; "new" for the add field.
  const [error, setError] = useState<{
    at: number | "new";
    why: PrefError;
  } | null>(null);
  // In the store: a save still running when the page is opened again
  // blocks it too (a second write would drop the first).
  const busy = useSettingsStore((s) => s.isUpdating.style_preferences ?? false);
  const setBusy = (b: boolean) =>
    useSettingsStore.getState().setUpdating("style_preferences", b);
  const listRef = useRef<HTMLUListElement>(null);
  // After React has drawn the new list and re-enabled the fields.
  const later = (f: () => void) => requestAnimationFrame(f);
  const focusAdd = () => later(() => document.getElementById(ADD_ID)?.focus());

  /** Saves the whole list; `at` is where a refusal is shown. */
  const save = async (
    list: StylePreference[],
    at: number | "new",
  ): Promise<boolean> => {
    setBusy(true);
    const result = await commands
      .changeStylePreferences(list)
      .catch(() => ({ status: "error" as const, error: null }));
    if (result.status === "error") {
      setBusy(false);
      const why = result.error?.error ?? "not_saved";
      if (why === "not_saved") notify({ title: t(k("errors.not_saved")) });
      else setError({ at, why });
      // Back to where the user was: the disabled field lost the focus.
      if (at === "new") focusAdd();
      else if (editing === at)
        later(() => document.getElementById(EDIT_ID)?.focus());
      else focusRow(at, "remove");
      return false;
    }
    // The list as Rust saved it, before the next write can start.
    keepStylePreferences(result.data);
    setBusy(false);
    setError(null);
    return true;
  };

  const focusRow = (i: number, what: "edit" | "remove") =>
    later(() =>
      (
        listRef.current?.querySelector<HTMLButtonElement>(
          `[data-pref="${i}"][data-action="${what}"]`,
        ) ?? document.getElementById(ADD_ID)
      )?.focus(),
    );

  const add = async () => {
    if (!trimmed(text) || busy) return;
    const list = [...prefs, { text, scope: fromScope(scope) }];
    if (await save(list, "new")) {
      setText("");
      focusAdd();
    }
  };

  const saveEdit = async (i: number) => {
    if (busy) return;
    const list = prefs.map((p, j) =>
      j === i ? { text: draft, scope: fromScope(draftScope) } : p,
    );
    if (await save(list, i)) {
      setEditing(null);
      focusRow(i, "edit");
    }
  };

  const remove = async (i: number) => {
    if (busy) return;
    if (
      await save(
        prefs.filter((_, j) => j !== i),
        i,
      )
    ) {
      // The next row's Remove, the previous one's, or the field.
      focusRow(Math.min(i, prefs.length - 2), "remove");
    }
  };

  const onEnter = (go: () => void) => (e: React.KeyboardEvent) => {
    if (isComposingKeyEvent(e.nativeEvent)) return;
    if (e.key === "Enter") {
      e.preventDefault();
      go();
    }
  };

  const scopeLabel = (s: Scope) =>
    s === "all"
      ? t(k("everywhere"))
      : t(`settings.postProcessing.learning.rules.categories.${s}`);
  const scopeOptions = SCOPES.map((s) => ({ value: s, label: scopeLabel(s) }));
  const errorText = (at: number | "new") =>
    error?.at === at ? t(k(`errors.${error.why}`)) : null;
  /** `n / 200`, in the error colour past the limit. */
  const counter = (s: string) => {
    const n = [...trimmed(s)].length;
    return (
      <span
        className={`text-xs tabular-nums ${n > PREF_CHARS ? "text-error" : "text-mid-gray"}`}
      >
        {n} / {PREF_CHARS}
      </span>
    );
  };

  return (
    <SettingContainer
      title={t(k("label"))}
      description={t(k("description"))}
      layout="stacked"
      grouped={true}
    >
      <div className="w-full space-y-3">
        {prefs.length === 0 ? (
          <div className="space-y-1.5">
            <p className="text-sm text-mid-gray">{t(k("empty"))}</p>
            <ul className="flex flex-wrap gap-1.5" aria-label={t(k("ideas"))}>
              {SUGGESTIONS.map((s) => (
                <li key={s}>
                  <Button
                    variant="secondary"
                    size="sm"
                    disabled={busy}
                    onClick={() => {
                      setText(t(k(`suggestions.${s}`)));
                      focusAdd();
                    }}
                  >
                    {t(k(`suggestions.${s}`))}
                  </Button>
                </li>
              ))}
            </ul>
          </div>
        ) : (
          <ul ref={listRef} className="w-full space-y-2">
            {prefs.map((p, i) => (
              <li
                key={`${i}-${p.text}`}
                className="flex items-start justify-between gap-3 text-sm"
              >
                {editing === i ? (
                  <div className="min-w-0 flex-1 space-y-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <Select
                        className="w-44"
                        isClearable={false}
                        value={draftScope}
                        options={scopeOptions}
                        ariaLabel={t(k("scopeLabel"))}
                        onChange={(v) => v && setDraftScope(v as Scope)}
                        disabled={busy}
                      />
                      <Input
                        id={EDIT_ID}
                        type="text"
                        className="min-w-48 flex-1"
                        value={draft}
                        onChange={(e) => setDraft(e.target.value)}
                        onKeyDown={onEnter(() => void saveEdit(i))}
                        aria-label={t(k("editLabel"))}
                        aria-invalid={error?.at === i}
                        aria-describedby={`pref-error-${i}`}
                        variant="compact"
                        autoFocus
                        disabled={busy}
                      />
                      {counter(draft)}
                    </div>
                    <p
                      id={`pref-error-${i}`}
                      role="alert"
                      className="text-xs text-error empty:hidden"
                    >
                      {errorText(i)}
                    </p>
                  </div>
                ) : (
                  <div className="min-w-0">
                    <p className="break-words">{p.text}</p>
                    <p className="text-xs text-mid-gray">
                      {scopeLabel(toScope(p.scope))}
                    </p>
                  </div>
                )}
                <div className="flex shrink-0 gap-1.5">
                  {editing === i ? (
                    <>
                      <Button
                        variant="primary"
                        size="sm"
                        onClick={() => void saveEdit(i)}
                        disabled={busy}
                      >
                        {t(k("save"))}
                      </Button>
                      <Button
                        variant="secondary"
                        size="sm"
                        disabled={busy}
                        onClick={() => {
                          setEditing(null);
                          setError(null);
                          focusRow(i, "edit");
                        }}
                      >
                        {t(k("cancel"))}
                      </Button>
                    </>
                  ) : (
                    <>
                      <Button
                        variant="secondary"
                        size="sm"
                        data-pref={i}
                        data-action="edit"
                        aria-label={t(k("editPref"), { pref: p.text })}
                        // One edit at a time: it is saved by its index.
                        disabled={busy || editing !== null}
                        onClick={() => {
                          setEditing(i);
                          setDraft(p.text);
                          setDraftScope(toScope(p.scope));
                          setError(null);
                        }}
                      >
                        {t(k("edit"))}
                      </Button>
                      <Button
                        variant="secondary"
                        size="sm"
                        data-pref={i}
                        data-action="remove"
                        aria-label={t(k("removePref"), { pref: p.text })}
                        onClick={() => void remove(i)}
                        disabled={busy || editing !== null}
                      >
                        {t(k("remove"))}
                      </Button>
                    </>
                  )}
                </div>
              </li>
            ))}
          </ul>
        )}
        <div className="space-y-1">
          <div className="flex flex-wrap items-center gap-2">
            <Select
              className="w-44"
              isClearable={false}
              value={scope}
              options={scopeOptions}
              ariaLabel={t(k("scopeLabel"))}
              onChange={(v) => v && setScope(v as Scope)}
            />
            <Input
              id={ADD_ID}
              type="text"
              className="min-w-48 flex-1"
              value={text}
              onChange={(e) => setText(e.target.value)}
              onKeyDown={onEnter(() => void add())}
              placeholder={t(k("placeholder"))}
              aria-label={t(k("placeholder"))}
              aria-invalid={error?.at === "new"}
              aria-describedby="pref-error-new"
              disabled={busy}
            />
            {counter(text)}
            <Button
              onClick={() => void add()}
              disabled={!trimmed(text) || busy}
              variant="primary"
              size="md"
            >
              {t(k("add"))}
            </Button>
          </div>
          <p
            id="pref-error-new"
            role="alert"
            className="text-xs text-error empty:hidden"
          >
            {errorText("new")}
          </p>
          <p className="text-xs text-mid-gray">{t(k("budget"))}</p>
        </div>
      </div>
    </SettingContainer>
  );
};
