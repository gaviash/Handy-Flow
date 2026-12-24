import React from "react";
import { InfoTooltip } from "@/components/ui/InfoTooltip";

/** Typing speed behind "saved", in words per minute. */
export const TYPING_WPM = 40;
/** Speaking speed, until the user's own pace is measured. */
export const SPEAKING_WPM = 150;

/** Typing time spared by speaking, in minutes: an estimate. */
export const minutesSaved = (words: number, pace: number | null): number =>
  Math.round(
    Math.max(0, words * (1 / TYPING_WPM - 1 / (pace || SPEAKING_WPM))),
  );

/** "22 min", then "1.5 hr" from an hour on. */
export const formatMinutes = (minutes: number, language: string): string =>
  new Intl.NumberFormat(language, {
    style: "unit",
    unit: minutes < 60 ? "minute" : "hour",
    unitDisplay: "short",
    maximumFractionDigits: 1,
  }).format(minutes < 60 ? minutes : minutes / 60);

/** One number of the statistics, with what it counts under it. */
export const StatFigure: React.FC<{
  value: string;
  label: string;
  hint?: string;
  /** Changes when the number just grew, to flash it. */
  bump?: number;
  small?: boolean;
}> = ({ value, label, hint, bump = 0, small = false }) => (
  <div>
    <div
      // Remounting on each bump replays the accent glow.
      key={bump}
      className={`today-figure tabular-nums ${small ? "is-small" : ""} ${bump ? "animate-glow" : ""}`}
    >
      {value}
    </div>
    <div className="mt-1 flex items-center gap-1 text-xs text-ink-2">
      {label}
      {hint && <InfoTooltip text={hint} />}
    </div>
  </div>
);
