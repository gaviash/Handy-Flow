import { test, expect, type Page } from "@playwright/test";
import { mockTauri } from "./fixtures/tauri-mock";

/** Plan 11: Weaver's settings, on the Transformations page. */
const open = async (page: Page, options = {}) => {
  const mock = await mockTauri(page, options);
  await page.goto("/");
  await page
    .getByRole("button", { name: "Transformations", exact: true })
    .click();
  return async (cmd: string) =>
    (await mock.calls()).filter((c) => c.cmd === cmd).map((c) => c.args);
};
const ADA = { about: "Ada, project manager", signature: "Ada" };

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

test("reading the conversation is a switch, off until allowed", async ({
  page,
}) => {
  const sent = await open(page);
  const toggle = page.getByRole("checkbox", {
    name: "Read the conversation you are answering",
  });
  await expect(toggle).not.toBeChecked();
  await toggle.click({ force: true });
  expect(await sent("weaver_consent")).toEqual([{ allowed: true }]);
});
