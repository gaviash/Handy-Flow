import { test, expect, type Page } from "@playwright/test";
import { mockTauri } from "./fixtures/tauri-mock";
import type { WeaverState } from "../src/weaver/WeaverPanel";

/** Plan 11: Weaver's panel, with its engine simulated. */
const BASE: WeaverState = {
  turn: 1,
  phase: "listening",
  reason: null,
  app: "Gmail",
  title: "Livraison Zorblax",
  seen: null,
  unread_reply: false,
  request: "",
  text: null,
  remark: "",
  sent: null,
  tab: false,
  no_field: false,
  pasted_at: null,
  can_retry: false,
  ask_consent: null,
};
const READY: Partial<WeaverState> = {
  phase: "ready",
  seen: "conversation",
  request: "dis-lui que jeudi me va",
  text: "Bonjour Bérénice,\n\nJeudi me convient.",
  sent: "<demande>\ndis-lui que jeudi me va\n</demande>",
  tab: true,
};

const open = async (page: Page, settings = {}) => {
  const mock = await mockTauri(page, { label: "weaver", settings });
  await page.setViewportSize({ width: 552, height: 452 });
  await page.goto("/src/weaver/index.html");
  return {
    mock,
    show: (s: Partial<WeaverState> | null) =>
      mock.emit("weaver-state", s && { ...BASE, ...s }),
    sent: async (cmd: string) =>
      (await mock.calls()).filter((c) => c.cmd === cmd).map((c) => c.args),
  };
};
const status = (page: Page) => page.getByRole("status");

test("a turn is followed from listening to pasted", async ({ page }) => {
  const w = await open(page);
  await expect(page.getByRole("region")).toHaveCount(0);
  await w.show({});
  await expect(status(page)).toHaveText("Listening");
  await w.show({ phase: "reading" });
  await expect(status(page)).toHaveText("Reading what you're answering");
  await w.show({
    ...READY,
    phase: "writing",
    text: "Bonjour Béré",
    tab: false,
  });
  await expect(page.getByText("Bonjour Béré")).toBeVisible();
  await expect(page.getByRole("button", { name: "Copy" })).toHaveCount(0);
  await w.show(READY);
  await expect(status(page)).toHaveText("Draft ready");
  await expect(page.getByText("Tab", { exact: true })).toBeVisible();
  await w.show({ ...READY, phase: "pasted", pasted_at: "14:05", tab: false });
  await expect(status(page)).toHaveText("Pasted at 14:05");
  await expect(page.getByText("Tab", { exact: true })).toHaveCount(0);
  await w.show(null);
  await expect(page.getByRole("region")).toHaveCount(0);
});

test("what was read says exactly what was sent", async ({ page }) => {
  const w = await open(page);
  await w.show(READY);
  const seen = page.getByRole("button", { name: "Conversation read" });
  await seen.click();
  await expect(page.getByText("<demande>")).toBeVisible();
  await seen.click();
  await expect(page.getByText("Jeudi me convient.")).toBeVisible();
  for (const [value, label] of [
    ["page", "Page text read"],
    ["field", "Field read"],
    ["selection", "Selection read"],
    ["none", "No context"],
  ] as const) {
    await w.show({ ...READY, seen: value });
    await expect(page.getByRole("button", { name: label })).toBeVisible();
  }
});

test("an unread conversation still gives a draft, and says so", async ({
  page,
}) => {
  const w = await open(page);
  await w.show({ ...READY, seen: "none", unread_reply: true });
  await expect(page.getByText("Jeudi me convient.")).toBeVisible();
  await expect(
    page.getByText(/I couldn't read the conversation/),
  ).toBeVisible();
});

test("copy, retry, close and consent reach the backend", async ({ page }) => {
  const w = await open(page);
  await w.show(READY);
  await page.getByRole("button", { name: "Copy" }).click();
  await expect(status(page)).toHaveText("Copied");
  expect(await w.sent("weaver_copy")).toHaveLength(1);
  await w.show({ ...READY, phase: "failed", reason: "cut", can_retry: true });
  await expect(status(page)).toContainText("stopped before its end");
  await page.getByRole("button", { name: "Try again" }).click();
  expect(await w.sent("weaver_retry")).toHaveLength(1);
  await page.getByRole("button", { name: /close/ }).click();
  expect(await w.sent("weaver_close")).toHaveLength(1);
  await w.show({ ...READY, seen: "none", ask_consent: "Groq" });
  await expect(page.getByText(/to Groq, now and from now on/)).toBeVisible();
  await page.getByRole("button", { name: "Never" }).click();
  expect(await w.sent("weaver_consent")).toEqual([{ allowed: false }]);
});

test("a refusal gives a reason and nothing to retry", async ({ page }) => {
  const w = await open(page);
  await w.show({ phase: "failed", reason: "private" });
  await expect(status(page)).toContainText("password field");
  await expect(page.getByRole("button", { name: "Try again" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Copy" })).toHaveCount(0);
});

test("a draft without a field says where to click", async ({ page }) => {
  const w = await open(page);
  await w.show({ ...READY, tab: false, no_field: true });
  await expect(status(page)).toHaveText(
    "Draft ready. Click where to paste it.",
  );
});

test("a long draft scrolls inside the card, and follows the writing", async ({
  page,
}) => {
  const w = await open(page);
  const text = Array.from(
    { length: 120 },
    (_, i) => `Ligne ${i} du texte.`,
  ).join("\n");
  await w.show({ ...READY, phase: "writing", text, tab: false });
  await expect(page.getByText("Ligne 119 du texte.")).toBeInViewport();
  const card = (await page.getByRole("region").boundingBox())!;
  expect(card.height).toBeLessThan(420.5);
  await page.locator(".weaver-body").evaluate((el) => (el.scrollTop = 0));
  await w.show({
    ...READY,
    phase: "writing",
    text: `${text}\nsuite`,
    tab: false,
  });
  expect(
    await page.locator(".weaver-body").evaluate((el) => el.scrollTop),
  ).toBe(0);
  await expect(page.getByRole("button", { name: /close/ })).toBeInViewport();

  // Back at the end, the writing is followed again.
  await page
    .locator(".weaver-body")
    .evaluate((el) => (el.scrollTop = el.scrollHeight));
  await w.show({
    ...READY,
    phase: "writing",
    text: `${text}\nsuite\n${text}\nfin du texte`,
    tab: false,
  });
  await expect(page.getByText("fin du texte")).toBeInViewport();
});

test("everything stays reachable at 200 % zoom", async ({ page }) => {
  const w = await open(page);
  await page.setViewportSize({ width: 276, height: 226 });
  await w.show({ ...READY, text: "mot ".repeat(300) });
  await expect(page.getByRole("button", { name: /close/ })).toBeInViewport();
  await expect(page.getByRole("button", { name: "Copy" })).toBeInViewport();
  const wide = await page.evaluate(
    () => document.documentElement.scrollWidth - innerWidth,
  );
  expect(wide).toBeLessThanOrEqual(0);
});

test("only the card is painted, and the request stays whole", async ({
  page,
}) => {
  const w = await open(page);
  await w.show({
    ...READY,
    request: "réponds-lui que jeudi me va, ".repeat(8),
    text: "mot ".repeat(600),
    ask_consent: "Groq",
    unread_reply: true,
  });
  await expect(page.getByRole("region")).toBeVisible();
  const painted = await page.evaluate(() =>
    ["html", "body", "#root"].map(
      (s) => getComputedStyle(document.querySelector(s)!).backgroundColor,
    ),
  );
  expect(new Set(painted)).toEqual(new Set(["rgba(0, 0, 0, 0)"]));
  const cut = await page
    .locator(".weaver-request")
    .evaluate((el) => el.scrollHeight - el.clientHeight);
  // Two lines of the request, no less.
  expect(cut).toBeGreaterThan(0);
  const box = (await page.locator(".weaver-request").boundingBox())!;
  expect(box.height).toBeGreaterThanOrEqual(42);
  // Zoomed in with all of it, everything can still be scrolled to.
  await page.setViewportSize({ width: 276, height: 226 });
  await page.getByRole("button", { name: "Never" }).click();
  await page.getByRole("button", { name: /close/ }).click();
  expect(await w.sent("weaver_close")).toHaveLength(1);
});

test("what one turn copied or showed says nothing of the next", async ({
  page,
}) => {
  const w = await open(page);
  await w.show(READY);
  await page.getByRole("button", { name: "Copy" }).click();
  await expect(status(page)).toHaveText("Copied");
  await page.getByRole("button", { name: "Conversation read" }).click();
  await expect(page.getByText("<demande>")).toBeVisible();
  await w.show({ ...READY, turn: 2, sent: "autre" });
  await expect(status(page)).toHaveText("Draft ready");
  await expect(page.getByText("Jeudi me convient.")).toBeVisible();
});
