import React, { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { listen } from "@tauri-apps/api/event";
import { commands, type Content, type SiteEntry } from "@/bindings";
import { Dropdown, ToggleSwitch } from "@/components/ui";
import { Button } from "@/components/ui/Button";
import { useSettings } from "@/hooks/useSettings";
import { useNoticeStore } from "@/stores/noticeStore";

const c = (key: string) => `settings.context.conversation.${key}`;

/** Plan 9: may the last message received help a dictation? Asked once, then a
 * switch. It also lets an unknown site be shown to the model, and says so. */
export const ConversationChoice: React.FC<{ disabled: boolean }> = ({
  disabled,
}) => {
  const { t } = useTranslation();
  const { getSetting, updateSetting, isUpdating } = useSettings();
  const choice = getSetting("last_message_in_dictation") ?? null;
  const choose = (allowed: boolean) =>
    updateSetting("last_message_in_dictation", allowed);

  if (choice === null)
    return (
      <div className="space-y-3 px-4 py-4">
        <h2 className="text-sm font-medium">{t(c("question"))}</h2>
        <p className="text-sm text-ink-2">{t(c("description"))}</p>
        <div className="flex gap-2">
          <Button disabled={disabled} onClick={() => choose(true)}>
            {t(c("yes"))}
          </Button>
          <Button
            variant="outline"
            disabled={disabled}
            onClick={() => choose(false)}
          >
            {t(c("no"))}
          </Button>
        </div>
      </div>
    );
  return (
    <ToggleSwitch
      checked={choice}
      disabled={disabled}
      onChange={choose}
      isUpdating={isUpdating("last_message_in_dictation")}
      label={t(c("label"))}
      description={t(c("description"))}
      descriptionMode="inline"
      grouped
    />
  );
};

const KINDS: Content[] = [
  "email",
  "work_chat",
  "personal_chat",
  "ai",
  "document",
  "code",
  "other",
];

export function useSites() {
  const [sites, setSites] = useState<SiteEntry[]>([]);
  const refresh = useCallback(
    () => void commands.getSites().then(setSites),
    [],
  );
  useEffect(() => {
    refresh();
    const stop = listen("sites-changed", refresh);
    return () => void stop.then((f) => f());
  }, [refresh]);
  return { sites, refresh };
}

/** The unknown sites and apps recognized so far, for the user to correct. */
export const RecognizedSites: React.FC<ReturnType<typeof useSites>> = ({
  sites,
  refresh,
}) => {
  const { t } = useTranslation();
  const notify = useNoticeStore((s) => s.notify);
  const run = async (call: ReturnType<typeof commands.forgetSite>) => {
    const result = await call;
    if (result.status === "error")
      notify({ title: t(c("saveFailed")), detail: result.error });
    refresh();
  };

  if (sites.length === 0)
    return <p className="px-4 py-4 text-sm text-ink-2">{t(c("sitesEmpty"))}</p>;
  return (
    <ul className="divide-y divide-line">
      {sites.map(({ key, content }) => {
        const name = key.replace(/^app:/, "");
        return (
          <li
            key={key}
            className="flex items-center justify-between gap-3 px-4 py-3"
          >
            <span className="min-w-0 truncate text-sm" title={name}>
              {name}
            </span>
            <div
              className="flex flex-none items-center gap-2"
              role="group"
              aria-label={name}
            >
              <Dropdown
                selectedValue={content}
                options={KINDS.map((value) => ({
                  value,
                  label: t(`overlay.register.${value}`),
                }))}
                onSelect={(value) =>
                  run(commands.setSiteKind(key, value as Content))
                }
              />
              <Button
                size="sm"
                variant="outline"
                aria-label={t(c("forgetSite"), { name })}
                onClick={() => run(commands.forgetSite(key))}
              >
                {t(c("forget"))}
              </Button>
            </div>
          </li>
        );
      })}
    </ul>
  );
};
