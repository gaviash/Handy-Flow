import React, { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Eye, EyeOff } from "lucide-react";
import { Button } from "@/components/ui/Button";

type Phase =
  | "listening"
  | "reading"
  | "writing"
  | "ready"
  | "pasted"
  | "failed";

/** What Rust says of the current turn (`weaver-state`). */
export type WeaverState = {
  /** The turn: what is copied or shown of one says nothing of the next. */
  turn: number;
  phase: Phase;
  reason: "nothing_heard" | "private" | "provider" | "cut" | "no_text" | null;
  app: string;
  title: string | null;
  /** What was read on screen; null while it isn't known. */
  seen: "conversation" | "page" | "field" | "selection" | "none" | null;
  /** The user asked for an answer, and no conversation could be read. */
  unread_reply: boolean;
  request: string;
  text: string | null;
  remark: string;
  /** Exactly what was sent. */
  sent: string | null;
  /** Tab pastes here and now. */
  tab: boolean;
  /** No field to paste into yet. */
  no_field: boolean;
  pasted_at: string | null;
  can_retry: boolean;
  /** Set: the user hasn't said yet whether conversations may be sent. */
  ask_consent: string | null;
};

/** Key names, the same in every language. */
const KEYS = { paste: "Tab", close: "Esc" };
const k = (key: string) => `weaver.${key}`;

/** Weaver's draft, over the app it is for. It never takes the focus: Tab and
 * Escape come from Rust, the buttons from the mouse. */
export const WeaverPanel: React.FC = () => {
  const { t } = useTranslation();
  const [state, setState] = useState<WeaverState | null>(null);
  const [shownTurn, setShownTurn] = useState<number | null>(null);
  const [copied, setCopied] = useState<string | null>(null);
  const body = useRef<HTMLDivElement>(null);
  const follow = useRef(true);

  useEffect(() => {
    const stop = listen<WeaverState | null>("weaver-state", (e) =>
      setState(e.payload),
    );
    // The window may load after the first news.
    void stop.then(() => invoke("weaver_ready"));
    return () => void stop.then((f) => f());
  }, []);

  const phase = state?.phase;
  useEffect(() => {
    if (phase === "listening") follow.current = true;
  }, [phase]);

  // The text is followed as it comes, until the user scrolls up to read.
  useEffect(() => {
    const el = body.current;
    if (el && phase === "writing" && follow.current)
      el.scrollTop = el.scrollHeight;
  }, [state?.text, phase]);

  if (!state) return null;
  const { text, reason, turn } = state;
  const showSent = shownTurn === turn && state.sent !== null;
  const status =
    phase === "failed"
      ? t(k(`failed.${reason ?? "provider"}`))
      : phase === "pasted"
        ? state.pasted_at
          ? t(k("pastedAt"), { time: state.pasted_at })
          : t(k("sentToApp"))
        : t(k(phase!));
  const copy = async () => {
    await invoke("weaver_copy");
    setCopied(`${turn}|${phase}`);
  };

  return (
    <div className="weaver" role="region" aria-label={t(k("name"))}>
      <header className="weaver-head">
        <p className="weaver-where" title={state.title ?? undefined}>
          <span>{state.app}</span>
          {state.title && <span className="weaver-title">{state.title}</span>}
        </p>
        {state.seen && (
          <button
            type="button"
            className="weaver-seen"
            aria-expanded={showSent}
            disabled={!state.sent}
            onClick={() => setShownTurn(showSent ? null : turn)}
          >
            {state.seen === "none" ? (
              <EyeOff size={14} aria-hidden />
            ) : (
              <Eye size={14} aria-hidden />
            )}
            {t(k(`seen.${state.seen}`))}
          </button>
        )}
      </header>

      {state.request && (
        <p className="weaver-request" title={state.request}>
          {state.request}
        </p>
      )}

      {state.ask_consent !== null && (
        <div className="weaver-consent">
          <p>{t(k("consent"), { provider: state.ask_consent })}</p>
          <div>
            <Button
              size="sm"
              onClick={() => invoke("weaver_consent", { allowed: true })}
            >
              {t(k("consentYes"))}
            </Button>
            <Button
              size="sm"
              variant="outline"
              onClick={() => invoke("weaver_consent", { allowed: false })}
            >
              {t(k("consentNo"))}
            </Button>
          </div>
        </div>
      )}

      {(showSent || text || state.remark) && (
        <div
          className="weaver-body"
          ref={body}
          onScroll={(e) => {
            const el = e.currentTarget;
            follow.current =
              el.scrollHeight - el.scrollTop - el.clientHeight < 24;
          }}
        >
          {showSent ? (
            <pre className="weaver-sent">{state.sent}</pre>
          ) : (
            <>
              {text && (
                <div
                  className={`weaver-text ${phase === "writing" ? "is-writing" : ""}`}
                >
                  {text}
                </div>
              )}
              {state.remark && <p className="weaver-remark">{state.remark}</p>}
            </>
          )}
        </div>
      )}
      {state.unread_reply && <p className="weaver-note">{t(k("unread"))}</p>}

      <footer className="weaver-foot">
        <p role="status" className={`weaver-status is-${phase}`}>
          {copied === `${turn}|${phase}`
            ? t(k("copied"))
            : phase === "ready" && state.no_field
              ? t(k("clickField"))
              : status}
        </p>
        {state.can_retry && phase === "failed" && (
          <Button
            size="sm"
            variant="outline"
            onClick={() => invoke("weaver_retry")}
          >
            {t(k("retry"))}
          </Button>
        )}
        {text && phase !== "writing" && (
          <Button size="sm" variant="outline" onClick={copy}>
            {t(k("copy"))}
          </Button>
        )}
        {phase === "ready" && state.tab && (
          <span className="weaver-key">
            <kbd>{KEYS.paste}</kbd> {t(k("paste"))}
          </span>
        )}
        <button
          type="button"
          className="weaver-key"
          onClick={() => invoke("weaver_close")}
        >
          <kbd>{KEYS.close}</kbd> {t(k("close"))}
        </button>
      </footer>
    </div>
  );
};
