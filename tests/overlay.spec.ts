import { test, expect } from "@playwright/test";
import { mockTauri } from "./fixtures/tauri-mock";
import { DEFAULT_APPEARANCE } from "../src/lib/utils/appearance";

test("recording Pill has a label and Wave keeps Cancel inside the pill", async ({
  page,
}) => {
  const backend = await mockTauri(page, { label: "recording_overlay" });
  await page.goto("/src/overlay/index.html");
  await expect
    .poll(async () =>
      (await backend.calls()).some((c) => c.cmd === "get_app_settings"),
    )
    .toBe(true);
  await backend.emit("show-overlay", "recording");
  await expect(page.locator(".ov-stage")).toHaveClass(/show/);
  await backend.emit("appearance-changed", {
    ...DEFAULT_APPEARANCE,
    overlay_show_label: false,
  });
  const card = await page.locator(".scard").boundingBox();
  const cancel = await page
    .getByRole("button", { name: "Cancel" })
    .boundingBox();
  const dot = await page.locator(".sdot").boundingBox();
  expect(
    Math.abs(cancel!.y + cancel!.height / 2 - (dot!.y + dot!.height / 2)),
  ).toBeLessThan(1);
  expect(cancel!.y + cancel!.height).toBeLessThanOrEqual(
    card!.y + card!.height,
  );
  await backend.emit("appearance-changed", DEFAULT_APPEARANCE);
  await expect(page.locator(".slisten-label")).toBeVisible();
  await expect(page.locator(".swave i")).toHaveCount(9);
});

test("recolors live and hides only the label in Wave", async ({ page }) => {
  const backend = await mockTauri(page, { label: "recording_overlay" });
  await page.goto("/src/overlay/index.html");
  await expect
    .poll(async () =>
      (await backend.calls()).some((c) => c.cmd === "get_app_settings"),
    )
    .toBe(true);
  await backend.emit("show-overlay", "transcribing");
  await expect(page.locator(".swork-label")).toBeVisible();
  await backend.emit("appearance-changed", {
    ...DEFAULT_APPEARANCE,
    palette: "lime",
    overlay_show_label: false,
  });
  await expect(page.locator("html")).toHaveAttribute("data-palette", "lime");
  await expect(page.locator(".scard")).toHaveCSS(
    "background-color",
    "rgb(20, 22, 17)",
  );
  await expect(page.locator(".swork-label")).toBeHidden();
  await expect(page.locator(".scard")).toHaveAttribute(
    "aria-label",
    "Transcribing...",
  );
  await expect(page.getByRole("button", { name: "Cancel" })).toBeVisible();
});

for (const palette of ["rose", "sauge", "contraste"])
  for (const state of ["recording", "transcribing", "processing"]) {
    test(`${state} in ${palette}`, async ({ page }) => {
      const backend = await mockTauri(page, {
        label: "recording_overlay",
        settings: { palette, theme: "light" },
      });
      await page.setViewportSize({ width: 420, height: 140 });
      await page.emulateMedia({ reducedMotion: "reduce" });
      await page.goto("/src/overlay/index.html");
      await expect
        .poll(async () =>
          (await backend.calls()).some((c) => c.cmd === "get_app_settings"),
        )
        .toBe(true);
      await backend.emit("show-overlay", state);
      await expect(page.locator(".ov-stage")).toHaveClass(/show/);
      if (state === "recording") {
        await backend.emit("recording-ready", null);
        await expect(page.locator(".sdot")).toHaveClass(/ready/);
      }
      await expect(page).toHaveScreenshot(`overlay-${state}-${palette}.png`);
    });
  }

test("pill tone follows appearance and confirms a successful paste without motion", async ({
  page,
}) => {
  const backend = await mockTauri(page, {
    label: "recording_overlay",
    settings: { pill_tone: "expressive" },
  });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/src/overlay/index.html");
  await expect(page.locator("html")).toHaveAttribute(
    "data-pill-tone",
    "expressive",
  );
  await backend.emit("show-overlay", "transcribing");
  await expect(page.locator(".swork-label")).toBeVisible();
  await backend.emit("show-overlay", "pasted");
  await expect(page.getByText("Pasted", { exact: true })).toBeVisible();
  await expect(page.locator(".scard")).toHaveCSS("animation-name", "none");
  await backend.emit("appearance-changed", {
    ...DEFAULT_APPEARANCE,
    pill_tone: "discreet",
  });
  await expect(page.locator("html")).toHaveAttribute(
    "data-pill-tone",
    "discreet",
  );
});

test("a hidden or interrupted dictation does not confirm a paste", async ({
  page,
}) => {
  const backend = await mockTauri(page, { label: "recording_overlay" });
  await page.goto("/src/overlay/index.html");
  await backend.emit("show-overlay", "transcribing");
  await expect(page.locator(".swork-label")).toBeVisible();
  await backend.emit("hide-overlay", null);
  await expect(page.getByText("Pasted", { exact: true })).toHaveCount(0);
  await backend.emit("overlay-notice", {
    code: "PasteFailed",
    level: "error",
    source: "dictation",
    detail: null,
  });
  await backend.emit("show-overlay", "notice");
  await expect(page.locator(".snotice .nlabel")).toBeVisible();
  await expect(page.getByText("Pasted", { exact: true })).toHaveCount(0);
});

test("live success keeps the same panel and transcript", async ({ page }) => {
  const backend = await mockTauri(page, {
    label: "recording_overlay",
    settings: { pill_tone: "expressive" },
  });
  await page.goto("/src/overlay/index.html");
  await backend.emit("show-overlay", "streaming");
  await expect(page.locator(".scard")).toBeVisible();
  await backend.emit("stream-text-event", {
    committed: "Hello there",
    tentative: "",
  });
  await expect(page.locator(".scard")).toHaveClass(/open/);
  await page
    .locator(".scard")
    .evaluate((el) => ((el as HTMLElement).dataset.original = "yes"));
  await backend.emit("show-overlay", "pasted");
  await expect(page.getByText("Pasted", { exact: true })).toBeVisible();
  await expect(page.locator(".scard")).toHaveAttribute("data-original", "yes");
  await expect(page.getByText("Hello there")).toBeVisible();
});

test("confirmation animates and reduced motion disables expressive transitions", async ({
  page,
}) => {
  const backend = await mockTauri(page, {
    label: "recording_overlay",
    settings: { pill_tone: "discreet" },
  });
  await page.goto("/src/overlay/index.html");
  await backend.emit("show-overlay", "pasted");
  await expect(page.locator(".pasted-check")).toHaveCSS(
    "animation-name",
    "check-pop",
  );
  await backend.emit("appearance-changed", {
    ...DEFAULT_APPEARANCE,
    pill_tone: "expressive",
  });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(page.locator(".scard")).toHaveCSS("transition-duration", "0s");
  await expect(page.locator(".pasted-check")).toHaveCSS(
    "animation-name",
    "none",
  );
});

test("a compact processing state after live stays compact on success", async ({
  page,
}) => {
  const backend = await mockTauri(page, { label: "recording_overlay" });
  await page.goto("/src/overlay/index.html");
  await backend.emit("show-overlay", "streaming");
  await expect(page.locator(".scard")).toBeVisible();
  await backend.emit("show-overlay", "processing");
  await expect(page.locator(".scard")).toHaveClass(/compact/);
  await backend.emit("show-overlay", "pasted");
  await expect(page.getByText("Pasted", { exact: true })).toBeVisible();
  await expect(page.locator(".scard")).toHaveClass(/compact/);
});

// Plan 2 (W3): the destination app's icon in place of the dot.
const CHROME = {
  name: "Chrome",
  icon: {
    width: 2,
    height: 2,
    rgba_base64: btoa("\xff\x00\x00\xff".repeat(4)),
  },
};

async function recordingPill(
  page: import("@playwright/test").Page,
  settings: Record<string, unknown> = {},
) {
  const backend = await mockTauri(page, {
    label: "recording_overlay",
    settings,
  });
  await page.goto("/src/overlay/index.html");
  await expect
    .poll(async () =>
      (await backend.calls()).some((c) => c.cmd === "get_app_settings"),
    )
    .toBe(true);
  await backend.emit("show-overlay", "recording");
  await expect(page.locator(".ov-stage")).toHaveClass(/show/);
  return backend;
}

test("the app icon replaces the dot, with the mic dot in its corner", async ({
  page,
}) => {
  const backend = await recordingPill(page);
  await backend.emit("dictation-target", CHROME);
  const icon = page.locator(".sapp-icon");
  await expect(icon).toBeVisible();
  await expect(icon).toHaveAttribute("aria-hidden", "true");
  const box = (await icon.boundingBox())!;
  expect(Math.round(box.width)).toBe(18);
  expect(Math.round(box.height)).toBe(18);
  const dot = (await page.locator(".sdot").boundingBox())!;
  expect(dot.x + dot.width / 2).toBeGreaterThan(box.x + box.width / 2);
  expect(dot.y + dot.height / 2).toBeGreaterThan(box.y + box.height / 2);
  await expect(
    page.getByRole("group", { name: "Dictating into Chrome" }),
  ).toBeVisible();
  // Not ready yet: a hollow dot at full strength, not a faded one.
  await expect(page.locator(".sdot")).toHaveCSS("opacity", "1");
});

test("without an icon the dot stays", async ({ page }) => {
  const backend = await recordingPill(page);
  await backend.emit("dictation-target", { name: "Notepad", icon: null });
  await expect(page.locator(".sapp-icon")).toHaveCount(0);
  await expect(page.locator(".sdot")).toBeVisible();
});

test("the icon setting turned off brings the dot back", async ({ page }) => {
  const backend = await recordingPill(page);
  await backend.emit("dictation-target", CHROME);
  await backend.emit("appearance-changed", {
    ...DEFAULT_APPEARANCE,
    overlay_app_icon: false,
  });
  await expect(page.locator(".sapp-icon")).toBeHidden();
  await expect(page.locator(".sdot")).toBeVisible();
  await expect(page.locator(".scard")).toHaveAttribute(
    "aria-label",
    "Listening",
  );
});

test("a new dictation never shows the last one's icon", async ({ page }) => {
  const backend = await recordingPill(page);
  await backend.emit("dictation-target", CHROME);
  await expect(page.locator(".sapp-icon")).toBeVisible();
  await backend.emit("hide-overlay", null);
  await backend.emit("show-overlay", "recording");
  await expect(page.locator(".sapp-icon")).toHaveCount(0);
});

test("the icon stays off when the setting is off at start", async ({
  page,
}) => {
  const backend = await recordingPill(page, { overlay_app_icon: false });
  await backend.emit("dictation-target", CHROME);
  await expect(page.locator(".sapp-icon")).toBeHidden();
  await expect(page.getByRole("group", { name: "Listening" })).toBeVisible();
});

const noSound = (page: import("@playwright/test").Page) =>
  page.locator(".srow.active").getByRole("alert");

for (const [language, text] of [
  ["en", "Mic is silent"],
  ["fr", "Micro muet"],
])
  test(`the pill says when no sound comes in, until it does (${language})`, async ({
    page,
  }) => {
    const backend = await recordingPill(page, { app_language: language });
    await backend.emit("recording-ready", null);
    await expect(page.locator(".swave")).toBeVisible();
    await backend.emit("no-sound", true);
    await expect(noSound(page)).toHaveText(text);
    await expect(page.locator(".swave")).toHaveCount(0);
    // The whole text shows, inside the pill, and Cancel stays.
    await expect
      .poll(() =>
        noSound(page)
          .locator("span")
          .evaluate((el) => el.scrollWidth - el.clientWidth),
      )
      .toBeLessThanOrEqual(0);
    await expect(page.locator(".srow.active .sx")).toBeVisible();
    await backend.emit("no-sound", false);
    await expect(noSound(page)).toHaveCount(0);
    await expect(page.locator(".swave")).toBeVisible();
  });

test("no sound is said even when the pill hides its label", async ({
  page,
}) => {
  const backend = await recordingPill(page, { overlay_show_label: false });
  await backend.emit("no-sound", true);
  await expect(noSound(page).locator("span")).toBeVisible();
});

test("a new dictation does not start with the last one's no sound", async ({
  page,
}) => {
  const backend = await recordingPill(page);
  await backend.emit("no-sound", true);
  await expect(noSound(page)).toBeVisible();
  await backend.emit("show-overlay", "transcribing");
  await expect(noSound(page)).toHaveCount(0);
  await backend.emit("show-overlay", "recording");
  await expect(page.locator(".swave")).toBeVisible();
  await expect(noSound(page)).toHaveCount(0);
});

test("Live says no sound too, and keeps the transcript", async ({ page }) => {
  const backend = await recordingPill(page);
  await backend.emit("show-overlay", "streaming");
  await backend.emit("no-sound", true);
  await expect(noSound(page)).toHaveText("Mic is silent");
  await backend.emit("stream-text-event", {
    committed: "Hello there",
    tentative: "",
  });
  await expect(page.getByText("Hello there")).toBeVisible();
  await expect(noSound(page)).toBeVisible();
});
