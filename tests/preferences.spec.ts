import { test, expect, type Page } from "@playwright/test";
import { mockTauri } from "./fixtures/tauri-mock";

/** Plan 6: the user's written preferences, on the Style rules page. */
const openRules = async (page: Page) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Vocabulary", exact: true }).click();
  await page.getByRole("button", { name: /^Style rules/i }).click();
};

const field = (page: Page) =>
  page.getByRole("textbox", { name: "A preference, in one line" });

const saved = async (mock: Awaited<ReturnType<typeof mockTauri>>) =>
  (await mock.calls())
    .filter((c) => c.cmd === "change_style_preferences")
    .map((c) => (c.args as { preferences: unknown }).preferences);

test("a preference is added, edited and removed with the keyboard", async ({
  page,
}) => {
  const mock = await mockTauri(page);
  await openRules(page);
  await field(page).focus();
  await page.keyboard.type("Tutoyer.");
  await page.keyboard.press("Enter");
  await expect(page.getByText("Tutoyer.", { exact: true })).toBeVisible();
  expect(await saved(mock)).toEqual([[{ text: "Tutoyer.", scope: null }]]);
  // Added: the field is empty again and keeps the focus.
  await expect(field(page)).toHaveValue("");
  await expect(field(page)).toBeFocused();

  await page.getByRole("button", { name: "Edit Tutoyer." }).focus();
  await page.keyboard.press("Enter");
  const edit = page.getByRole("textbox", { name: "Edit the preference" });
  await expect(edit).toBeFocused();
  await page.keyboard.press("Control+A");
  await page.keyboard.type("Vouvoyer.");
  await page.keyboard.press("Enter");
  await expect(page.getByText("Vouvoyer.", { exact: true })).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Edit Vouvoyer." }),
  ).toBeFocused();

  await page.getByRole("button", { name: "Remove Vouvoyer." }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByText("Vouvoyer.", { exact: true })).toHaveCount(0);
  // The last one gone: the focus goes back to the field.
  await expect(field(page)).toBeFocused();
  expect((await saved(mock)).at(-1)).toEqual([]);
});

test("a preference can be kept for one kind of app", async ({ page }) => {
  const mock = await mockTauri(page);
  await openRules(page);
  await page.getByRole("combobox", { name: "Where it applies" }).focus();
  await page.keyboard.type("Email");
  await page.keyboard.press("Enter");
  await field(page).fill("Vouvoyer.");
  await page.keyboard.press("Enter");
  await expect
    .poll(() => saved(mock))
    .toEqual([[{ text: "Vouvoyer.", scope: "email" }]]);
  await expect(page.getByText("Vouvoyer.", { exact: true })).toBeVisible();
});

test("removing a preference moves the focus to the next one", async ({
  page,
}) => {
  await mockTauri(page, {
    settings: {
      style_preferences: [
        { text: "Tutoyer.", scope: null },
        { text: "Pas de tiret long.", scope: "email" },
      ],
    },
  });
  await openRules(page);
  await page.getByRole("button", { name: "Remove Tutoyer." }).focus();
  await page.keyboard.press("Enter");
  await expect(
    page.getByRole("button", { name: "Remove Pas de tiret long." }),
  ).toBeFocused();
  // Its scope is shown under it.
  await expect(page.getByText("Email", { exact: true })).toBeVisible();
});

test("an empty list offers ideas that fill the field", async ({ page }) => {
  const mock = await mockTauri(page);
  await openRules(page);
  await expect(page.getByText("No preference yet. Some ideas:")).toBeVisible();
  await page.getByRole("button", { name: "No long dash" }).click();
  await expect(field(page)).toHaveValue("No long dash");
  await expect(field(page)).toBeFocused();
  // Nothing is saved before the user adds it.
  expect(await saved(mock)).toEqual([]);
});

test("a refused preference says why and stays in the field", async ({
  page,
}) => {
  await mockTauri(page, {
    errors: { change_style_preferences: { index: 0, error: "too_long" } },
  });
  await openRules(page);
  await field(page).fill("Trop long");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("alert")).toHaveText("200 characters at most.");
  await expect(field(page)).toHaveValue("Trop long");
  await expect(field(page)).toHaveAttribute("aria-invalid", "true");
});

test("preferences that can't be saved say so", async ({ page }) => {
  await mockTauri(page, {
    errors: { change_style_preferences: { index: 0, error: "not_saved" } },
  });
  await openRules(page);
  await field(page).fill("Tutoyer.");
  await page.keyboard.press("Enter");
  await expect(
    page.getByText("Couldn't save your preferences").first(),
  ).toBeVisible();
  await expect(field(page)).toHaveValue("Tutoyer.");
});

test("preferences are still there when the page is opened again", async ({
  page,
}) => {
  await mockTauri(page);
  await openRules(page);
  await field(page).fill("Tutoyer.");
  await page.keyboard.press("Enter");
  await expect(page.getByText("Tutoyer.", { exact: true })).toBeVisible();
  await page.reload();
  await openRules(page);
  await expect(page.getByText("Tutoyer.", { exact: true })).toBeVisible();
});

test("Clear All empties the learned rules and keeps the preferences", async ({
  page,
}) => {
  const mock = await mockTauri(page, {
    settings: { style_preferences: [{ text: "Tutoyer.", scope: null }] },
    results: {
      get_style_rules: [
        {
          id: 0,
          rule: "Pas de point final.",
          category: "ai",
          state: "active",
          supports: 3,
        },
      ],
    },
  });
  await page.addInitScript(() => {
    const ipc = (window as any).__TAURI_INTERNALS__;
    const invoke = ipc.invoke;
    ipc.invoke = (cmd: string, args: unknown) =>
      cmd === "plugin:dialog|ask" ? Promise.resolve(true) : invoke(cmd, args);
  });
  await openRules(page);
  await expect(page.getByText("Pas de point final.")).toBeVisible();
  await page.getByRole("button", { name: "Clear All" }).click();
  await expect(page.getByText("Pas de point final.")).toHaveCount(0);
  await expect(page.getByText("Tutoyer.", { exact: true })).toBeVisible();
  expect(await saved(mock)).toEqual([]);
});
