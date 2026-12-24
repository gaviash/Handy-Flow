import { test, expect, type Page } from "@playwright/test";
import { mockTauri } from "./fixtures/tauri-mock";

/** Plan 11: Weaver's own page, in the menu. */
const open = async (page: Page, options = {}) => {
  const mock = await mockTauri(page, options);
  await page.goto("/");
  await page.getByRole("button", { name: "Weaver", exact: true }).click();
  return async (cmd: string) =>
    (await mock.calls()).filter((c) => c.cmd === cmd).map((c) => c.args);
};
const ADA = { about: "Ada, project manager", signature: "Ada" };

test("Weaver has a page of its own, no longer among the transformations", async ({
  page,
}) => {
  await open(page);
  await expect(
    page.getByRole("heading", { name: "Weaver", level: 1 }),
  ).toBeVisible();
  await expect(page.getByText("Ctrl + Alt + W")).toBeVisible();
  await page
    .getByRole("button", { name: "Transformations", exact: true })
    .click();
  await expect(
    page.getByRole("heading", { name: "Transformations", level: 1 }),
  ).toBeVisible();
  await expect(page.getByRole("textbox", { name: /^About me/ })).toHaveCount(0);
});

test("keys of another shortcut are refused, with its name", async ({
  page,
}) => {
  await open(page, {
    settings: { keyboard_implementation: "tauri" },
    errors: { change_binding: "in_use:transcribe" },
  });
  await page.getByText("Ctrl + Alt + W").click();
  await page.keyboard.press("Control+Shift+Space");
  await expect(
    page.getByText(/These keys already belong to/).first(),
  ).toBeVisible();
  await expect(page.getByText("Ctrl + Alt + W")).toBeVisible();
});

test("a refused shortcut leaves a transformation without keys", async ({
  page,
}) => {
  await open(page, {
    settings: {
      keyboard_implementation: "tauri",
      transforms: [{ name: "Plus court", instruction: "Make it shorter." }],
    },
    errors: { change_binding: "in_use:transcribe" },
  });
  await page
    .getByRole("button", { name: "Transformations", exact: true })
    .click();
  await page.getByRole("button", { name: /Plus court/ }).click();
  const keys = page.getByRole("button", {
    name: "Transformation 1",
    exact: true,
  });
  const before = await keys.innerText();
  await keys.click();
  await page.keyboard.press("Control+Shift+K");
  await expect(
    page.getByText(/These keys already belong to/).first(),
  ).toBeVisible();
  await expect(keys).toHaveText(before);
});

test("a reset to keys in use says so too", async ({ page }) => {
  await open(page, { errors: { reset_binding: "in_use:transcribe" } });
  await page
    .getByRole("button", { name: /^Reset/ })
    .first()
    .click();
  await expect(
    page.getByText(/These keys already belong to/).first(),
  ).toBeVisible();
});

test("without a model, the page leads to Models", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "Open Models" }).click();
  await expect(
    page.getByRole("heading", { name: "Models", level: 1 }),
  ).toBeVisible();
});

test("who I am is saved, and shown again", async ({ page }) => {
  const sent = await open(page, {
    results: {
      get_profile: { about: "Ada", signature: "" },
      save_profile: ADA,
    },
  });
  const about = page.getByRole("textbox", { name: /^About me/ });
  await expect(about).toHaveValue("Ada");
  const save = page.getByRole("button", { name: "Save", exact: true });
  await expect(save).toBeDisabled();
  await about.fill("Ada, project manager ");
  await page.getByRole("textbox", { name: /^Email signature/ }).fill("Ada");
  await save.click();
  await expect(page.getByText("Saved", { exact: true })).toBeVisible();
  await expect(about).toHaveValue(ADA.about);
  expect(await sent("save_profile")).toEqual([
    { profile: { about: "Ada, project manager ", signature: "Ada" } },
  ]);
});

test("a failed save keeps the text and says so", async ({ page }) => {
  await open(page, { errors: { save_profile: "disk full" } });
  const about = page.getByRole("textbox", { name: /^About me/ });
  await about.fill("Ada");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByText(/Not saved/)).toBeVisible();
  await expect(about).toHaveValue("Ada");
});

test("reading the screen is a switch, off until allowed", async ({ page }) => {
  const sent = await open(page);
  const toggle = page.getByRole("checkbox", {
    name: "Read what is on screen while you speak",
  });
  await expect(toggle).not.toBeChecked();
  await toggle.click({ force: true });
  expect(await sent("weaver_consent")).toEqual([{ allowed: true }]);
});

test("the full log is off until asked for", async ({ page }) => {
  const sent = await open(page);
  const toggle = page.getByRole("checkbox", { name: "Full log" });
  await expect(toggle).not.toBeChecked();
  await toggle.click({ force: true });
  expect(await sent("change_weaver_journal_setting")).toEqual([
    { enabled: true },
  ]);
});
