import React, { useState } from "react";
import { useTranslation } from "react-i18next";
import { commands } from "@/bindings";
import { notify } from "@/stores/noticeStore";
import { isComposingKeyEvent } from "@/lib/utils/keyboard";
import { Button } from "../../ui/Button";
import { Input } from "../../ui/Input";

const c = (key: string) => `settings.history.correct.${key}`;
/** What `correct_from_history` may answer besides success. */
const KNOWN_ERRORS = new Set([
  "private",
  "nothing_to_learn",
  "learning_off",
  "missing",
]);

/** N9: correct one word of a past dictation; it is learned like a
 * correction made in the field. `selected` prefills the word to fix. */
export const CorrectWord: React.FC<{
  entryId: number;
  selected: string;
  /** The transcript is shown, not the rewrite: the word is fixed there. */
  original: boolean;
  onDone: () => void;
}> = ({ entryId, selected, original, onDone }) => {
  const { t } = useTranslation();
  const [heard, setHeard] = useState(selected.trim());
  const [term, setTerm] = useState("");
  const [busy, setBusy] = useState(false);
  const canSend =
    heard.trim().length > 0 && term.trim().length > 0 && heard !== term;

  const send = async () => {
    if (!canSend || busy) return;
    setBusy(true);
    const result = await commands.correctFromHistory(
      entryId,
      heard,
      term,
      original,
    );
    setBusy(false);
    if (result.status === "error") {
      const why = KNOWN_ERRORS.has(result.error) ? result.error : "failed";
      notify({ title: t(c(`errors.${why}`)) });
      return;
    }
    notify({ title: t(c("sent"), { term: term.trim() }) });
    onDone();
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (isComposingKeyEvent(e.nativeEvent)) return;
    if (e.key === "Enter") {
      e.preventDefault();
      void send();
    }
  };

  return (
    // Escape closes the form from any of its controls.
    <div
      className="flex flex-wrap items-center gap-2"
      onKeyDown={(e) => e.key === "Escape" && onDone()}
    >
      <Input
        type="text"
        className="max-w-40"
        value={heard}
        onChange={(e) => setHeard(e.target.value)}
        onKeyDown={onKeyDown}
        placeholder={t(c("heard"))}
        aria-label={t(c("heard"))}
        variant="compact"
        disabled={busy}
        autoFocus={heard.length === 0}
      />
      <Input
        type="text"
        className="max-w-40"
        value={term}
        onChange={(e) => setTerm(e.target.value)}
        onKeyDown={onKeyDown}
        placeholder={t(c("term"))}
        aria-label={t(c("term"))}
        variant="compact"
        disabled={busy}
        autoFocus={heard.length > 0}
      />
      <Button
        variant="primary"
        size="sm"
        disabled={!canSend || busy}
        onClick={() => void send()}
      >
        {t(c("send"))}
      </Button>
      <Button variant="secondary" size="sm" onClick={onDone} disabled={busy}>
        {t(c("cancel"))}
      </Button>
    </div>
  );
};
