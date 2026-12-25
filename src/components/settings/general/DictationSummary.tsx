import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, events, type DictationStats } from "@/bindings";
import {
  formatMinutes,
  minutesSaved,
  SPEAKING_WPM,
  StatFigure,
  TYPING_WPM,
} from "@/components/shared/StatFigure";

/** Handy Adaptive (F110): what was dictated since the first day counted. */
export const DictationSummary: React.FC = () => {
  const { t, i18n } = useTranslation();
  const [stats, setStats] = useState<DictationStats | null>(null);
  useEffect(() => {
    const load = () =>
      commands.getDictationStats().then((r) => {
        if (r.status === "ok") setStats(r.data);
      });
    load();
    // Keep the summary in step with dictations made while the page is open.
    const unlisten = events.historyUpdatePayload.listen((e) => {
      if (e.payload.action !== "toggled") load();
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, []);
  if (!stats) return null;
  if (stats.dictations === 0)
    return (
      <p className="text-sm text-ink-2">{t("settings.general.stats.empty")}</p>
    );
  const number = new Intl.NumberFormat(i18n.language);
  // A calendar day, not an instant: read as local, never shifted.
  const since = stats.since && new Date(`${stats.since}T00:00`);
  return (
    <div className="space-y-5" data-testid="dictation-stats">
      <div className="flex flex-wrap gap-x-8 gap-y-5">
        <StatFigure
          value={number.format(stats.words)}
          label={t("settings.general.stats.words")}
        />
        <StatFigure
          value={formatMinutes(
            minutesSaved(stats.words, stats.pace),
            i18n.language,
          )}
          label={t("settings.general.today.saved")}
          hint={t("settings.general.today.savedHint", {
            typing: TYPING_WPM,
            speaking: stats.pace ?? SPEAKING_WPM,
          })}
        />
        {stats.pace !== null && (
          <StatFigure
            value={number.format(stats.pace)}
            label={t("settings.general.stats.pace")}
            hint={t("settings.general.stats.paceHint")}
          />
        )}
        {stats.streak > 1 && (
          <StatFigure
            value={number.format(stats.streak)}
            label={t("settings.general.stats.streak")}
          />
        )}
      </div>
      <div className="text-sm text-ink-2 space-y-1">
        {since && (
          <p>
            {t("settings.general.stats.since", {
              date: since.toLocaleDateString(i18n.language, {
                dateStyle: "long",
              }),
              dictations: number.format(stats.dictations),
              learned: number.format(stats.learned_words),
            })}
          </p>
        )}
        {stats.top_apps.length > 0 && (
          <p>
            {t("settings.general.stats.apps", {
              apps: stats.top_apps.map(([a, n]) => `${a} (${n})`).join(", "),
            })}
          </p>
        )}
      </div>
    </div>
  );
};
