import type { i18n } from "i18next";
import type { SidebarSection } from "@/components/Sidebar";

/** A setting the search can open. */
export interface SettingEntry {
  section: SidebarSection;
  /** The sub-page it is on, as its page's `useSubPage` names it. */
  sub?: string;
  /** Translation key of the title on screen. */
  title: string;
  /** Translation key of the sub-page's own title. */
  subTitle?: string;
  /** No row bears this title: the search opens the page, no further. */
  pageOnly?: boolean;
}

const pp = "settings.postProcessing";

/** Every setting, by the page or `page/sub-page` it is on, named by the
 * translation key of its title; a sub-page's list starts with its own.
 * `tests/search.spec.ts` fails when a setting on screen isn't listed. Left
 * out: Debug, and what only macOS or Linux shows. */
const ROWS: Record<string, string[]> = {
  general: [
    "settings.general.shortcut.bindings.transcribe.name",
    "settings.general.shortcut.bindings.transcribe_with_post_process.name",
    "settings.general.shortcutActivation.title",
    "settings.general.shortcut.bindings.cancel.name",
    "settings.general.preferredLanguages.title",
    "settings.advanced.chineseScript.title",
    "appLanguage.title",
    "settings.sound.microphone.title",
    "settings.advanced.autostart.label",
    "settings.advanced.startHidden.label",
    "settings.advanced.showTrayIcon.label",
    "settings.debug.holdThreshold.title",
    "settings.sound.channel.title",
    "settings.debug.clamshellMicrophone.title",
  ],
  "general/sounds": [
    "settings.general.sounds",
    "settings.sound.audioFeedback.label",
    "settings.sound.volume.title",
    "settings.debug.soundTheme.label",
    "settings.debug.muteWhileRecording.label",
    "settings.sound.outputDevice.title",
  ],
  "general/stats": ["settings.general.stats.title"],
  models: [
    "settings.features.name.Rewrite",
    "settings.features.name.TranscriptionApi",
    "settings.features.name.LearningValidator",
    "settings.features.name.StyleJudge",
    "settings.transcription.localTitle",
    "settings.advanced.modelUnload.title",
    "settings.advanced.longFormChunking.title",
    "settings.advanced.acceleration.transcribe.title",
    "settings.advanced.languageDetection.title",
    "settings.debug.languageDetectionWindow.title",
  ],
  "models/providers": ["settings.providers.title"],
  postprocessing: [
    "settings.advanced.fillerWordRemoval.title",
    `${pp}.timeout.title`,
  ],
  "postprocessing/tone": [
    `${pp}.styles.title`,
    `${pp}.styles.categories.email`,
    `${pp}.styles.categories.work`,
    `${pp}.styles.categories.personal`,
    `${pp}.styles.categories.other`,
  ],
  "postprocessing/prompt": [
    `${pp}.prompts.title`,
    `${pp}.prompts.selectedPrompt.title`,
  ],
  weaver: [
    "settings.general.shortcut.bindings.weaver.name",
    "settings.weaver.conversation",
    "settings.weaver.journal",
  ],
  vocabulary: [
    `${pp}.learning.toggle.label`,
    `${pp}.context.userName.label`,
    `${pp}.learning.judge.label`,
    `${pp}.learning.sound.label`,
    "settings.debug.wordCorrectionThreshold.title",
  ],
  "vocabulary/words": [
    "settings.vocabulary.words",
    "settings.advanced.customWords.addTitle",
  ],
  "vocabulary/rules": [
    `${pp}.learning.rules.label`,
    `${pp}.learning.prefs.label`,
  ],
  "vocabulary/snippets": [`${pp}.snippets.label`],
  "vocabulary/asr": [
    `${pp}.learning.asr.label`,
    `${pp}.learning.asr.enabled`,
    `${pp}.learning.asr.learnedWords`,
  ],
  context: [
    `${pp}.context.read.label`,
    `${pp}.context.send.label`,
    `${pp}.context.projectNames.label`,
    "settings.context.conversation.label",
    `${pp}.learning.asr.screen`,
    ...["rewrite", "transform"].flatMap((use) =>
      ["screen", "learnedWords", "styleRules", "pastDictations"].map(
        (part) => `${pp}.context.parts.${use}.${part}`,
      ),
    ),
    `${pp}.learning.asr.maxTerms`,
    `${pp}.learning.asr.captureWait`,
    `${pp}.context.vscode.label`,
  ],
  "context/exclusions": [
    "settings.context.exclusions",
    `${pp}.context.excludedApps.label`,
    `${pp}.context.excludedDomains.label`,
  ],
  "context/sites": ["settings.context.conversation.sites"],
  "context/sent": [`${pp}.context.last.label`],
  history: [
    "settings.debug.recordingRetention.title",
    "settings.debug.historyLimit.title",
  ],
  appearance: [
    "theme.title",
    "settings.appearance.headings.title",
    "settings.appearance.density.title",
    "settings.appearance.pillTone.title",
    "settings.appearance.overlay.title",
    "settings.appearance.overlay.appIcon.label",
    "settings.advanced.overlay.position.title",
  ],
  advanced: [
    "settings.advanced.voiceActivityDetection.title",
    "settings.advanced.vadBackend.title",
    "settings.advanced.lazyStreamClose.label",
    "settings.debug.alwaysOnMicrophone.label",
    "settings.debug.recordingBuffer.title",
  ],
  "advanced/insertion": [
    "settings.advanced.insertion",
    "settings.advanced.pasteMethod.title",
    "settings.advanced.clipboardHandling.title",
    "settings.debug.appendTrailingSpace.label",
    "settings.advanced.autoSubmit.title",
    "settings.debug.pasteDelay.title",
    "settings.debug.pasteDelayAfter.title",
    "settings.debug.reliablePaste.title",
  ],
  about: [
    "settings.about.version.title",
    "settings.about.sourceCode.title",
    "settings.about.whatsNewUpdates.label",
    "settings.debug.updateChecks.label",
    "settings.about.appDataDirectory.title",
    "settings.debug.logDirectory.title",
    "settings.about.acknowledgments.ggml.title",
  ],
};

/** Settings that are no row of their own, or wait for another choice. */
const PAGE_ONLY: Record<string, string[]> = {
  models: [
    "settings.transcription.fallbackTitle",
    "settings.transcription.timeoutTitle",
    "settings.transcription.apiLanguage",
  ],
  weaver: ["settings.weaver.about", "settings.weaver.signature"],
  transforms: [
    "settings.general.shortcut.bindings.polish.name",
    "settings.general.shortcut.bindings.instruct.name",
  ],
  appearance: ["settings.appearance.palette"],
};

const entries = (lists: Record<string, string[]>, pageOnly?: true) =>
  Object.entries(lists).flatMap(([page, titles]) => {
    const [section, sub] = page.split("/") as [SidebarSection, string?];
    const subTitle = sub && titles[0];
    return titles.map(
      (title): SettingEntry => ({ section, sub, title, subTitle, pageOnly }),
    );
  });

export const SETTINGS_INDEX = [...entries(ROWS), ...entries(PAGE_ONLY, true)];

/** Words of a plain text; a dictated query comes with its punctuation. */
const split = (text: string) => text.split(/[^\p{L}\p{N}]+/u).filter(Boolean);

const plain = (text: string) =>
  text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

/** The text explaining a setting sits beside its title, under one of these
 * names. */
const descriptionKeys = (title: string) => [
  title.replace(/\.(title|label|name)$/, ".description"),
  title.replace(/(Title)?$/, "Help"),
];

/** The entries holding every word of `query`, in the language on screen:
 * titles that start with it, then titles with words that do, then the other
 * titles, then the descriptions and page names. */
export function searchSettings(
  query: string,
  all: SettingEntry[],
  pageName: (entry: SettingEntry) => string,
  i18n: i18n,
): SettingEntry[] {
  const words = split(plain(query));
  if (words.length === 0) return [];
  const rank = (entry: SettingEntry) => {
    const title = plain(i18n.t(entry.title));
    const holds = (text: string) => words.every((w) => text.includes(w));
    if (title.startsWith(words.join(" "))) return 0;
    const starts = split(title);
    if (words.every((w) => starts.some((s) => s.startsWith(w)))) return 1;
    if (holds(title)) return 2;
    const about = descriptionKeys(entry.title)
      .filter((key) => key !== entry.title && i18n.exists(key))
      .map((key) => i18n.t(key));
    return holds(plain([title, pageName(entry), ...about].join(" "))) ? 3 : 4;
  };
  return [0, 1, 2, 3].flatMap((r) => all.filter((entry) => rank(entry) === r));
}

/** Gives `el` the focus, though it isn't a control. */
function focusOn(el: HTMLElement) {
  el.tabIndex = -1;
  el.focus({ preventScroll: true });
}

/** With no setting to show: the top of the page. */
export function revealPage(root: HTMLElement) {
  const title = root.querySelector<HTMLElement>("h1") ?? root;
  title.classList.add("outline-none!");
  focusOn(title);
  title.scrollIntoView({ block: "end" });
}

/** Brings the setting titled `title` into view under `root`, unfolded, ringed
 * for a moment and focused: its row, never its control, so a key still held
 * changes nothing. False when it isn't on screen. */
export function revealSetting(root: HTMLElement, title: string): boolean {
  const titled = (css: string) =>
    [...root.querySelectorAll<HTMLElement>(css)].find(
      (el) => el.textContent?.trim() === title,
    );
  const heading = titled(".row-setting h2") ?? titled("h2, h3");
  if (!heading) return false;
  const row = heading.closest<HTMLElement>(".row-setting") ?? heading;
  const folded = row.closest("details");
  if (folded) folded.open = true;
  focusOn(row);
  row.scrollIntoView({ block: "center" });
  row.classList.add("setting-found");
  setTimeout(() => row.classList.remove("setting-found"), 2000);
  return true;
}
