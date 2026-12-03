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

  // Back through the scope, to the row's Remove then Edit.
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Shift+Tab");
  await expect(
    page.getByRole("button", { name: "Remove Tutoyer." }),
  ).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await expect(
    page.getByRole("button", { name: "Edit Tutoyer." }),
  ).toBeFocused();
  await page.keyboard.press("Enter");
  const edit = page.getByRole("textbox", { name: "Edit the preference" });
  await expect(edit).toBeFocused();
  // Cancel gives the focus back to Edit.
  await page.getByRole("button", { name: "Cancel" }).click();
  await expect(
    page.getByRole("button", { name: "Edit Tutoyer." }),
  ).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(edit).toBeFocused();
  await page.keyboard.press("Control+A");
  await page.keyboard.type("Vouvoyer.");
  await page.keyboard.press("Enter");
  await expect(page.getByText("Vouvoyer.", { exact: true })).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Edit Vouvoyer." }),
  ).toBeFocused();

  await page.keyboard.press("Tab");
  await expect(
    page.getByRole("button", { name: "Remove Vouvoyer." }),
  ).toBeFocused();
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

test("two quick adds keep both preferences", async ({ page }) => {
  // The settings answer late: the list must not come from a stale copy.
  const mock = await mockTauri(page, { delays: { get_app_settings: 1500 } });
  await openRules(page);
  await field(page).fill("Tutoyer.");
  await page.keyboard.press("Enter");
  // B is typed as soon as A is saved, before any re-read could answer.
  await expect.poll(async () => (await saved(mock)).length).toBe(1);
  await field(page).fill("Pas de tiret long.");
  await page.keyboard.press("Enter");
  await expect.poll(async () => (await saved(mock)).length).toBe(2);
  expect((await saved(mock)).at(-1)).toEqual([
    { text: "Tutoyer.", scope: null },
    { text: "Pas de tiret long.", scope: null },
  ]);
});

test("while one preference is edited, the others stay as they are", async ({
  page,
}) => {
  await mockTauri(page, {
    settings: {
      style_preferences: [
        { text: "A.", scope: null },
        { text: "B.", scope: null },
        { text: "C.", scope: null },
      ],
    },
  });
  await openRules(page);
  await page.getByRole("button", { name: "Edit B." }).click();
  await expect(page.getByRole("button", { name: "Remove A." })).toBeDisabled();
  await expect(page.getByRole("button", { name: "Edit C." })).toBeDisabled();
});

test("an edit can change where a preference applies", async ({ page }) => {
  const mock = await mockTauri(page, {
    settings: { style_preferences: [{ text: "Vouvoyer.", scope: null }] },
  });
  await openRules(page);
  await page.getByRole("button", { name: "Edit Vouvoyer." }).click();
  await page
    .getByRole("combobox", { name: "Where it applies" })
    .first()
    .focus();
  await page.keyboard.type("Email");
  await page.keyboard.press("Enter");
  await page.getByRole("button", { name: "Save" }).click();
  await expect
    .poll(() => saved(mock))
    .toEqual([[{ text: "Vouvoyer.", scope: "email" }]]);
});

test("a refusal gives the focus back to the field", async ({ page }) => {
  await mockTauri(page, {
    errors: { change_style_preferences: { index: 0, error: "too_long" } },
    delays: { change_style_preferences: 300 },
  });
  await openRules(page);
  await field(page).fill("Trop long");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("alert")).toHaveText("200 characters at most.");
  await expect(field(page)).toBeFocused();
});

test("a re-read that answers late doesn't bring the old list back", async ({
  page,
}) => {
  const mock = await mockTauri(page, { delays: { get_app_settings: 1500 } });
  await openRules(page);
  // The backend asks for a re-read (a model loads), then A is added
  // before that re-read answers with the list it read: empty.
  await mock.emit("model-state-changed", {});
  await field(page).fill("Tutoyer.");
  await page.keyboard.press("Enter");
  await expect.poll(async () => (await saved(mock)).length).toBe(1);
  await page.waitForTimeout(2000);
  await expect(page.getByText("Tutoyer.", { exact: true })).toBeVisible();
  await field(page).fill("Pas de tiret long.");
  await page.keyboard.press("Enter");
  await expect.poll(async () => (await saved(mock)).length).toBe(2);
  expect((await saved(mock)).at(-1)).toEqual([
    { text: "Tutoyer.", scope: null },
    { text: "Pas de tiret long.", scope: null },
  ]);
});

test("Cancel waits for the save to answer", async ({ page }) => {
  await mockTauri(page, {
    settings: { style_preferences: [{ text: "Tutoyer.", scope: null }] },
    delays: { change_style_preferences: 500 },
  });
  await openRules(page);
  await page.getByRole("button", { name: "Edit Tutoyer." }).click();
  await page
    .getByRole("textbox", { name: "Edit the preference" })
    .fill("Vouvoyer.");
  await page.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("button", { name: "Cancel" })).toBeDisabled();
});

test("the list shown is the one Rust kept, trimmed", async ({ page }) => {
  await mockTauri(page);
  await openRules(page);
  await field(page).fill("  Tutoyer.\u0085 ");
  await page.keyboard.press("Enter");
  await page.getByRole("button", { name: "Edit Tutoyer." }).click();
  await expect(
    page.getByRole("textbox", { name: "Edit the preference" }),
  ).toHaveValue("Tutoyer.");
});

test("a save still running blocks the page opened again", async ({ page }) => {
  await mockTauri(page, { delays: { change_style_preferences: 2000 } });
  await openRules(page);
  await field(page).fill("Tutoyer.");
  await page.keyboard.press("Enter");
  // Away and back before the answer: a second add would overwrite the first.
  await page.getByRole("button", { name: "General", exact: true }).click();
  await page.getByRole("button", { name: "Vocabulary", exact: true }).click();
  await page.getByRole("button", { name: /^Style rules/i }).click();
  await expect(field(page)).toBeDisabled();
});

test("ideas wait for a save to answer", async ({ page }) => {
  await mockTauri(page, { delays: { change_style_preferences: 1000 } });
  await openRules(page);
  await field(page).fill("Tutoyer.");
  await page.keyboard.press("Enter");
  // A click now would fill the field, then the answer would empty it.
  await expect(
    page.getByRole("button", { name: "No long dash" }),
  ).toBeDisabled();
});
