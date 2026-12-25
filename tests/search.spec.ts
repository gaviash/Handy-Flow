import { test, expect, type Page } from "@playwright/test";
import { mockTauri, type MockOptions } from "./fixtures/tauri-mock";

const nav = (page: Page) => page.getByRole("navigation");
const field = (page: Page) => page.getByRole("searchbox");
const results = (page: Page) => page.getByRole("search").getByRole("listitem");
const found = (page: Page) => page.locator(".setting-found");

async function open(page: Page, opts: MockOptions = {}) {
  await page.emulateMedia({ reducedMotion: "reduce" });
  const backend = await mockTauri(page, opts);
  await page.goto("/");
  await expect(nav(page)).toBeVisible();
  return backend;
}

test("Enter opens the first result and lands on the setting", async ({
  page,
}) => {
  await open(page);
  await field(page).fill("microphone");
  await expect(nav(page)).toHaveCount(0);
  await field(page).press("Enter");
  await expect(found(page).getByRole("heading")).toHaveText("Microphone");
  await expect(found(page)).toBeFocused();
  await expect(found(page)).toBeInViewport();
  // The menu is back, on the page that opened.
  await expect(field(page)).toHaveValue("");
  await expect(
    nav(page).getByRole("button", { name: "General" }),
  ).toHaveAttribute("aria-current", "page");
});

test("accents and capitals don't matter, every word must match", async ({
  page,
}) => {
  await open(page, { settings: { app_language: "fr" } });
  await field(page).fill("DEMARRAGE");
  await expect(results(page).first()).toContainText("démarrage");
  await field(page).fill("theme zzz");
  await expect(results(page)).toHaveCount(0);
  await expect(page.getByRole("search").getByRole("status")).toHaveText(
    "Aucun réglage trouvé",
  );
});

test("a dictated query is found, with its period and apostrophe", async ({
  page,
}) => {
  await open(page, { settings: { app_language: "fr" } });
  await field(page).fill("Microphone.");
  await expect(results(page).first()).toContainText("Microphone");
  await field(page).fill("d’annulation");
  await expect(results(page).first()).toContainText("Raccourci d'Annulation");
});

test("a result with no row of its own leads to the top of its page", async ({
  page,
}) => {
  await open(page);
  await field(page).fill("palette");
  await field(page).press("Enter");
  await expect(
    page.getByRole("heading", { level: 1, name: "Appearance" }),
  ).toBeFocused();
  // A row this user doesn't have: its page's title too.
  await field(page).fill("chinese script");
  await field(page).press("Enter");
  await expect(
    page.getByRole("heading", { level: 1, name: "General" }),
  ).toBeFocused();
  await expect(found(page)).toHaveCount(0);
});

test("in debug mode, Debug is found", async ({ page }) => {
  await open(page, { settings: { debug_mode: true } });
  await field(page).fill("debug");
  await expect(results(page).first()).toHaveText("Debug");
});

test("a word that starts with the query comes before one that holds it", async ({
  page,
}) => {
  await open(page);
  await field(page).fill("text");
  const titles = await results(page)
    .locator("button > span:first-child")
    .allInnerTexts();
  // "Insert text" over "Context".
  expect(titles[0]).toBe("Text insertion");
  expect(titles.indexOf("Insert text")).toBeLessThan(titles.indexOf("Context"));
  expect(titles).toContain("Context");
});

test("a setting on a sub-page opens there, and Back leaves it closed", async ({
  page,
}) => {
  await open(page);
  await field(page).fill("trailing space");
  await expect(results(page).first()).toContainText(
    "Advanced › Text insertion",
  );
  await field(page).press("Enter");
  await expect(found(page).getByRole("heading")).toHaveText(
    "Append Trailing Space",
  );
  await page.getByRole("button", { name: "Advanced" }).last().click();
  await expect(
    page.getByRole("button", { name: /^Text insertion/ }),
  ).toBeFocused();
  // The tab opens on its overview, not where the search had led.
  await nav(page).getByRole("button", { name: "Advanced" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Advanced");
});

test("a setting folded away is unfolded", async ({ page }) => {
  await open(page);
  await field(page).fill("hold threshold");
  await field(page).press("Enter");
  await expect(found(page).getByRole("heading")).toHaveText("Hold Threshold");
  await expect(found(page)).toBeInViewport();
});

test("opening a shortcut never starts recording its keys", async ({ page }) => {
  const backend = await open(page);
  await field(page).fill("dictation shortcut");
  await field(page).press("Enter");
  await expect(found(page)).toBeFocused();
  await page.keyboard.press("Enter");
  await page.waitForTimeout(200);
  const calls = (await backend.calls()).map((c) => c.cmd);
  expect(calls.filter((c) => /recording|suspend|change_|set_/.test(c))).toEqual(
    [],
  );
});

test("the arrows walk the results, Escape brings the menu back", async ({
  page,
}) => {
  await open(page);
  await field(page).fill("mic");
  await field(page).press("ArrowDown");
  await expect(results(page).first().getByRole("button")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(results(page).nth(1).getByRole("button")).toBeFocused();
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("ArrowUp");
  await expect(field(page)).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(nav(page)).toBeVisible();
  await expect(field(page)).toBeFocused();
});

test("Debug is found only in debug mode", async ({ page }) => {
  await open(page);
  await field(page).fill("debug");
  await expect(results(page).getByText("Debug", { exact: true })).toHaveCount(
    0,
  );
});

test("menu, field and results fit the smallest window", async ({ page }) => {
  await page.setViewportSize({ width: 720, height: 600 });
  await open(page, { settings: { app_language: "fr" } });
  const about = nav(page).getByRole("button", { name: "À propos" });
  await expect(about).toBeInViewport({ ratio: 1 });
  await field(page).fill("e");
  const overflow = await page
    .getByRole("search")
    .evaluate((el) => el.scrollWidth - el.clientWidth);
  expect(overflow).toBeLessThanOrEqual(0);
});

// Settings shown only with some hardware or some other choice.
const EVERYTHING: MockOptions = {
  settings: {
    post_process_enabled: true,
    recording_retention_period: "preserve_limit",
    spoken_languages: ["zh", "fr"],
    last_message_in_dictation: true,
  },
  results: {
    get_available_microphones: [{ index: "0", name: "Mic", is_default: true }],
    is_laptop: true,
    get_microphone_channels: 2,
  },
};

test("every setting shown can be found, and opens where it is", async ({
  page,
}) => {
  test.slow();
  await open(page, EVERYTHING);
  const { shown, listed, lost } = await page.evaluate(async () => {
    const wait = () => new Promise((r) => setTimeout(r, 60));
    const all = <T extends HTMLElement>(css: string) => [
      ...document.querySelectorAll<T>(css),
    ];
    const menu = () => all("nav button");
    const cards = () => {
      all<HTMLDetailsElement>("details").forEach((d) => (d.open = true));
      return all("[data-setting-card]");
    };
    const titles = () => {
      all<HTMLDetailsElement>("details").forEach((d) => (d.open = true));
      return all(".row-setting h2").map((h) => h.textContent!.trim());
    };
    const shown = new Set<string>();
    for (let i = 0; i < menu().length; i++) {
      menu()[i].click();
      await wait();
      titles().forEach((x) => shown.add(x));
      const names = cards().map((c) => c.dataset.settingCard!);
      for (let k = 0; k < names.length; k++) {
        shown.add(names[k]);
        cards()[k].click();
        await wait();
        titles().forEach((x) => shown.add(x));
        menu()[i].click();
        await wait();
      }
    }
    // Everything listed: "e" and "a" leave none out in English.
    const input = document.querySelector<HTMLInputElement>("[type=search]")!;
    const type = (text: string) => {
      Object.getOwnPropertyDescriptor(
        HTMLInputElement.prototype,
        "value",
      )!.set!.call(input, text);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    };
    const items = () => all("[role=search] li button");
    const listed = new Set<string>();
    const lost: string[] = [];
    for (const letter of ["e", "a", "i", "o"]) {
      type(letter);
      await wait();
      const count = items().length;
      for (let i = 0; i < count; i++) {
        const title = items()[i].firstElementChild!.textContent!.trim();
        const page = items()[i].dataset.kind === "page";
        if (listed.has(title)) continue;
        listed.add(title);
        items()[i].click();
        const there = () =>
          page ||
          document
            .querySelector(".setting-found")
            ?.textContent?.includes(title) ||
          document.querySelector("h1")?.textContent?.trim() === title;
        await wait();
        for (let n = 0; n < 30 && !there(); n++) await wait();
        if (!there()) lost.push(title);
        type(letter);
        await wait();
      }
    }
    return { shown: [...shown], listed: [...listed], lost };
  });
  expect(shown.length).toBeGreaterThan(80);
  const missing = shown.filter((title) => !listed.includes(title));
  expect({ missing, lost }).toEqual({ missing: [], lost: [] });
});
