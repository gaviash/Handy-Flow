import React, { useRef } from "react";
import { useTranslation } from "react-i18next";
import { Search } from "lucide-react";
import {
  searchSettings,
  SETTINGS_INDEX,
  type SettingEntry,
} from "@/lib/settingsIndex";
import type { SidebarSection } from "./Sidebar";

/** Finds a setting by its name. The results take the menu's place while
 * something is typed. */
export const SettingsSearch: React.FC<{
  query: string;
  onQueryChange: (query: string) => void;
  /** The pages on the menu, with the translation key of their name. */
  sections: { id: SidebarSection; labelKey: string }[];
  onOpen: (entry: SettingEntry) => void;
}> = ({ query, onQueryChange, sections, onOpen }) => {
  const { t, i18n } = useTranslation();
  const form = useRef<HTMLFormElement>(null);
  const names = new Map(sections.map((s) => [s.id, t(s.labelKey)]));
  const pageName = ({ section, subTitle }: SettingEntry) =>
    [names.get(section), subTitle && t(subTitle)].filter(Boolean).join(" › ");
  const searching = query.trim() !== "";
  const found = searching
    ? searchSettings(
        query,
        [
          ...sections.map((s) => ({
            section: s.id,
            title: s.labelKey,
            pageOnly: true,
          })),
          ...SETTINGS_INDEX.filter((entry) => names.has(entry.section)),
        ],
        pageName,
        i18n,
      )
    : [];

  const open = (entry: SettingEntry) => {
    onQueryChange("");
    onOpen(entry);
  };
  const onKeyDown = (e: React.KeyboardEvent) => {
    const stops = [
      ...form.current!.querySelectorAll<HTMLElement>("input, li button"),
    ];
    if (e.key === "Escape") {
      onQueryChange("");
      stops[0].focus();
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const at = stops.indexOf(document.activeElement as HTMLElement);
      stops[at + (e.key === "ArrowDown" ? 1 : -1)]?.focus();
    }
  };

  return (
    <form
      ref={form}
      role="search"
      className="flex min-h-0 flex-col gap-2"
      onKeyDown={onKeyDown}
      onSubmit={(e) => {
        e.preventDefault();
        if (found[0]) open(found[0]);
      }}
    >
      <label className="flex shrink-0 items-center gap-2 rounded-[10px] border border-[color-mix(in_oklab,var(--side-ink)_16%,transparent)] px-[10px] py-1.5 text-side-ink-2 focus-within:border-accent-text focus-within:text-side-ink">
        <Search aria-hidden size={16} strokeWidth={1.7} className="shrink-0" />
        <input
          type="search"
          value={query}
          onChange={(e) => onQueryChange(e.target.value)}
          placeholder={t("sidebar.search")}
          aria-label={t("sidebar.search")}
          autoComplete="off"
          spellCheck={false}
          className="w-full min-w-0 bg-transparent text-[13px] text-side-ink outline-none! placeholder:text-side-ink-2 [&::-webkit-search-cancel-button]:grayscale"
        />
      </label>
      {/* Always there: a status added with its text may go unread. */}
      <p
        role="status"
        className={
          searching && found.length === 0
            ? "px-[10px] text-sm text-side-ink-2"
            : "sr-only"
        }
      >
        {searching &&
          (found.length > 0
            ? t("sidebar.found", { count: found.length })
            : t("sidebar.notFound"))}
      </p>
      {searching && (
        <ul className="flex min-h-0 flex-col gap-[2px] overflow-y-auto">
          {found.map((entry) => (
            <li key={`${entry.section}/${entry.sub}/${entry.title}`}>
              <button
                type="button"
                data-kind={entry.pageOnly ? "page" : "setting"}
                onClick={() => open(entry)}
                className="w-full rounded-[10px] px-[10px] py-1.5 text-start hover:bg-side-active focus-visible:bg-side-active"
              >
                <span className="block text-[13px] leading-snug font-medium text-side-ink">
                  {t(entry.title)}
                </span>
                {t(entry.title) !== pageName(entry) && (
                  <span className="block text-xs text-side-ink-2">
                    {pageName(entry)}
                  </span>
                )}
              </button>
            </li>
          ))}
        </ul>
      )}
    </form>
  );
};
