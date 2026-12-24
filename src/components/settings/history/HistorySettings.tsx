import React, {
  useCallback,
  useMemo,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { wordDiff } from "@/lib/utils/wordDiff";
import { EmptyMascot } from "../../shared/Mascot";
import { convertFileSrc } from "@tauri-apps/api/core";
import { readFile } from "@tauri-apps/plugin-fs";
import {
  Archive,
  Check,
  Copy,
  FileAudio,
  FilePlus,
  FolderOpen,
  RotateCcw,
  Star,
  Trash2,
  X,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { notify, useNoticeStore } from "@/stores/noticeStore";
import {
  commands,
  events,
  type DictationStats,
  type HistoryEntry,
  type HistoryUpdatePayload,
} from "@/bindings";
import {
  formatMinutes,
  minutesSaved,
  SPEAKING_WPM,
  StatFigure,
  TYPING_WPM,
} from "@/components/shared/StatFigure";
import { useOsType } from "@/hooks/useOsType";
import { useSettings } from "@/hooks/useSettings";
import { formatKeyCombination } from "@/lib/utils/keyboard";
import {
  useTranscriptionJobsStore,
  type ActiveJobStatus,
} from "@/stores/transcriptionJobsStore";
import { formatDateTime } from "@/utils/dateFormat";
import { AudioPlayer, AudioPlayerGroup } from "../../ui/AudioPlayer";
import { Button } from "../../ui/Button";
import {
  SettingCard,
  SettingsGroup,
  SubPage,
  useSubPage,
} from "@/components/ui";
import { HistoryLimit } from "../HistoryLimit";
import { RecordingRetentionPeriodSelector } from "../RecordingRetentionPeriod";
import { copyToClipboard } from "./clipboard";
import { CorrectWord } from "./CorrectWord";
import {
  pickAndTranscribeFiles,
  useFileReadsStore,
  type FileRead,
} from "./transcribeFiles";

const IconButton: React.FC<{
  onClick: () => void;
  title: string;
  disabled?: boolean;
  active?: boolean;
  pressed?: boolean;
  className?: string;
  children: React.ReactNode;
}> = ({
  onClick,
  title,
  disabled,
  active,
  pressed,
  className = "",
  children,
}) => (
  <button
    onClick={onClick}
    disabled={disabled}
    className={`p-1.5 rounded-md flex items-center justify-center transition-colors cursor-pointer disabled:cursor-not-allowed disabled:text-text/20 ${className} ${
      active
        ? "text-accent-text hover:text-accent-text"
        : "text-ink-2 hover:text-text"
    }`}
    title={title}
    aria-label={title}
    aria-pressed={pressed}
  >
    {children}
  </button>
);

const PAGE_SIZE = 30;
/** As long as the undo toast stays up (NoticePanel TOAST_MS). */
const UNDO_MS = 8000;

// Long text folds to this many lines until "Show more".
const FOLDED_LINES = 4;

// The pulse of an entry's text while it's being transcribed.
const TRANSCRIBE_PULSE = {
  animation: "transcribe-pulse 3s ease-in-out infinite",
};

const TranscribePulseKeyframes: React.FC = () => (
  <style>{`
    @keyframes transcribe-pulse {
      0%, 100% { color: var(--color-ink-3); }
      50% { color: var(--color-text); }
    }
    @media (prefers-reduced-motion: reduce) {
      .transcribe-pulse { animation: none !important; }
    }
  `}</style>
);

// A dropped or picked file while its audio is read, before it's an entry.
const FileReadRow: React.FC<{ read: FileRead }> = ({ read }) => {
  const { t } = useTranslation();
  return (
    <div className="px-4 py-2 pb-5 flex flex-col gap-3">
      <span
        className="flex items-center gap-1 min-w-0 h-7 text-sm text-ink-3"
        title={read.name}
      >
        <FileAudio width={14} height={14} className="shrink-0" />
        <span className="truncate">{read.name}</span>
      </span>
      <p
        className="transcribe-pulse italic text-sm w-full"
        style={TRANSCRIBE_PULSE}
      >
        <TranscribePulseKeyframes />
        {t("settings.history.readingFile")}
      </p>
    </div>
  );
};

interface HeaderButtonProps {
  onClick: () => void;
  label: string;
  icon: React.ComponentType<{ className?: string }>;
}

const HeaderButton: React.FC<HeaderButtonProps> = ({
  onClick,
  label,
  icon: Icon,
}) => (
  <Button
    onClick={onClick}
    variant="secondary"
    size="sm"
    className="flex items-center gap-2"
    title={label}
  >
    <Icon className="w-4 h-4" />
    <span>{label}</span>
  </Button>
);

export const HistorySettings: React.FC = () => {
  const { t } = useTranslation();
  const osType = useOsType();
  const { getSetting } = useSettings();
  const retention = getSetting("recording_retention_period") ?? "never";
  const jobs = useTranscriptionJobsStore((state) => state.jobs);
  const reads = useFileReadsStore((state) => state.reads);
  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  // Dictations that landed while the page was open: they unfold into place.
  // Cleared once unfolded: the clipping it needs would cut the row's menus.
  const [arrived, setArrived] = useState<ReadonlySet<number>>(new Set());
  const [loading, setLoading] = useState(true);
  const [loadFailed, setLoadFailed] = useState(false);
  const [hasMore, setHasMore] = useState(true);
  const sentinelRef = useRef<HTMLDivElement>(null);
  const entriesRef = useRef<HistoryEntry[]>([]);
  const loadingRef = useRef(false);

  // Keep ref in sync for use in IntersectionObserver callback
  useEffect(() => {
    entriesRef.current = entries;
  }, [entries]);

  // Deletions wait for the undo toast; leaving the page carries them out.
  const pendingDeletes = useRef(new Map<number, () => void>());

  const loadPage = useCallback(
    async (cursor?: number) => {
      const isFirstPage = cursor === undefined;
      if (!isFirstPage && loadingRef.current) return;
      loadingRef.current = true;

      if (isFirstPage) setLoading(true);

      try {
        const result = await commands.getHistoryEntries(
          cursor ?? null,
          PAGE_SIZE,
        );
        if (result.status === "error") throw result.error;
        if (isFirstPage) setLoadFailed(false);
        {
          const { has_more } = result.data;
          // An entry still waiting to be deleted stays hidden.
          const newEntries = result.data.entries.filter(
            (entry) => !pendingDeletes.current.has(entry.id),
          );
          setEntries((prev) => {
            if (isFirstPage) return newEntries;
            const existingIds = new Set(prev.map((entry) => entry.id));
            return [
              ...prev,
              ...newEntries.filter((entry) => !existingIds.has(entry.id)),
            ];
          });
          setHasMore(has_more);
        }
      } catch (error) {
        console.error("Failed to load history entries:", error);
        if (isFirstPage) setLoadFailed(true);
        else notify({ title: t("settings.history.loadError") });
      } finally {
        setLoading(false);
        loadingRef.current = false;
      }
    },
    [t],
  );

  // Initial load
  useEffect(() => {
    loadPage();
  }, [loadPage]);

  // Infinite scroll via IntersectionObserver
  useEffect(() => {
    if (loading) return;

    const sentinel = sentinelRef.current;
    if (!sentinel || !hasMore) return;

    const observer = new IntersectionObserver(
      (observerEntries) => {
        const first = observerEntries[0];
        if (first.isIntersecting) {
          const lastEntry = entriesRef.current[entriesRef.current.length - 1];
          if (lastEntry) {
            loadPage(lastEntry.id);
          }
        }
      },
      { threshold: 0 },
    );

    observer.observe(sentinel);
    return () => observer.disconnect();
  }, [loading, hasMore, loadPage]);

  // Listen for new entries added from the transcription pipeline
  useEffect(() => {
    const unlisten = events.historyUpdatePayload.listen((event) => {
      const payload: HistoryUpdatePayload = event.payload;
      if (payload.action === "added") {
        setArrived((a) => new Set(a).add(payload.entry.id));
        setEntries((prev) => [
          payload.entry,
          ...prev.filter((entry) => entry.id !== payload.entry.id),
        ]);
      } else if (payload.action === "updated") {
        setEntries((prev) =>
          prev.map((e) => (e.id === payload.entry.id ? payload.entry : e)),
        );
      }
      // "deleted" and "toggled" are handled by optimistic updates only,
      // so we intentionally ignore them here to avoid double-mutation.
    });

    return () => {
      unlisten.then((fn) => fn());
    };
  }, []);

  const toggleSaved = async (id: number) => {
    // Optimistic update
    setEntries((prev) =>
      prev.map((e) => (e.id === id ? { ...e, saved: !e.saved } : e)),
    );
    try {
      const result = await commands.toggleHistoryEntrySaved(id);
      if (result.status !== "ok") throw result.error;
    } catch (error) {
      console.error("Failed to toggle saved status:", error);
      notify({ title: t("settings.history.saveError"), detail: String(error) });
      // Revert on failure
      setEntries((prev) =>
        prev.map((e) => (e.id === id ? { ...e, saved: !e.saved } : e)),
      );
    }
  };

  const getAudioUrl = useCallback(
    async (fileName: string) => {
      try {
        const result = await commands.getAudioFilePath(fileName);
        if (result.status === "ok") {
          if (osType === "linux") {
            const fileData = await readFile(result.data);
            const blob = new Blob([fileData], { type: "audio/wav" });
            return URL.createObjectURL(blob);
          }
          return convertFileSrc(result.data, "asset");
        }
        throw result.error;
      } catch (error) {
        console.error("Failed to get audio file path:", error);
        notify({ title: t("settings.history.audioError") });
        return null;
      }
    },
    [osType, t],
  );

  useEffect(() => {
    const pending = pendingDeletes.current;
    return () => pending.forEach((flush) => flush());
  }, []);

  // shortcut: a deletion still waiting is dropped if the app is killed in
  // those 8 s (the entry stays, the safe way round).
  const deleteAudioEntry = (id: number) => {
    const index = entriesRef.current.findIndex((e) => e.id === id);
    const entry = entriesRef.current[index];
    if (!entry) return;
    setEntries((prev) => prev.filter((e) => e.id !== id));
    const noticeId = `history-delete-${id}`;
    const run = async () => {
      pendingDeletes.current.delete(id);
      // Once it runs, undoing is no longer possible: stop offering it.
      useNoticeStore.getState().clearLocal(noticeId);
      try {
        const result = await commands.deleteHistoryEntry(id);
        if (result.status !== "ok") throw result.error;
      } catch (error) {
        console.error("Failed to delete entry:", error);
        notify({ title: t("settings.history.deleteError") });
        loadPage();
      }
    };
    const timer = setTimeout(run, UNDO_MS);
    pendingDeletes.current.set(id, () => {
      clearTimeout(timer);
      void run();
    });
    notify({
      id: noticeId,
      level: "info",
      title: t("settings.history.deleted"),
      detail: entry.post_processed_text ?? entry.transcription_text,
      action: {
        label: t("common.undo"),
        onClick: () => {
          if (!pendingDeletes.current.has(id)) return;
          clearTimeout(timer);
          pendingDeletes.current.delete(id);
          useNoticeStore.getState().clearLocal(noticeId);
          setEntries((prev) => {
            const rest = prev.filter((e) => e.id !== id);
            return [...rest.slice(0, index), entry, ...rest.slice(index)];
          });
        },
      },
    });
  };

  const transcribeFile = async () => {
    try {
      await pickAndTranscribeFiles();
    } catch (error) {
      console.error("Failed to pick a file to transcribe:", error);
      notify({ title: t("settings.history.transcribeFailed") });
    }
  };

  const openRecordingsFolder = async () => {
    try {
      const result = await commands.openRecordingsFolder();
      if (result.status !== "ok") {
        throw new Error(String(result.error));
      }
    } catch (error) {
      console.error("Failed to open recordings folder:", error);
      notify({ title: t("settings.history.openFolderError") });
    }
  };

  let content: React.ReactNode;

  if (loadFailed) {
    content = (
      <div className="px-4 py-3 text-center text-ink-2" role="alert">
        <p>{t("settings.history.loadError")}</p>
        <Button variant="secondary" size="sm" onClick={() => loadPage()}>
          {t("common.retry")}
        </Button>
      </div>
    );
  } else if (loading) {
    content = (
      <div className="px-4 py-3 text-center text-ink-2">
        {t("settings.history.loading")}
      </div>
    );
  } else if (entries.length === 0 && reads.length === 0) {
    content = (
      <div className="px-4 pt-6 pb-5 text-center text-ink-2">
        <EmptyMascot page="history" />
        <p className="font-medium text-text">
          {t("settings.history.emptyTitle")}
        </p>
        <p>
          {t("settings.history.emptyShortcut", {
            shortcut:
              formatKeyCombination(
                getSetting("bindings")?.transcribe?.current_binding ?? "",
                osType,
              ) || t("settings.general.shortcut.none"),
          })}
        </p>
      </div>
    );
  } else {
    content = (
      <>
        <AudioPlayerGroup>
          <div className="divide-y divide-line">
            {reads.map((read) => (
              <FileReadRow key={`read-${read.id}`} read={read} />
            ))}
            {entries.map((entry) => (
              <div
                key={entry.id}
                className={arrived.has(entry.id) ? "history-arrive" : undefined}
                onAnimationEnd={(e) => {
                  if (e.target !== e.currentTarget) return;
                  setArrived((a) => {
                    const next = new Set(a);
                    next.delete(entry.id);
                    return next;
                  });
                }}
              >
                <HistoryEntryComponent
                  entry={entry}
                  job={jobs[entry.id]}
                  onToggleSaved={() => toggleSaved(entry.id)}
                  onCopyText={copyToClipboard}
                  getAudioUrl={getAudioUrl}
                  deleteAudio={deleteAudioEntry}
                  retryTranscription={commands.retryHistoryEntryTranscription}
                  cancelTranscription={commands.cancelHistoryEntryTranscription}
                />
              </div>
            ))}
          </div>
        </AudioPlayerGroup>
        {/* Sentinel for infinite scroll */}
        <div ref={sentinelRef} className="h-1" />
      </>
    );
  }

  const title = t("sidebar.history");
  return (
    <div className="max-w-3xl w-full mx-auto space-y-6">
      <h1 className="page-title">{title}</h1>
      <SettingsGroup title={t("settings.history.retention")} icon={Archive}>
        <RecordingRetentionPeriodSelector descriptionMode="tooltip" grouped />
        {/* history.rs: the count only applies to "keep the last N". */}
        {retention === "preserve_limit" && (
          <HistoryLimit descriptionMode="tooltip" grouped />
        )}
      </SettingsGroup>
      <div className="space-y-2">
        <div className="px-4 flex items-center justify-end">
          <div className="flex items-center gap-2">
            <HeaderButton
              onClick={transcribeFile}
              label={t("settings.history.transcribeFile")}
              icon={FilePlus}
            />
            <HeaderButton
              onClick={openRecordingsFolder}
              label={t("settings.history.openFolder")}
              icon={FolderOpen}
            />
          </div>
        </div>
        <DictationStatsSummary />
        <div className="bg-background border border-line rounded-lg overflow-visible">
          {content}
        </div>
      </div>
    </div>
  );
};

/** Handy Adaptive (F110): what was dictated since the first day counted. */
const DictationStatsSummary: React.FC = () => {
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
  if (!stats || stats.dictations === 0) return null;
  const number = new Intl.NumberFormat(i18n.language);
  // A calendar day, not an instant: read as local, never shifted.
  const since = stats.since && new Date(`${stats.since}T00:00`);
  return (
    <div className="px-4 pt-1 space-y-3" data-testid="dictation-stats">
      <div className="flex flex-wrap gap-x-6 gap-y-3">
        <StatFigure
          small
          value={number.format(stats.words)}
          label={t("settings.history.stats.words")}
        />
        <StatFigure
          small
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
            small
            value={number.format(stats.pace)}
            label={t("settings.history.stats.pace")}
            hint={t("settings.history.stats.paceHint")}
          />
        )}
        {stats.streak > 1 && (
          <StatFigure
            small
            value={number.format(stats.streak)}
            label={t("settings.history.stats.streak")}
          />
        )}
      </div>
      <div className="text-xs text-ink-3 space-y-0.5">
        {since && (
          <p>
            {t("settings.history.stats.since", {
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
            {t("settings.history.stats.apps", {
              apps: stats.top_apps.map(([a, n]) => `${a} (${n})`).join(", "),
            })}
          </p>
        )}
      </div>
    </div>
  );
};

interface HistoryEntryProps {
  entry: HistoryEntry;
  job?: ActiveJobStatus;
  onToggleSaved: () => void;
  onCopyText: (text: string) => Promise<boolean>;
  getAudioUrl: (fileName: string) => Promise<string | null>;
  deleteAudio: (id: number) => void;
  retryTranscription: (id: number) => Promise<void>;
  cancelTranscription: (id: number) => Promise<void>;
}

/** Plan 3: how the watch of a dictation's pasted text ended. */
const LEARNING_ENDS = new Set([
  "pending",
  "nothing",
  "unreadable",
  "not_found",
  "other_text",
  "focus",
  "ambiguous",
  "too_long",
  "excluded",
  "learning_off",
  "no_paste",
]);

const HistoryEntryComponent: React.FC<HistoryEntryProps> = ({
  entry,
  job,
  onToggleSaved,
  onCopyText,
  getAudioUrl,
  deleteAudio,
  retryTranscription,
  cancelTranscription,
}) => {
  const { t, i18n } = useTranslation();
  const [showCopied, setShowCopied] = useState(false);
  // Pressed cancel: a running job stops after its current chunk.
  const [cancelling, setCancelling] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const [showOriginal, setShowOriginal] = useState(false);
  const [showChanges, setShowChanges] = useState(false);
  const [overflows, setOverflows] = useState(false);
  // N9: the word being corrected, from the text selected in this entry.
  const [correcting, setCorrecting] = useState<string | null>(null);
  const correctRef = useRef<HTMLButtonElement>(null);
  const wasCorrecting = useRef(false);
  const textRef = useRef<HTMLParagraphElement>(null);
  // The form closed: focus goes back to the button that opened it.
  useEffect(() => {
    if (correcting === null && wasCorrecting.current)
      correctRef.current?.focus();
    wasCorrecting.current = correcting !== null;
  }, [correcting]);

  // Queued or being transcribed in the background.
  const retrying = job !== undefined;
  useEffect(() => {
    if (!retrying) setCancelling(false);
  }, [retrying]);
  const displayedText =
    !showOriginal && entry.post_processed_text !== null
      ? entry.post_processed_text
      : entry.transcription_text;
  const hasTranscription = displayedText.trim().length > 0;
  // A Weaver draft, as history.rs names it, has no recording.
  const hasAudio = !entry.file_name.startsWith("weaver-");
  // What the rewrite removed and added; null when too reworded to compare.
  const changes = useMemo(
    () =>
      showChanges && entry.post_processed_text !== null
        ? wordDiff(entry.transcription_text, entry.post_processed_text)
        : null,
    [showChanges, entry.transcription_text, entry.post_processed_text],
  );
  const folded = hasTranscription && !retrying && !expanded;

  // Offer "Show more" only when the folded text is actually cut off.
  useLayoutEffect(() => {
    const el = textRef.current;
    if (!el || !folded) return;
    const measure = () => setOverflows(el.scrollHeight > el.clientHeight + 1);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [folded, displayedText]);

  const handleLoadAudio = useCallback(
    () => getAudioUrl(entry.file_name),
    [getAudioUrl, entry.file_name],
  );

  const handleCopyText = async () => {
    if (!hasTranscription) {
      return;
    }

    const copied = await onCopyText(displayedText);
    if (!copied) {
      notify({ title: t("settings.history.copyError") });
      return;
    }

    setShowCopied(true);
    setTimeout(() => setShowCopied(false), 2000);
  };

  const handleDeleteEntry = () => deleteAudio(entry.id);

  const formattedDate = formatDateTime(String(entry.timestamp), i18n.language);
  // Older entries and unknown ends show nothing.
  const end = entry.learning_end ?? "";
  const learning = end.startsWith("learned:")
    ? t("settings.history.learning.learned", {
        words: end.slice("learned:".length),
      })
    : LEARNING_ENDS.has(end)
      ? t(`settings.history.learning.${end}`)
      : null;

  let progressText = t("settings.history.transcribing");
  if (job?.state === "queued") {
    progressText = t("settings.history.waiting");
  } else if (job?.state === "running" && job.percent > 0) {
    progressText = t("settings.history.transcribingPercent", {
      percent: job.percent,
    });
  }

  return (
    <div className="group/history px-4 row-setting flex flex-col gap-2">
      <div className="flex flex-col items-start gap-1">
        <p
          ref={textRef}
          className={`text-base font-medium w-full ${retrying ? "transcribe-pulse" : ""} ${
            retrying
              ? ""
              : hasTranscription
                ? "text-text select-text cursor-text whitespace-pre-wrap break-words"
                : "text-ink-3"
          }`}
          style={
            retrying
              ? TRANSCRIBE_PULSE
              : folded
                ? {
                    display: "-webkit-box",
                    WebkitLineClamp: FOLDED_LINES,
                    WebkitBoxOrient: "vertical",
                    overflow: "hidden",
                  }
                : undefined
          }
        >
          {retrying && <TranscribePulseKeyframes />}
          {retrying
            ? progressText
            : changes
              ? changes.map((part, k) =>
                  part.kind === "same" ? (
                    part.text
                  ) : (
                    // Spaces stay unmarked, so only words are struck or lit.
                    <React.Fragment key={k}>
                      {part.text.match(/^\s*/)![0]}
                      <span
                        className={`diff-${part.kind}`}
                        style={{ animationDelay: `${Math.min(k * 40, 600)}ms` }}
                      >
                        {part.text.trimStart()}
                      </span>
                    </React.Fragment>
                  ),
                )
              : hasTranscription
                ? displayedText
                : entry.source_name
                  ? t("settings.history.notTranscribed")
                  : t("settings.history.transcriptionFailed")}
        </p>
        {entry.post_processed_text !== null && !retrying && (
          <div className="flex flex-wrap items-center gap-2 text-xs">
            <span className="font-medium text-accent-text">
              {t("settings.history.rewritten")}
            </span>
            <button
              type="button"
              aria-pressed={showOriginal}
              className="text-ink-2 underline hover:text-accent-text"
              onClick={() => {
                setShowOriginal(!showOriginal);
                setShowChanges(false);
                setExpanded(false);
              }}
            >
              {t(
                showOriginal
                  ? "settings.history.viewRewritten"
                  : "settings.history.viewOriginal",
              )}
            </button>
            <button
              type="button"
              aria-pressed={showChanges}
              className="text-ink-2 underline hover:text-accent-text"
              onClick={() => {
                setShowChanges(!showChanges);
                setShowOriginal(false);
              }}
            >
              {t(
                showChanges
                  ? "settings.history.hideChanges"
                  : "settings.history.viewChanges",
              )}
            </button>
            {showChanges && !changes && (
              <span className="text-ink-3">
                {t("settings.history.changesTooDifferent")}
              </span>
            )}
          </div>
        )}
        {hasTranscription && !retrying && (expanded || overflows) && (
          <button
            type="button"
            aria-expanded={expanded}
            onClick={() => setExpanded(!expanded)}
            className="text-xs font-medium text-ink-3 hover:text-logo-primary cursor-pointer"
          >
            {expanded
              ? t("settings.history.showLess")
              : t("settings.history.showMore")}
          </button>
        )}
        {hasTranscription &&
          !retrying &&
          !entry.source_name &&
          (correcting === null ? (
            <button
              ref={correctRef}
              type="button"
              className="text-xs text-ink-2 underline hover:text-accent-text"
              // Keeps the text selected in the entry: it is the word to fix.
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => {
                const selection = window.getSelection();
                const inside =
                  selection &&
                  textRef.current?.contains(selection.anchorNode ?? null);
                setCorrecting(inside ? selection.toString() : "");
              }}
            >
              {t("settings.history.correct.action")}
            </button>
          ) : (
            <CorrectWord
              entryId={entry.id}
              selected={correcting}
              original={showOriginal || entry.post_processed_text === null}
              onDone={() => setCorrecting(null)}
            />
          ))}
      </div>
      <div className="flex justify-between items-center gap-3">
        <div className="flex flex-wrap items-center gap-2 min-w-0 text-xs text-ink-3">
          {hasAudio && <AudioPlayer onLoadRequest={handleLoadAudio} />}
          <p className="shrink-0 tabular-nums">{formattedDate}</p>
          {entry.app && (
            <span className="truncate" title={entry.app}>
              {entry.app}
            </span>
          )}
          {entry.language && <span>{entry.language}</span>}
          {learning && (
            <span className="truncate" title={learning}>
              {learning}
            </span>
          )}
          {entry.source_name && (
            <span
              className="flex items-center gap-1 min-w-0 text-sm text-ink-3"
              title={entry.source_name}
            >
              {hasAudio && (
                <FileAudio width={14} height={14} className="shrink-0" />
              )}
              <span className="truncate">{entry.source_name}</span>
            </span>
          )}
        </div>
        <div className="flex items-center shrink-0">
          <div className="flex opacity-0 motion-safe:transition-opacity duration-150 group-hover/history:opacity-100 group-focus-within/history:opacity-100 [@media(hover:none)]:opacity-100">
            <IconButton
              onClick={handleCopyText}
              disabled={!hasTranscription || retrying}
              title={t("settings.history.copyToClipboard")}
            >
              {showCopied ? (
                <Check width={16} height={16} />
              ) : (
                <Copy width={16} height={16} />
              )}
            </IconButton>
          </div>
          <div className="flex opacity-0 motion-safe:transition-opacity duration-150 group-hover/history:opacity-100 group-focus-within/history:opacity-100 [@media(hover:none)]:opacity-100">
            {retrying ? (
              <IconButton
                onClick={() => {
                  setCancelling(true);
                  void cancelTranscription(entry.id);
                }}
                disabled={cancelling}
                title={t("settings.history.cancelTranscription")}
              >
                <X width={16} height={16} />
              </IconButton>
            ) : (
              hasAudio && (
                <IconButton
                  onClick={() => retryTranscription(entry.id)}
                  title={t("settings.history.retranscribe")}
                >
                  <RotateCcw width={16} height={16} />
                </IconButton>
              )
            )}
            <IconButton
              onClick={handleDeleteEntry}
              title={t("settings.history.delete")}
              className="ml-3 hover:!text-error"
            >
              <Trash2 width={16} height={16} />
            </IconButton>
          </div>
          <IconButton
            onClick={onToggleSaved}
            active={entry.saved}
            pressed={entry.saved}
            className={
              entry.saved
                ? "opacity-100"
                : "opacity-0 group-hover/history:opacity-100 group-focus-within/history:opacity-100 [@media(hover:none)]:opacity-100"
            }
            title={
              entry.saved
                ? t("settings.history.unsave")
                : t("settings.history.save")
            }
          >
            <Star
              width={16}
              height={16}
              fill={entry.saved ? "currentColor" : "none"}
            />
          </IconButton>
        </div>
      </div>
    </div>
  );
};
