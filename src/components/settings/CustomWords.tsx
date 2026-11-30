import React, { useState } from "react";
import { useTranslation } from "react-i18next";
import { open, save } from "@tauri-apps/plugin-dialog";
import { commands, type WordKind, type WordRow } from "@/bindings";
import { notify } from "@/stores/noticeStore";
import { useSettings } from "../../hooks/useSettings";
import { isComposingKeyEvent } from "../../lib/utils/keyboard";
import { Input } from "../ui/Input";
import { Button } from "../ui/Button";
import { Segmented } from "../ui/Segmented";
import { SettingContainer } from "../ui/SettingContainer";

interface CustomWordsProps {
  /** The user's own words, with the forms they are heard as. */
  mine: WordRow[];
  refresh: () => Promise<unknown>;
  descriptionMode?: "inline" | "tooltip";
  grouped?: boolean;
}

const k = (key: string) => `settings.advanced.customWords.${key}`;

const normalizeCustomWord = (word: string) =>
  word.replace(/[<>]/g, "").replace(/\s+/g, " ").trim();

/** "Quen, Coen" → ["Quen", "Coen"]. */
const splitForms = (text: string) =>
  text.split(",").map(normalizeCustomWord).filter(Boolean);

/** The user's words (W8): a spelling with the forms it is heard as, or a
 * formula said one way and written another (rule 12); import and export. */
export const CustomWords: React.FC<CustomWordsProps> = React.memo(
  ({ mine, refresh, descriptionMode = "tooltip", grouped = false }) => {
    const { t } = useTranslation();
    const { refreshSettings } = useSettings();
    const [kind, setKind] = useState<WordKind>("term");
    const [term, setTerm] = useState("");
    const [heard, setHeard] = useState("");
    const [busy, setBusy] = useState(false);
    const word = normalizeCustomWord(term);
    const forms = splitForms(heard);
    const spoken = kind === "spoken";
    const canAdd =
      word.length > 0 && word.length <= 50 && (!spoken || forms.length > 0);

    const reload = () => Promise.all([refresh(), refreshSettings()]);

    const handleAdd = async () => {
      if (!canAdd || busy) return;
      const known = mine.find(
        (r) => r.word.term.toLowerCase() === word.toLowerCase(),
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

    const handleKeyDown = (e: React.KeyboardEvent) => {
      if (isComposingKeyEvent(e.nativeEvent)) return;
      if (e.key === "Enter") {
        e.preventDefault();
        void handleAdd();
      }
    };

    const handleImport = async () => {
      const path = await open({
        multiple: false,
        filters: [{ name: "Text", extensions: ["txt"] }],
      });
      if (typeof path !== "string") return;
      const result = await commands.importWordList(path);
      if (result.status === "error") {
        notify({ title: t(k("importError")) });
        return;
      }
      notify({ title: t(k("imported"), { ...result.data }) });
      await reload();
    };

    const handleExport = async () => {
      const path = await save({ defaultPath: "handy-words.txt" });
      if (!path) return;
      const result = await commands.exportWordList(path);
      if (result.status === "error") notify({ title: t(k("exportError")) });
    };

    return (
      <>
        <SettingContainer
          title={t(k("title"))}
          description={t(k("description"))}
          descriptionMode={descriptionMode}
          grouped={grouped}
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
                onKeyDown={handleKeyDown}
                placeholder={t(
                  k(spoken ? "writtenPlaceholder" : "placeholder"),
                )}
                aria-label={t(k(spoken ? "writtenPlaceholder" : "placeholder"))}
                variant="compact"
                disabled={busy}
              />
              <Input
                type="text"
                className="max-w-56"
                value={heard}
                onChange={(e) => setHeard(e.target.value)}
                onKeyDown={handleKeyDown}
                placeholder={t(
                  k(spoken ? "saidPlaceholder" : "heardPlaceholder"),
                )}
                aria-label={t(
                  k(spoken ? "saidPlaceholder" : "heardPlaceholder"),
                )}
                variant="compact"
                disabled={busy}
              />
              <Button
                onClick={() => void handleAdd()}
                disabled={!canAdd || busy}
                variant="primary"
                size="md"
              >
                {t(k("add"))}
              </Button>
            </div>
          </div>
        </SettingContainer>
        {mine.length > 0 && (
          <ul
            className={`px-4 py-2 space-y-1 ${grouped ? "" : "rounded-lg border border-line"}`}
          >
            {mine.map(({ word: w }) => (
              <li
                key={w.term}
                className="flex items-center justify-between gap-2 text-sm"
              >
                <span className="min-w-0 break-words">
                  <span className="font-semibold">{w.term}</span>
                  {w.heard.length > 0 && (
                    <span className="text-mid-gray">
                      {" "}
                      {t(k(w.kind === "spoken" ? "said" : "heard"), {
                        heard: w.heard.join(", "),
                      })}
                    </span>
                  )}
                </span>
                <Button
                  variant="secondary"
                  size="sm"
                  aria-label={t(k("remove"), { word: w.term })}
                  onClick={() =>
                    void commands.deleteLearnedWord(w.term).then(reload)
                  }
                >
                  {t("settings.postProcessing.learning.words.delete")}
                </Button>
              </li>
            ))}
          </ul>
        )}
        <div className="flex gap-2 px-4 py-3">
          <Button
            variant="secondary"
            size="sm"
            onClick={() => void handleImport()}
          >
            {t(k("import"))}
          </Button>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => void handleExport()}
          >
            {t(k("export"))}
          </Button>
        </div>
      </>
    );
  },
);
