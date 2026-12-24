import { test, expect, type Page } from "@playwright/test";
import { mockTauri } from "./fixtures/tauri-mock";

/** Plan 9: the question about conversations, and the recognized sites. */
const QUESTION = "Let Handy Flow read the last message you received?";
const SITES = [
  { key: "chat.exemple.com", content: "work_chat", by: "ai" },
  { key: "app:zorbchat", content: "personal_chat", by: "user" },
];
const open = async (page: Page, options = {}) => {
  const mock = await mockTauri(page, options);
  await page.goto("/");
  await page.getByRole("button", { name: "Context", exact: true }).click();
  return async (cmd: string) =>
    (await mock.calls()).filter((c) => c.cmd === cmd).map((c) => c.args);
};

test("the question is answered once, then a switch", async ({ page }) => {
  const sent = await open(page);
  await expect(page.getByRole("heading", { name: QUESTION })).toBeVisible();
  await page.getByRole("button", { name: "Yes, read it" }).click();
  await expect(page.getByRole("heading", { name: QUESTION })).toHaveCount(0);
  const toggle = page.getByRole("checkbox", {
    name: "Read the last message received",
  });
  await expect(toggle).toBeChecked();
  await toggle.click({ force: true });
  await expect(toggle).not.toBeChecked();
  expect(await sent("change_last_message_setting")).toEqual([
    { allowed: true },
    { allowed: false },
  ]);
});

test("no stays no", async ({ page }) => {
  const sent = await open(page);
  await page.getByRole("button", { name: "No", exact: true }).click();
  await expect(page.getByRole("heading", { name: QUESTION })).toHaveCount(0);
  expect(await sent("change_last_message_setting")).toEqual([
    { allowed: false },
  ]);
});

test("nothing is asked when nothing can be sent", async ({ page }) => {
  await open(page, { settings: { context_send_enabled: false } });
  await expect(page.getByText("Excluded Apps").first()).toHaveCount(0);
  await expect(page.getByRole("heading", { name: QUESTION })).toHaveCount(0);
});

test("a recognized site can be corrected and removed", async ({ page }) => {
  const sent = await open(page, { results: { get_sites: SITES } });
  await page
    .getByRole("button", { name: /^Recognized sites and apps/ })
    .click();
  const site = page.getByRole("group", { name: "chat.exemple.com" });
  await site.getByRole("button", { name: "Work chat" }).click();
  await page.getByText("Document", { exact: true }).last().click();
  expect(await sent("set_site_kind")).toEqual([
    { key: "chat.exemple.com", content: "document" },
  ]);
  await page.getByRole("button", { name: "Remove zorbchat" }).click();
  expect(await sent("forget_site")).toEqual([{ key: "app:zorbchat" }]);
});

test("a change that isn't saved says so", async ({ page }) => {
  await open(page, {
    results: { get_sites: SITES },
    errors: { forget_site: "disk full" },
  });
  await page
    .getByRole("button", { name: /^Recognized sites and apps/ })
    .click();
  await page.getByRole("button", { name: "Remove zorbchat" }).click();
  await expect(
    page.getByText("This change wasn't saved").first(),
  ).toBeVisible();
  await expect(page.getByRole("group", { name: "zorbchat" })).toBeVisible();
});

test("without a site yet, the page says when one appears", async ({ page }) => {
  await open(page);
  await page
    .getByRole("button", { name: /^Recognized sites and apps/ })
    .click();
  await expect(page.getByText(/None yet/)).toBeVisible();
});

test("a dictation in a chat points at the question", async ({ page }) => {
  const mock = await mockTauri(page);
  await page.goto("/");
  await mock.emit("conversation-choice", null);
  await page.getByRole("button", { name: "Choose" }).first().click();
  await expect(page.getByRole("heading", { name: QUESTION })).toBeVisible();
});
