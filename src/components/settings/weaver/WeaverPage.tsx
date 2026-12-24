import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type Profile } from "@/bindings";
import { SettingsGroup, ToggleSwitch } from "@/components/ui";
import { Button } from "@/components/ui/Button";
import { Textarea } from "@/components/ui/Textarea";
import { useSettings } from "@/hooks/useSettings";
import { RewriteStatus } from "../post-processing/RewriteStatus";
import { ShortcutInput } from "../ShortcutInput";

const k = (key: string) => `settings.weaver.${key}`;
/** As in profile.rs. */
const MAX = { about: 2000, signature: 500 };

/** Weaver: its shortcut, what it may read, and who the user is. */
export const WeaverPage: React.FC<{ onShowModels?: () => void }> = ({
  onShowModels,
}) => {
  const { t } = useTranslation();
  const { getSetting, updateSetting, isUpdating } = useSettings();
  return (
    <div className="mx-auto w-full max-w-3xl space-y-5 pb-4">
      <div className="space-y-2">
        <h1 className="page-title">{t("sidebar.weaver")}</h1>
        <p className="text-sm text-ink-2">{t(k("subtitle"))}</p>
      </div>
      <RewriteStatus onShowModels={onShowModels} />
      <SettingsGroup>
        <ShortcutInput shortcutId="weaver" descriptionMode="inline" grouped />
        <ToggleSwitch
          checked={getSetting("weave_conversation") ?? false}
          onChange={(on) => updateSetting("weave_conversation", on)}
          isUpdating={isUpdating("weave_conversation")}
          label={t(k("conversation"))}
          description={t(k("conversationHelp"))}
          descriptionMode="inline"
          grouped
        />
      </SettingsGroup>
      <SettingsGroup>
        <AboutMe />
      </SettingsGroup>
      <SettingsGroup>
        <ToggleSwitch
          checked={getSetting("weaver_journal") ?? false}
          onChange={(on) => updateSetting("weaver_journal", on)}
          isUpdating={isUpdating("weaver_journal")}
          label={t(k("journal"))}
          description={t(k("journalHelp"))}
          descriptionMode="inline"
          grouped
        />
      </SettingsGroup>
    </div>
  );
};

const AboutMe: React.FC = () => {
  const { t } = useTranslation();
  const [saved, setSaved] = useState<Profile | null>(null);
  const [draft, setDraft] = useState<Profile>({ about: "", signature: "" });
  const [state, setState] = useState<"" | "saving" | "saved" | "failed">("");

  useEffect(() => {
    void commands.getProfile().then((r) => {
      if (r.status === "error") return setState("failed");
      const profile = r.data ?? { about: "", signature: "" };
      setSaved(profile);
      setDraft(profile);
    });
  }, []);

  const changed =
    !!saved &&
    (draft.about !== saved.about || draft.signature !== saved.signature);
  const save = async () => {
    setState("saving");
    const r = await commands.saveProfile(draft);
    if (r.status === "error") return setState("failed");
    setSaved(r.data);
    setDraft(r.data);
    setState("saved");
  };
  const field = (key: keyof Profile) => (
    <label className="block space-y-1">
      <span className="flex justify-between text-sm font-medium">
        {t(k(key))}
        <span className="font-normal text-ink-2">
          {t(k("count"), { count: draft[key].length, max: MAX[key] })}
        </span>
      </span>
      <Textarea
        className="w-full font-normal"
        variant="compact"
        maxLength={MAX[key]}
        disabled={!saved || state === "saving"}
        placeholder={t(k(`${key}Example`))}
        value={draft[key]}
        onChange={(e) => {
          setDraft({ ...draft, [key]: e.target.value });
          setState("");
        }}
      />
    </label>
  );

  return (
    <div className="space-y-3 px-4 py-4">
      <p className="text-sm text-ink-2">{t(k("aboutHelp"))}</p>
      {field("about")}
      {field("signature")}
      <div className="flex items-center gap-3">
        <Button disabled={!changed || state === "saving"} onClick={save}>
          {t(k("save"))}
        </Button>
        <p role="status" className="text-sm text-ink-2">
          {(state === "saved" || state === "failed") && t(k(state))}
        </p>
      </div>
    </div>
  );
};
