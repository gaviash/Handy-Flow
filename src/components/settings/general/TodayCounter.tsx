import React, { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { listen } from "@tauri-apps/api/event";
import { commands, events } from "@/bindings";
import {
  formatMinutes,
  minutesSaved,
  SPEAKING_WPM,
  StatFigure,
  TYPING_WPM,
} from "@/components/shared/StatFigure";
import { prefersReducedMotion } from "@/lib/utils/motion";

/** Rolls from the last shown value to `target`, fast then settling. */
function useRollingNumber(target: number, ms = 900): number {
  const [shown, setShown] = useState(0);
  const current = useRef(0);
  useEffect(() => {
    const from = current.current;
    if (from === target || prefersReducedMotion()) {
      current.current = target;
      setShown(target);
      return;
    }
    const start = performance.now();
    let frame = 0;
    const step = (now: number) => {
      const p = Math.min((now - start) / ms, 1);
      const eased = p === 1 ? 1 : 1 - Math.pow(2, -10 * p);
      current.current = Math.round(from + (target - from) * eased);
      setShown(current.current);
      if (p < 1) frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [target, ms]);
  return shown;
}

/** Today's dictated words and the typing time they spared, live. */
export const TodayCounter: React.FC = () => {
  const { t, i18n } = useTranslation();
  const [words, setWords] = useState<number | null>(null);
  const [pace, setPace] = useState<number | null>(null);
  // Bumped when a dictation lands while the page is open, to flash the figure.
  const [bump, setBump] = useState(0);
  const last = useRef<number | null>(null);

  useEffect(() => {
    let alive = true;
    const load = (live: boolean) =>
      commands.getDictationStats().then((r) => {
        if (!alive || r.status !== "ok") return;
        const next = r.data.words_today;
        if (live && last.current !== null && next > last.current)
          setBump((b) => b + 1);
        last.current = next;
        setWords(next);
        setPace(r.data.pace);
      });
    load(false);
    const unlisten = events.historyUpdatePayload.listen((e) => {
      if (e.payload.action === "added" || e.payload.action === "updated")
        load(true);
    });
    // Back from the tray, possibly on a new day: count again.
    const unlistenShown = listen("main-window-shown", () => load(false));
    return () => {
      alive = false;
      unlisten.then((f) => f());
      unlistenShown.then((f) => f());
    };
  }, []);

  const rolledWords = useRollingNumber(words ?? 0);
  const rolledMinutes = useRollingNumber(minutesSaved(words ?? 0, pace));
  if (words === null) return null;

  const number = new Intl.NumberFormat(i18n.language);
  if (words === 0)
    return (
      <p className="text-sm text-ink-3 -mt-2">
        {t("settings.general.today.empty")}
      </p>
    );

  return (
    <div
      className="flex items-end gap-8 -mt-2 px-1"
      aria-live="polite"
      data-testid="today-counter"
    >
      <StatFigure
        value={number.format(rolledWords)}
        label={t("settings.general.today.words")}
        bump={bump}
      />
      <div className="w-px self-stretch bg-line my-1" aria-hidden />
      <StatFigure
        value={formatMinutes(rolledMinutes, i18n.language)}
        label={t("settings.general.today.saved")}
        hint={t("settings.general.today.savedHint", {
          typing: TYPING_WPM,
          speaking: pace ?? SPEAKING_WPM,
        })}
        bump={bump}
      />
    </div>
  );
};
