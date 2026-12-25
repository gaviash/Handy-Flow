import { PostProcessingSettings } from "@/components/settings/post-processing/PostProcessingSettings";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useState,
  useRef,
  type ReactNode,
} from "react";
import { useTranslation } from "react-i18next";
import { prefersReducedMotion } from "@/lib/utils/motion";
import { platform } from "@tauri-apps/plugin-os";
import {
  checkAccessibilityPermission,
  checkMicrophonePermission,
} from "tauri-plugin-macos-permissions-api";
import "./App.css";
import SecureInputWarning from "./components/SecureInputWarning";
import Footer from "./components/footer";
import { OnboardingFlow } from "./components/onboarding/OnboardingFlow";
import ModelMigration from "./components/onboarding/ModelMigration";
import {
  ReplaceModel,
  ReturningPermissions,
} from "./components/onboarding/StandaloneScreens";
import {
  clearOnboardingProgress,
  type OnboardingStep as OnboardingPreviewStep,
} from "./components/onboarding/onboardingStore";
import {
  DebugSettings,
  ModelsSettings,
  VocabularySettings,
  TransformsPage,
  WeaverPage,
} from "./components/settings";
import { FirstSubPage } from "./components/ui/SubPage";
import {
  revealPage,
  revealSetting,
  type SettingEntry,
} from "@/lib/settingsIndex";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { FileDropOverlay } from "./components/FileDropOverlay";
import { Sidebar, SidebarSection, SECTIONS_CONFIG } from "./components/Sidebar";
import { WhatsNewGate } from "./components/whats-new";
import { useSettings } from "./hooks/useSettings";
import { useSettingsStore } from "./stores/settingsStore";
import { commands, type LearnedNews } from "@/bindings";
import { listen } from "@tauri-apps/api/event";
import { notify, useNoticeStore } from "@/stores/noticeStore";
import { deleteRetiredModel } from "@/lib/models/retired";
import { NoticePanel } from "@/components/notices/NoticePanel";
import { getLanguageDirection, initializeRTL } from "@/lib/utils/rtl";

// flow is first-run onboarding; the rest are single screens for returning users.
type OnboardingStep =
  | "flow"
  | "permissions"
  | "migration"
  | "replaceModel"
  | "done";

/** Pages that draw their own title (and sub-page titles). */
const PAGES_WITH_OWN_TITLE: SidebarSection[] = [
  "general",
  "appearance",
  "about",
  "models",
  "postprocessing",
  "weaver",
  "transforms",
  "vocabulary",
  "context",
  "advanced",
  "history",
];

const renderSettingsContent = (
  section: SidebarSection,
  onPreviewOnboarding: (step: OnboardingPreviewStep) => void,
  onRunOnboarding: () => void,
  onRunModelMigration: () => void,
  onSectionChange: (section: SidebarSection) => void,
) => {
  if (section === "models") {
    return (
      <ModelsSettings
        onChangeLanguages={() => onSectionChange("general")}
        onShowReformulation={() => onSectionChange("postprocessing")}
      />
    );
  }
  if (section === "postprocessing") {
    return (
      <PostProcessingSettings onShowModels={() => onSectionChange("models")} />
    );
  }
  if (section === "weaver")
    return <WeaverPage onShowModels={() => onSectionChange("models")} />;
  if (section === "transforms")
    return <TransformsPage onShowModels={() => onSectionChange("models")} />;
  if (section === "vocabulary") {
    return (
      <VocabularySettings onShowModels={() => onSectionChange("models")} />
    );
  }
  if (section === "debug") {
    return (
      <DebugSettings
        onPreviewOnboarding={onPreviewOnboarding}
        onRunOnboarding={onRunOnboarding}
        onRunModelMigration={onRunModelMigration}
      />
    );
  }

  const ActiveComponent =
    SECTIONS_CONFIG[section]?.component || SECTIONS_CONFIG.general.component;
  return <ActiveComponent />;
};

function App() {
  const { t, i18n } = useTranslation();
  const [onboardingStep, setOnboardingStep] = useState<OnboardingStep | null>(
    null,
  );
  const [onboardingPreview, setOnboardingPreview] =
    useState<OnboardingPreviewStep | null>(null);
  // Set when a returning user's selected model is a retired (ONNX) model that
  // is still on disk: they must update it before the app can transcribe.
  const [migrationModelId, setMigrationModelId] = useState<string | null>(null);
  const [currentSection, setCurrentSection] =
    useState<SidebarSection>("general");
  // Bumped by each sidebar click, so the active tab reopens on its overview.
  const [visit, setVisit] = useState(0);
  // The setting the search leads to; none once the user goes elsewhere.
  const [target, setTarget] = useState<SettingEntry | null>(null);
  const goTo = useCallback((section: SidebarSection) => {
    setTarget(null);
    setCurrentSection(section);
  }, []);
  const showHistory = useCallback(() => goTo("history"), [goTo]);
  const { settings, updateSetting } = useSettings();
  // A section that is not enabled (Debug outside debug mode) is not shown.
  const section = SECTIONS_CONFIG[currentSection].enabled(settings)
    ? currentSection
    : "general";
  const direction = getLanguageDirection(i18n.language);
  const refreshAudioDevices = useSettingsStore(
    (state) => state.refreshAudioDevices,
  );
  const refreshOutputDevices = useSettingsStore(
    (state) => state.refreshOutputDevices,
  );
  const hasCompletedPostOnboardingInit = useRef(false);
  const settingsScrollRef = useRef<HTMLDivElement>(null);
  // Reset the scroll position whenever the active section changes.
  useLayoutEffect(() => {
    settingsScrollRef.current?.scrollTo({ top: 0 });
  }, [currentSection]);

  useEffect(() => {
    checkOnboardingStatus();
  }, []);

  // Back from the tray: the page settles in again, a touch slower than a
  // section change, so the window feels woken rather than just uncovered.
  const pageRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const unlisten = listen("main-window-shown", () => {
      if (prefersReducedMotion()) return;
      pageRef.current?.animate(
        [
          { opacity: 0, translate: "0 10px", filter: "blur(2px)" },
          { opacity: 1, translate: "0 0", filter: "blur(0)" },
        ],
        { duration: 420, easing: "cubic-bezier(0.22, 1, 0.36, 1)" },
      );
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  // Once its page is there, show the setting the search leads to, or the page
  // when it has no row. A page may still be reading what it shows: look again
  // for a moment.
  useEffect(() => {
    if (!target) return;
    let timer: ReturnType<typeof setTimeout>;
    let tries = target.pageOnly ? 0 : 20;
    const look = () => {
      const page = pageRef.current;
      if (!page) return;
      if (target.pageOnly || !revealSetting(page, t(target.title))) {
        if (tries-- > 0) {
          timer = setTimeout(look, 50);
          return;
        }
        revealPage(page);
      }
      // Done: nothing later, such as a new language, leads there again.
      setTarget(null);
    };
    const frame = requestAnimationFrame(look);
    return () => {
      cancelAnimationFrame(frame);
      clearTimeout(timer);
    };
  }, [target, t]);

  // Plan 9: the question about conversations waits on the Context page. Local,
  // so it never takes the place of a dictation's own notice.
  useEffect(() => {
    const unlisten = listen("conversation-choice", () =>
      notify({
        key: "conversation-choice",
        level: "info",
        title: t("settings.context.conversation.question"),
        action: {
          label: t("settings.context.conversation.choose"),
          onClick: () => goTo("context"),
        },
      }),
    );
    return () => void unlisten.then((f) => f());
  }, [t, goTo]);

  // Handy Adaptive (F95): learned words, grouped, with an undo.
  useEffect(() => {
    const unlisten = listen<LearnedNews[]>("learned-words", ({ payload }) => {
      // What is left to undo: the words in one call (one correction off each),
      // each rule in its own. A retry redoes only what failed.
      const words = payload.filter((n) => n.kind !== "rule");
      let left: (() => Promise<{ status: string }>)[] = [
        ...(words.length > 0 ? [() => commands.removeLearnedNews(words)] : []),
        ...payload.flatMap((n) =>
          n.kind === "rule" ? [() => commands.deleteStyleRule(n.id)] : [],
        ),
      ];
      let undoing = false;
      const action = {
        label: t("settings.postProcessing.learning.undo"),
        // Undo exactly what was announced: a form, not its whole word.
        onClick: async () => {
          if (undoing) return;
          undoing = true;
          const results = await Promise.all(
            left.map((undo) =>
              undo().catch(() => ({ status: "error" as const })),
            ),
          );
          left = left.filter((_, i) => results[i].status !== "ok");
          undoing = false;
          // Done: this announcement goes, not a newer one shown meanwhile.
          const store = useNoticeStore.getState();
          const shown = store.local.find((n) => n.id === "learned-words");
          if (left.length === 0 && shown?.action === action)
            store.clearLocal("learned-words");
        },
      };
      notify({
        title: t("settings.postProcessing.learning.notice", {
          terms: payload
            .map((n) => (n.kind === "rule" ? n.rule : n.term))
            .join(", "),
        }),
        level: "info",
        key: "learned-words",
        action,
      });
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, [t]);

  // Initialize RTL direction when language changes
  useEffect(() => {
    initializeRTL(i18n.language);
  }, [i18n.language]);

  // Initialize Enigo, shortcuts, and refresh audio devices when main app loads
  useEffect(() => {
    if (onboardingStep === "done" && !hasCompletedPostOnboardingInit.current) {
      hasCompletedPostOnboardingInit.current = true;
      Promise.all([
        commands.initializeEnigo(),
        commands.initializeShortcuts(),
      ]).catch((e) => {
        console.warn("Failed to initialize:", e);
      });
      refreshAudioDevices();
      refreshOutputDevices();
    }
  }, [onboardingStep, refreshAudioDevices, refreshOutputDevices]);

  // Handle keyboard shortcuts for debug mode toggle
  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      // Check for Ctrl+Shift+D (Windows/Linux) or Cmd+Shift+D (macOS)
      const isDebugShortcut =
        event.shiftKey &&
        event.key.toLowerCase() === "d" &&
        (event.ctrlKey || event.metaKey);

      if (isDebugShortcut) {
        event.preventDefault();
        const currentDebugMode = settings?.debug_mode ?? false;
        updateSetting("debug_mode", !currentDebugMode);
      }
    };

    // Add event listener when component mounts
    document.addEventListener("keydown", handleKeyDown);

    // Cleanup event listener when component unmounts
    return () => {
      document.removeEventListener("keydown", handleKeyDown);
    };
  }, [settings?.debug_mode, updateSetting]);

  const revealMainWindowForPermissions = async () => {
    try {
      await commands.showMainWindowCommand();
    } catch (e) {
      console.warn("Failed to show main window for permission onboarding:", e);
    }
  };

  const getMigrationModelId = async (
    selectedModel: string,
  ): Promise<string | null> => {
    const retired = await commands.getRetiredModels();
    return retired.some((m) => m.id === selectedModel) ? selectedModel : null;
  };

  // Returning users land in the app unless their model needs updating. The
  // window may start hidden, so bring it forward for the update screen.
  const finishReturningUser = async (retiredModelId: string | null) => {
    if (retiredModelId) {
      await revealMainWindowForPermissions();
      setOnboardingStep("migration");
    } else {
      setOnboardingStep("done");
    }
  };

  const checkOnboardingStatus = async () => {
    try {
      const settingsResult = await commands.getAppSettings();
      const hasCompletedOnboarding =
        settingsResult.status === "ok" &&
        settingsResult.data.onboarding_completed === true;
      const currentPlatform = platform();

      if (hasCompletedOnboarding) {
        // Returning user - check if they need to grant permissions first
        const retiredModelId = await getMigrationModelId(
          settingsResult.data.selected_model ?? "",
        );
        setMigrationModelId(retiredModelId);

        if (currentPlatform === "macos") {
          try {
            const [hasAccessibility, hasMicrophone] = await Promise.all([
              checkAccessibilityPermission(),
              checkMicrophonePermission(),
            ]);
            if (!hasAccessibility || !hasMicrophone) {
              await revealMainWindowForPermissions();
              setOnboardingStep("permissions");
              return;
            }
          } catch (e) {
            console.warn("Failed to check macOS permissions:", e);
            // If we can't check, proceed to main app and let them fix it there
          }
        }

        if (currentPlatform === "windows") {
          try {
            const microphoneStatus =
              await commands.getWindowsMicrophonePermissionStatus();
            if (
              microphoneStatus.supported &&
              microphoneStatus.overall_access === "denied"
            ) {
              await revealMainWindowForPermissions();
              setOnboardingStep("permissions");
              return;
            }
          } catch (e) {
            console.warn("Failed to check Windows microphone permissions:", e);
            // If we can't check, proceed to main app and let them fix it there
          }
        }

        await finishReturningUser(retiredModelId);
      } else {
        // New user - start full onboarding
        setOnboardingStep("flow");
      }
    } catch (error) {
      console.error("Failed to check onboarding status:", error);
      setOnboardingStep("flow");
    }
  };

  // Debug: the real onboarding from Welcome, for testing it end to end.
  const runOnboarding = () => {
    clearOnboardingProgress();
    setOnboardingStep("flow");
  };

  // Debug: the real model migration screen. It leads with the selected model
  // if that's retired, otherwise with the first retired model on disk.
  const runModelMigration = async () => {
    const retired = await commands.getRetiredModels();
    if (retired.length === 0) {
      console.info("Model migration: no old-format models on disk");
      return;
    }
    const selected = settings?.selected_model;
    setMigrationModelId(
      retired.find((m) => m.id === selected)?.id ?? retired[0].id,
    );
    setOnboardingStep("migration");
  };

  const handleModelSelected = async () => {
    // Reached when the user picks a different model instead of updating.
    for (const model of await commands.getRetiredModels()) {
      await deleteRetiredModel(model.id);
    }
    setOnboardingStep("done");
  };

  // Still checking onboarding status
  if (onboardingStep === null) {
    return null;
  }

  // Select the content for the current step. NoticePanel is rendered once,
  // beside this node, so errors surface on every step, including onboarding.
  let content: ReactNode;
  if (onboardingPreview) {
    // Previews render in the same top-level slot as real onboarding, inert:
    // no prompts, downloads or setting writes.
    content = (
      <>
        <OnboardingFlow
          preview
          previewStep={onboardingPreview}
          onComplete={() => setOnboardingPreview(null)}
        />
        <button
          type="button"
          onClick={() => setOnboardingPreview(null)}
          className="fixed top-4 end-4 z-50 rounded-lg border border-line bg-background px-4 py-2 text-sm font-medium text-text shadow-lg hover:bg-logo-primary/20 cursor-pointer"
        >
          {t("settings.debug.onboardingPreview.exitButton")}
        </button>
      </>
    );
  } else if (onboardingStep === "flow") {
    content = <OnboardingFlow onComplete={() => setOnboardingStep("done")} />;
  } else if (onboardingStep === "permissions") {
    content = (
      <ReturningPermissions
        onComplete={() => finishReturningUser(migrationModelId)}
      />
    );
  } else if (onboardingStep === "migration" && migrationModelId) {
    content = (
      <ModelMigration
        inUseModelId={migrationModelId}
        onComplete={() => setOnboardingStep("done")}
        onChooseAnother={() => setOnboardingStep("replaceModel")}
      />
    );
  } else if (onboardingStep === "replaceModel") {
    content = (
      <ReplaceModel
        onBack={() => setOnboardingStep("migration")}
        onComplete={handleModelSelected}
      />
    );
  } else {
    content = (
      <div
        dir={direction}
        className="h-screen flex flex-col select-none cursor-default"
      >
        <ErrorBoundary context="What's New">
          <WhatsNewGate />
        </ErrorBoundary>
        {/* Main content area that takes remaining space */}
        <div className="flex-1 flex overflow-hidden">
          <Sidebar
            activeSection={section}
            onSectionChange={(section) => {
              setVisit((n) => n + 1);
              goTo(section);
            }}
            onSettingOpen={(entry) => {
              setVisit((n) => n + 1);
              setTarget(entry);
              setCurrentSection(entry.section);
            }}
          />
          {/* Scrollable content area */}
          <div className="flex-1 flex flex-col overflow-hidden">
            <div ref={settingsScrollRef} className="flex-1 overflow-y-auto">
              <div
                key={`${section}-${visit}`}
                ref={pageRef}
                className="flex flex-col items-center p-4 gap-4 animate-rise"
              >
                {!PAGES_WITH_OWN_TITLE.includes(section) && (
                  <h1 className="page-title max-w-3xl w-full mx-auto">
                    {t(SECTIONS_CONFIG[section].labelKey)}
                  </h1>
                )}
                <SecureInputWarning />
                <FirstSubPage.Provider value={target?.sub ?? null}>
                  {renderSettingsContent(
                    section,
                    setOnboardingPreview,
                    runOnboarding,
                    runModelMigration,
                    goTo,
                  )}
                </FirstSubPage.Provider>
              </div>
            </div>
          </div>
        </div>
        {/* Fixed footer at bottom */}
        <Footer
          onShowHistory={showHistory}
          onShowModels={() => goTo("models")}
        />
        <FileDropOverlay onDropped={showHistory} />
      </div>
    );
  }

  return (
    <>
      {content}
      <NoticePanel />
    </>
  );
}

export default App;
