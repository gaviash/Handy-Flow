import { test, expect } from "@playwright/test";
import { mockTauri } from "./fixtures/tauri-mock";

const stats = (words_today: number, more: Record<string, unknown> = {}) => ({
  dictations: 3,
  words: 900,
  since: "2026-11-24",
  pace: null as number | null,
  streak: 1,
  top_apps: [],
  learned_words: 0,
  words_today,
  ...more,
});

test("General counts today's words and the time they saved", async ({
  page,
}) => {
  await mockTauri(page, { results: { get_dictation_stats: stats(1200) } });
  await page.goto("/");
  const counter = page.getByTestId("today-counter");
  // 1200 words: 30 min typing at 40 wpm, 8 min speaking at 150 wpm.
  await expect(counter).toContainText("1,200");
  await expect(counter).toContainText("22 min");
  await expect(counter).toContainText("Words dictated today");
});

test("the counter rolls up live when a dictation lands", async ({ page }) => {
  const mock = await mockTauri(page, {
    results: { get_dictation_stats: stats(10) },
  });
  await page.goto("/");
  const counter = page.getByTestId("today-counter");
  await expect(counter).toContainText("10");
  await page.evaluate((next) => {
    // Next stats call returns more words, as after a real dictation.
    const ipc = (window as any).__TAURI_INTERNALS__;
    const invoke = ipc.invoke;
    ipc.invoke = (cmd: string, args: unknown) =>
      cmd === "get_dictation_stats" ? Promise.resolve(next) : invoke(cmd, args);
  }, stats(60));
  await mock.emit("history-update-payload", { action: "added", entry: {} });
  await expect(counter).toContainText("60");
});

test("no dictation today shows a quiet line", async ({ page }) => {
  await mockTauri(page, { results: { get_dictation_stats: stats(0) } });
  await page.goto("/");
  await expect(page.getByText("Nothing dictated yet today.")).toBeVisible();
});

test("the time saved uses the user's own pace once it is measured", async ({
  page,
}) => {
  await mockTauri(page, {
    results: { get_dictation_stats: stats(1200, { pace: 200 }) },
  });
  await page.goto("/");
  const counter = page.getByTestId("today-counter");
  // 30 min typing, 6 min speaking at 200 wpm.
  await expect(counter).toContainText("24 min");
  // The estimate is explained to the keyboard too.
  await counter.getByRole("button").focus();
  await expect(page.getByText(/speaking at 200/).first()).toBeVisible();
});

test("speaking slower than typing never shows a negative time", async ({
  page,
}) => {
  await mockTauri(page, {
    results: { get_dictation_stats: stats(1200, { pace: 20 }) },
  });
  await page.goto("/");
  await expect(
    page.getByTestId("today-counter").locator(".today-figure"),
  ).toHaveText(["1,200", "0 min"]);
});

const allStats = async (
  page: import("@playwright/test").Page,
  more: Record<string, unknown>,
  settings: Record<string, unknown> = {},
) => {
  await mockTauri(page, {
    settings,
    results: { get_dictation_stats: stats(10, more) },
  });
  await page.goto("/");
  await page
    .getByRole("button", { name: /^(Statistics|Statistiques)$/ })
    .click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(
    /^(Statistics|Statistiques)$/,
  );
  return page.getByTestId("dictation-stats");
};

test("a button on General opens the statistics since the first day", async ({
  page,
}) => {
  const box = await allStats(page, {
    dictations: 1955,
    words: 47226,
    pace: 172,
    streak: 5,
    learned_words: 312,
    top_apps: [["Code", 40]],
  });
  await expect(box.locator(".today-figure")).toHaveText([
    "47,226",
    "15.1 hr",
    "172",
    "5",
  ]);
  await expect(box).toContainText(
    "1,955 dictations since November 24, 2026 · 312 learned words",
  );
  await expect(box).toContainText("Code (40)");
});

test("a pace not measured yet and a single day are left out", async ({
  page,
}) => {
  const box = await allStats(page, {});
  await expect(box.locator(".today-figure")).toHaveCount(2);
});

test("no dictation yet: the page says so", async ({ page }) => {
  const box = await allStats(page, { dictations: 0, words: 0, since: null });
  await expect(page.getByText("Nothing dictated yet.")).toBeVisible();
  await expect(box).toHaveCount(0);
});

test("the statistics stay up to date, and Back returns to their button", async ({
  page,
}) => {
  const mock = await mockTauri(page, {
    results: { get_dictation_stats: stats(0) },
  });
  await page.goto("/");
  // There even on a day without a dictation.
  await expect(page.getByText("Nothing dictated yet today.")).toBeVisible();
  const button = page.getByRole("button", { name: "Statistics" });
  await button.click();
  const box = page.getByTestId("dictation-stats");
  await expect(box).toContainText("900");
  await page.evaluate(
    (next) => {
      const ipc = (window as any).__TAURI_INTERNALS__;
      const invoke = ipc.invoke;
      ipc.invoke = (cmd: string, args: unknown) =>
        cmd === "get_dictation_stats"
          ? Promise.resolve(next)
          : invoke(cmd, args);
    },
    stats(60, { words: 960 }),
  );
  await mock.emit("history-update-payload", { action: "added", entry: {} });
  await expect(box).toContainText("960");
  await page
    .locator(".animate-rise")
    .getByRole("button", { name: "General" })
    .click();
  await expect(button).toBeFocused();
});

test("History keeps to its list", async ({ page }) => {
  await mockTauri(page, { results: { get_dictation_stats: stats(10) } });
  await page.goto("/");
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "History" })
    .click();
  await expect(page.getByText(/^No transcriptions yet/)).toBeVisible();
  await expect(page.getByTestId("dictation-stats")).toHaveCount(0);
});

test("the figures fit the smallest window, in French", async ({ page }) => {
  await page.setViewportSize({ width: 720, height: 600 });
  const box = await allStats(
    page,
    { words: 1234567, pace: 172, streak: 128, dictations: 45000 },
    { app_language: "fr" },
  );
  await expect(box).toContainText("Jours de suite");
  const inside = await box.evaluate((el) => {
    const right = el.getBoundingClientRect().right;
    return [...el.querySelectorAll("div, p")].every(
      (child) => child.getBoundingClientRect().right <= right + 1,
    );
  });
  expect(inside).toBe(true);
});
