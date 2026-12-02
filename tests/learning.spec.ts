import { test, expect } from "@playwright/test";
import { mockTauri } from "./fixtures/tauri-mock";

/** Opens Vocabulary, then the card whose title starts with `card`, if any
 * (the validator sits on the page itself). */
const openLearning = async (
  page: import("@playwright/test").Page,
  card?: string,
) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Vocabulary", exact: true }).click();
  if (card)
    await page
      .getByRole("button", { name: new RegExp(`^${card}`, "i") })
      .click();
};

test("undo removes only what was announced", async ({ page }) => {
  const mock = await mockTauri(page);
  await page.goto("/");
  await mock.emit("learned-words", [
    { kind: "form", term: "Qwen", heard: "Quinn" },
    { kind: "rule", id: 3, rule: "Pas de point final." },
  ]);
  await expect(
    page.getByText(/Learned: Qwen, Pas de point final\./).first(),
  ).toBeVisible();
  await page.getByRole("button", { name: "Undo" }).click();
  await expect
    .poll(async () => (await mock.calls()).map((c) => c.cmd))
    .toEqual(
      expect.arrayContaining(["remove_learned_news", "delete_style_rule"]),
    );
  const calls = await mock.calls();
  expect(calls.map((c) => c.cmd)).not.toContain("delete_learned_word");
  // One call for the words: one correction comes off each.
  expect(calls.find((c) => c.cmd === "remove_learned_news")?.args).toEqual({
    news: [{ kind: "form", term: "Qwen", heard: "Quinn" }],
  });
  // Undoing a rule refuses it, by its id.
  expect(calls.find((c) => c.cmd === "delete_style_rule")?.args).toEqual({
    id: 3,
  });
});

test("style rules have their own Clear All", async ({ page }) => {
  const mock = await mockTauri(page, {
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
  // Tauri's ask() dialog: the user confirms.
  await page.addInitScript(() => {
    const ipc = (window as any).__TAURI_INTERNALS__;
    const invoke = ipc.invoke;
    ipc.invoke = (cmd: string, args: unknown) =>
      cmd === "plugin:dialog|ask" ? Promise.resolve(true) : invoke(cmd, args);
  });
  await openLearning(page, "Style rules");
  const clear = page.getByRole("button", { name: "Clear All" });
  await clear.scrollIntoViewIfNeeded();
  await clear.click();
  await expect
    .poll(async () => (await mock.calls()).map((c) => c.cmd))
    .toContain("clear_style_rules");
  expect((await mock.calls()).map((c) => c.cmd)).not.toContain(
    "clear_learned_words",
  );
});

const STYLE_RULES = [
  {
    id: 0,
    rule: "Vouvoyer.",
    category: "email",
    state: "active",
    supports: 3,
  },
  {
    id: 1,
    rule: "Écrire « puis » plutôt que « et ensuite ».",
    category: "ai",
    state: "pending",
    supports: 1,
  },
  { id: 2, rule: "Tutoyer.", category: "ai", state: "kept", supports: 0 },
];

test("style rules are listed by category, with their state", async ({
  page,
}) => {
  await mockTauri(page, { results: { get_style_rules: STYLE_RULES } });
  await openLearning(page, "Style rules");
  const email = page.getByRole("list", { name: "Email" });
  const ai = page.getByRole("list", { name: "AI and code" });
  await expect(email.getByRole("listitem")).toHaveCount(1);
  await expect(ai.getByRole("listitem")).toHaveCount(2);
  await expect(page.getByRole("list", { name: "Document" })).toHaveCount(0);
  const vouvoyer = email.getByRole("listitem");
  await expect(vouvoyer).toContainText("Active");
  await expect(vouvoyer).toContainText("Supported by 3 dictations");
  const puis = ai.getByRole("listitem").first();
  await expect(puis).toContainText("Pending");
  await expect(puis).toContainText("Supported by 1 dictation");
  await expect(ai.getByRole("listitem").nth(1)).toContainText("Kept by you");
  await expect(ai.getByRole("listitem").nth(1)).not.toContainText("Supported");
  // A kept rule has nothing more to keep.
  await expect(page.getByRole("button", { name: "Keep Tutoyer." })).toHaveCount(
    0,
  );
});

test("Keep and Remove act on one rule, by its id", async ({ page }) => {
  const mock = await mockTauri(page, {
    results: { get_style_rules: STYLE_RULES },
  });
  await openLearning(page, "Style rules");
  await page.getByRole("button", { name: "Keep Vouvoyer." }).click();
  await page.getByRole("button", { name: "Remove Vouvoyer." }).click();
  await expect
    .poll(async () =>
      (await mock.calls())
        .filter((c) => c.cmd.endsWith("_style_rule"))
        .map((c) => [c.cmd, c.args]),
    )
    .toEqual([
      ["keep_style_rule", { id: 0 }],
      ["delete_style_rule", { id: 0 }],
    ]);
  // The focus goes on to the next rule, never lost on the page.
  await expect(
    page.getByRole("button", {
      name: "Remove Écrire « puis » plutôt que « et ensuite ».",
    }),
  ).toBeFocused();
});

test("Keep leaves the focus on the rule's Remove", async ({ page }) => {
  await mockTauri(page, { results: { get_style_rules: STYLE_RULES } });
  await openLearning(page, "Style rules");
  await page.getByRole("button", { name: "Keep Vouvoyer." }).click();
  await expect(
    page.getByRole("button", { name: "Remove Vouvoyer." }),
  ).toBeFocused();
});

test("removing the last rule leaves the focus in the block", async ({
  page,
}) => {
  await mockTauri(page, {
    results: { get_style_rules: [STYLE_RULES[0]] },
  });
  // Once removed, the rule is gone from the next read.
  await holdStyleReads(page);
  await openLearning(page, "Style rules");
  await page.getByRole("button", { name: "Remove Vouvoyer." }).click();
  await expect(page.getByText("No rule yet.")).toBeVisible();
  // The block inside the "Style Rules" group, which stays on the page.
  await expect(
    page
      .getByRole("group", { name: "Style Rules" })
      .locator('[tabindex="-1"]', { hasText: "No rule yet." }),
  ).toBeFocused();
});

/** Holds `get_style_rules` while `window.__hold` is set: each held read waits
 * in `window.__held` for `ok()` (the rules as they were when it was asked,
 * rule 0 gone once removed) or `fail()`. */
const holdStyleReads = (page: import("@playwright/test").Page, hold = false) =>
  page.addInitScript((hold) => {
    const w = window as any;
    w.__hold = hold;
    w.__held = [];
    let removed = false;
    const wrap = (ipc: any) => {
      const invoke = ipc.invoke;
      ipc.invoke = (cmd: string, args: unknown) => {
        if (cmd === "delete_style_rule") removed = true;
        if (cmd !== "get_style_rules") return invoke(cmd, args);
        const gone = removed;
        const answer = invoke(cmd, args).then((r: { id: number }[]) =>
          gone ? r.filter((x) => x.id !== 0) : r,
        );
        if (!w.__hold) return answer;
        return new Promise((resolve, reject) =>
          w.__held.push({
            ok: () => answer.then(resolve),
            fail: () => reject("locked"),
          }),
        );
      };
    };
    // Init scripts run in no set order: wrap the mock whenever it is set.
    if (w.__TAURI_INTERNALS__) wrap(w.__TAURI_INTERNALS__);
    else {
      let ipc: unknown;
      Object.defineProperty(w, "__TAURI_INTERNALS__", {
        configurable: true,
        get: () => ipc,
        set: (v) => {
          ipc = v;
          wrap(v);
        },
      });
    }
  }, hold);

const heldReads = (page: import("@playwright/test").Page) =>
  page.evaluate(() => (window as any).__held.length);

test("a read answered late never brings back a removed rule", async ({
  page,
}) => {
  const mock = await mockTauri(page, {
    results: { get_style_rules: STYLE_RULES },
  });
  await holdStyleReads(page);
  await openLearning(page, "Style rules");
  const vouvoyer = page.getByRole("button", { name: "Remove Vouvoyer." });
  await expect(vouvoyer).toBeVisible();
  // A read asked before the removal…
  await page.evaluate(() => ((window as any).__hold = true));
  await mock.emit("learning-changed", null);
  await expect.poll(() => heldReads(page)).toBeGreaterThan(0);
  await page.evaluate(() => ((window as any).__hold = false));
  await vouvoyer.click();
  const next = page.getByRole("button", {
    name: "Remove Écrire « puis » plutôt que « et ensuite ».",
  });
  await expect(next).toBeFocused();
  // …answered after it.
  await page.evaluate(async () => {
    (window as any).__held.forEach((h: { ok: () => void }) => h.ok());
    await new Promise((r) => setTimeout(r, 200));
  });
  await expect(vouvoyer).toHaveCount(0);
  await expect(next).toBeFocused();
});

test("a read failing late doesn't take the focus a removal waits for", async ({
  page,
}) => {
  const mock = await mockTauri(page, {
    results: { get_style_rules: STYLE_RULES },
  });
  await holdStyleReads(page);
  await openLearning(page, "Style rules");
  const vouvoyer = page.getByRole("button", { name: "Remove Vouvoyer." });
  await expect(vouvoyer).toBeVisible();
  await page.evaluate(() => ((window as any).__hold = true));
  await mock.emit("learning-changed", null);
  await expect.poll(() => heldReads(page)).toBeGreaterThan(0);
  // Every listener has asked (React may mount twice in development).
  await page.waitForTimeout(200);
  const older = await heldReads(page);
  await vouvoyer.click();
  await expect.poll(() => heldReads(page)).toBeGreaterThan(older);
  // The older reads fail first, then the removal's read comes back.
  await page.evaluate(async (older) => {
    const held = (window as any).__held;
    held.slice(0, older).forEach((h: { fail: () => void }) => h.fail());
    await new Promise((r) => setTimeout(r, 200));
    held.slice(older).forEach((h: { ok: () => void }) => h.ok());
  }, older);
  await expect(
    page.getByRole("button", {
      name: "Remove Écrire « puis » plutôt que « et ensuite ».",
    }),
  ).toBeFocused();
});

test("a removal shows even when a later read never answers", async ({
  page,
}) => {
  const mock = await mockTauri(page, {
    results: { get_style_rules: STYLE_RULES },
  });
  await holdStyleReads(page);
  await openLearning(page, "Style rules");
  const vouvoyer = page.getByRole("button", { name: "Remove Vouvoyer." });
  await expect(vouvoyer).toBeVisible();
  await page.evaluate(() => ((window as any).__hold = true));
  await vouvoyer.click();
  await expect.poll(() => heldReads(page)).toBeGreaterThan(0);
  const mine = await heldReads(page);
  // A read asked after the removal's, which never answers.
  await mock.emit("learning-changed", null);
  await expect.poll(() => heldReads(page)).toBeGreaterThan(mine);
  await page.evaluate(
    (mine) =>
      (window as any).__held
        .slice(0, mine)
        .forEach((h: { ok: () => void }) => h.ok()),
    mine,
  );
  await expect(vouvoyer).toHaveCount(0);
  await expect(
    page.getByRole("button", {
      name: "Remove Écrire « puis » plutôt que « et ensuite ».",
    }),
  ).toBeFocused();
});

test("a later read failing first doesn't hide a removal", async ({ page }) => {
  const mock = await mockTauri(page, {
    results: { get_style_rules: STYLE_RULES },
  });
  await holdStyleReads(page);
  await openLearning(page, "Style rules");
  const vouvoyer = page.getByRole("button", { name: "Remove Vouvoyer." });
  await expect(vouvoyer).toBeVisible();
  await page.evaluate(() => ((window as any).__hold = true));
  await vouvoyer.click();
  await expect.poll(() => heldReads(page)).toBeGreaterThan(0);
  const mine = await heldReads(page);
  await mock.emit("learning-changed", null);
  await expect.poll(() => heldReads(page)).toBeGreaterThan(mine);
  // The event's read fails, then the removal's read comes back.
  await page.evaluate(async (mine) => {
    const held = (window as any).__held;
    held.slice(mine).forEach((h: { fail: () => void }) => h.fail());
    await new Promise((r) => setTimeout(r, 200));
    held.slice(0, mine).forEach((h: { ok: () => void }) => h.ok());
  }, mine);
  await expect(vouvoyer).toHaveCount(0);
  await expect(
    page.getByRole("button", {
      name: "Remove Écrire « puis » plutôt que « et ensuite ».",
    }),
  ).toBeFocused();
});

/** Removes Vouvoyer with its read held, then has a later read asked: both
 * are held, the removal's first. */
const removeWithALaterRead = async (
  page: import("@playwright/test").Page,
  mock: Awaited<ReturnType<typeof mockTauri>>,
) => {
  const vouvoyer = page.getByRole("button", { name: "Remove Vouvoyer." });
  await expect(vouvoyer).toBeVisible();
  await page.evaluate(() => ((window as any).__hold = true));
  await vouvoyer.click();
  await expect.poll(() => heldReads(page)).toBeGreaterThan(0);
  const mine = await heldReads(page);
  await mock.emit("learning-changed", null);
  await expect.poll(() => heldReads(page)).toBeGreaterThan(mine);
  return mine;
};

test("a removal moves the focus even when a later read fails with it", async ({
  page,
}) => {
  const mock = await mockTauri(page, {
    results: { get_style_rules: STYLE_RULES },
  });
  await holdStyleReads(page);
  await openLearning(page, "Style rules");
  const mine = await removeWithALaterRead(page, mock);
  // Both settle before React draws again.
  await page.evaluate((mine) => {
    const held = (window as any).__held;
    held.slice(0, mine).forEach((h: { ok: () => void }) => h.ok());
    held.slice(mine).forEach((h: { fail: () => void }) => h.fail());
  }, mine);
  await expect(
    page.getByRole("button", { name: "Remove Vouvoyer." }),
  ).toHaveCount(0);
  await expect(
    page.getByRole("button", {
      name: "Remove Écrire « puis » plutôt que « et ensuite ».",
    }),
  ).toBeFocused();
});

test("a removal whose read fails gives up the focus, whatever comes next", async ({
  page,
}) => {
  const mock = await mockTauri(page, {
    results: { get_style_rules: STYLE_RULES },
  });
  await holdStyleReads(page);
  await openLearning(page, "Style rules");
  const mine = await removeWithALaterRead(page, mock);
  await page.evaluate((mine) => {
    const held = (window as any).__held;
    held.slice(0, mine).forEach((h: { fail: () => void }) => h.fail());
    held.slice(mine).forEach((h: { ok: () => void }) => h.ok());
  }, mine);
  // The later read's list shows; the focus stays where the user left it.
  await expect(
    page.getByRole("button", { name: "Remove Vouvoyer." }),
  ).toHaveCount(0);
  await page.waitForTimeout(300);
  await expect(
    page.getByRole("button", {
      name: "Remove Écrire « puis » plutôt que « et ensuite ».",
    }),
  ).not.toBeFocused();
});

test("an older read answered last doesn't undo a newer one", async ({
  page,
}) => {
  const mock = await mockTauri(page, {
    results: { get_style_rules: STYLE_RULES },
  });
  await holdStyleReads(page);
  await openLearning(page, "Style rules");
  const vouvoyer = page.getByRole("button", { name: "Remove Vouvoyer." });
  await expect(vouvoyer).toBeVisible();
  await page.evaluate(() => ((window as any).__hold = true));
  await mock.emit("learning-changed", null);
  await expect.poll(() => heldReads(page)).toBeGreaterThan(0);
  await page.waitForTimeout(200);
  const older = await heldReads(page);
  // A change made elsewhere (the judge, Undo), then its own read.
  await page.evaluate(() =>
    (window as any).__TAURI_INTERNALS__.invoke("delete_style_rule", { id: 0 }),
  );
  await mock.emit("learning-changed", null);
  await expect.poll(() => heldReads(page)).toBeGreaterThan(older);
  await page.evaluate(async (older) => {
    const held = (window as any).__held;
    held.slice(older).forEach((h: { ok: () => void }) => h.ok());
    await new Promise((r) => setTimeout(r, 200));
    held.slice(0, older).forEach((h: { ok: () => void }) => h.ok());
    await new Promise((r) => setTimeout(r, 200));
  }, older);
  await expect(vouvoyer).toHaveCount(0);
});

test("style rules not read yet are not shown as none", async ({ page }) => {
  await mockTauri(page, { results: { get_style_rules: [] } });
  await holdStyleReads(page, true);
  await openLearning(page, "Style rules");
  // Shown, but empty while its read is pending.
  await expect(page.getByRole("group", { name: "Style Rules" })).toBeAttached();
  await expect(page.getByText("No rule yet.")).toHaveCount(0);
  await page.evaluate(() =>
    (window as any).__held.forEach((h: { ok: () => void }) => h.ok()),
  );
  await expect(page.getByText("No rule yet.")).toBeVisible();
});

test("style rules that can't be read are not shown as none", async ({
  page,
}) => {
  await mockTauri(page, { errors: { get_style_rules: "locked" } });
  await openLearning(page, "Style rules");
  await expect(page.getByText("Couldn't read the style rules")).toBeVisible();
  await expect(page.getByText("No rule yet.")).toHaveCount(0);
});

test("a rule that can't be removed says so and stays", async ({ page }) => {
  await mockTauri(page, {
    results: { get_style_rules: STYLE_RULES },
    errors: { delete_style_rule: "disk full" },
  });
  await openLearning(page, "Style rules");
  await page.getByRole("button", { name: "Remove Vouvoyer." }).click();
  await expect(
    page.getByText(/Couldn.t save the change to this rule/).first(),
  ).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Remove Vouvoyer." }),
  ).toBeVisible();
});

test("a failed export says so", async ({ page }) => {
  await mockTauri(page);
  await page.addInitScript(() => {
    const ipc = (window as any).__TAURI_INTERNALS__;
    const invoke = ipc.invoke;
    ipc.invoke = (cmd: string, args: unknown) =>
      cmd === "plugin:dialog|save"
        ? Promise.resolve("C:/nope/words.json")
        : cmd === "export_learned_words"
          ? Promise.reject("access denied")
          : invoke(cmd, args);
  });
  await openLearning(page, "Words");
  const exportButton = page.getByRole("button", { name: "Export all (JSON)" });
  await exportButton.scrollIntoViewIfNeeded();
  await exportButton.click();
  await expect(
    page.getByText("Couldn't export what Handy Flow learned.").first(),
  ).toBeVisible();
});

function status(
  problem: string | null = null,
  automatic = false,
  provider_label = "Groq",
) {
  return {
    feature: "LearningValidator",
    provider_label,
    model: "gpt-oss",
    automatic,
    problem,
    reasoning: "Medium",
    model_reasons: true,
  };
}

test("the validator shows the effective provider and model", async ({
  page,
}) => {
  await mockTauri(page, {
    results: { get_feature_statuses: [status(null, false, "OpenAI")] },
  });
  await openLearning(page);
  await expect(page.getByText(/Uses OpenAI · gpt-oss/)).toBeVisible();
});

test("without a usable model the validator decides locally", async ({
  page,
}) => {
  await mockTauri(page, {
    results: { get_feature_statuses: [status("NoModel")] },
  });
  await openLearning(page);
  await expect(
    page.getByText("No model · decided on your PC (lexicon)"),
  ).toBeVisible();
});

test("the validator summary links to the model picker", async ({ page }) => {
  await mockTauri(page, { results: { get_feature_statuses: [status()] } });
  await openLearning(page);
  await page.getByRole("button", { name: "Change in Models" }).last().click();
  await expect(
    page.getByRole("group", { name: "Learning validator" }),
  ).toBeVisible();
});

test("the validator shows why context sharing prevents it from running", async ({
  page,
}) => {
  await mockTauri(page, {
    results: { get_feature_statuses: [status("ContextOff")] },
  });
  await openLearning(page);
  await expect(
    page.getByText(/Inactive · context sharing is off/),
  ).toBeVisible();
});

test("the automatic validator shows the effective model and reasoning level", async ({
  page,
}) => {
  await mockTauri(page, {
    results: { get_feature_statuses: [status(null, true)] },
  });
  await openLearning(page);
  await expect(
    page.getByText(/Automatic · Groq · gpt-oss · reasoning Medium/),
  ).toBeVisible();
});

test("the validator status is re-read after a setting is saved", async ({
  page,
}) => {
  const mock = await mockTauri(page, {
    results: { get_feature_statuses: [status()] },
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Vocabulary", exact: true }).click();
  await expect(page.getByText(/Uses Groq/)).toBeVisible();
  await page.getByText("Expert settings").click();
  const reads = async () =>
    (await mock.calls()).filter((c) => c.cmd === "get_feature_statuses").length;
  const before = await reads();
  const sound = page.getByRole("checkbox", {
    name: "Sound When a Word Is Learned",
  });
  await sound.scrollIntoViewIfNeeded();
  await sound.click({ force: true });
  await expect.poll(reads).toBeGreaterThan(before);
});

test("the last 30 days of learning are counted", async ({ page }) => {
  await mockTauri(page, {
    results: {
      get_learning_stats: {
        observed: 12,
        learned: 5,
        pending: 2,
        rejected: 4,
        rejected_by: [
          ["grammar", 3],
          ["refused", 1],
        ],
      },
    },
  });
  await openLearning(page, "Words");
  await expect(
    page.getByText(
      "Last 30 days: 12 corrections observed · 5 words learned · 2 pending · 4 rejected",
    ),
  ).toBeVisible();
});

test("an automatic validator with nothing to resolve decides locally", async ({
  page,
}) => {
  await mockTauri(page, {
    results: { get_feature_statuses: [status("NotChosen", true)] },
  });
  await openLearning(page);
  await expect(
    page.getByText("No model · decided on your PC (lexicon)"),
  ).toBeVisible();
});

const row = (
  word: Record<string, unknown>,
  expires_at: number | null = null,
) => ({
  word: { heard: [], count: 1, last_seen: 0, active: true, ...word },
  expires_at,
});

test("a word on trial says so and can be confirmed", async ({ page }) => {
  const mock = await mockTauri(page, {
    results: {
      get_learned_words: [
        row({ term: "Codex Sol", source: "app_context", trial: true }),
        row({ term: "Raycast", source: "app_context", active: false }, 2e9),
        row({ term: ".md", kind: "spoken", heard: ["point MD"] }),
        row({ term: "Gavriel", source: "manual" }),
      ],
    },
  });
  await openLearning(page, "Words");
  const trial = page.locator("li", { hasText: "Codex Sol" });
  await expect(trial).toContainText("on trial");
  await expect(trial).toContainText("learned from context");
  await expect(page.locator("li", { hasText: "Raycast" })).toContainText(
    "pending",
  );
  await expect(page.locator("li", { hasText: ".md" })).toContainText(
    "said: point MD",
  );
  // One list: the user's own words too, first, and said to be theirs.
  await expect(page.locator("li").first()).toContainText("Gavriel");
  await expect(page.locator("li", { hasText: "Gavriel" })).toContainText(
    "added by you",
  );
  await trial.getByRole("button", { name: "Confirm" }).click();
  await expect
    .poll(
      async () =>
        (await mock.calls()).find((c) => c.cmd === "confirm_word")?.args,
    )
    .toEqual({ term: "Codex Sol" });
});

test("a personal word is added with its heard forms, a formula with what is said", async ({
  page,
}) => {
  const mock = await mockTauri(page, {
    results: {
      get_learned_words: [
        row({ term: "Qwen", source: "manual", heard: ["Quen"] }),
        row({
          term: ".md",
          source: "manual",
          kind: "spoken",
          heard: ["point MD"],
        }),
      ],
    },
  });
  await openLearning(page, "Words");
  await expect(page.locator("li", { hasText: "Qwen" })).toContainText(
    "heard as: Quen",
  );
  await expect(page.locator("li", { hasText: ".md" })).toContainText(
    "said: point MD",
  );
  await page.getByPlaceholder("Add a word").fill("Claude");
  await page
    .getByPlaceholder("Heard as (optional, commas)")
    .fill("Cloud, Klode");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect
    .poll(
      async () =>
        (await mock.calls()).find((c) => c.cmd === "add_user_word")?.args,
    )
    .toEqual({ term: "Claude", heard: ["Cloud", "Klode"], kind: "term" });
  // A formula can't be added without what is said.
  await page.getByRole("radio", { name: "Said → written" }).click();
  await page.getByPlaceholder("Written as (.md)").fill(".env");
  await expect(
    page.getByRole("button", { name: "Add", exact: true }),
  ).toBeDisabled();
  await page.getByPlaceholder("Said as (point MD)").fill("point env");
  await expect(
    page.getByRole("button", { name: "Add", exact: true }),
  ).toBeEnabled();
});

test("the word list follows a change it was not told about", async ({
  page,
}) => {
  const mock = await mockTauri(page);
  await openLearning(page, "Words");
  const before = (await mock.calls()).filter(
    (c) => c.cmd === "get_learned_words",
  ).length;
  // A refusal or a context word changes memory without an announcement.
  await mock.emit("learning-changed", null);
  await expect
    .poll(
      async () =>
        (await mock.calls()).filter((c) => c.cmd === "get_learned_words")
          .length,
    )
    .toBeGreaterThan(before);
});

test("an announcement is undone once", async ({ page }) => {
  const mock = await mockTauri(page);
  await page.goto("/");
  await mock.emit("learned-words", [
    { kind: "form", term: "Qwen", heard: "Quinn" },
  ]);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(page.getByRole("button", { name: "Undo" })).toHaveCount(0);
  const undos = (await mock.calls()).filter(
    (c) => c.cmd === "remove_learned_news",
  );
  expect(undos).toHaveLength(1);
});

test("an Undo that fails stays to be tried again", async ({ page }) => {
  const mock = await mockTauri(page);
  let fail = true;
  await page.exposeFunction("shouldFail", () => fail);
  await page.addInitScript(() => {
    const ipc = (window as any).__TAURI_INTERNALS__;
    const invoke = ipc.invoke;
    ipc.invoke = async (cmd: string, args: unknown) =>
      cmd === "remove_learned_news" && (await (window as any).shouldFail())
        ? Promise.reject("disk full")
        : invoke(cmd, args);
  });
  await page.goto("/");
  await mock.emit("learned-words", [
    { kind: "form", term: "Qwen", heard: "Quinn" },
  ]);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(
    page.getByRole("button", { name: "Undo" }).first(),
  ).toBeVisible();
  fail = false;
  await page.getByRole("button", { name: "Undo" }).first().click();
  await expect(page.getByRole("button", { name: "Undo" })).toHaveCount(0);
});

test("the Words page reads once per change, and says what it shows", async ({
  page,
}) => {
  const mock = await mockTauri(page, {
    results: {
      get_learned_words: [
        {
          word: {
            term: "Qwen",
            heard: ["Quen"],
            count: 2,
            last_seen: 0,
            active: true,
          },
          expires_at: null,
        },
      ],
    },
  });
  await openLearning(page, "Words");
  const qwen = page.locator("li", { hasText: "Qwen" });
  await expect(qwen).toContainText("learned");
  await expect(qwen.getByRole("button", { name: "Delete Qwen" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Refresh" })).toBeVisible();
  const reads = async () =>
    (await mock.calls()).filter((c) => c.cmd === "get_learned_words").length;
  await page.waitForTimeout(500); // the page's first reads (twice in dev)
  const before = await reads();
  // The announcement alone reads nothing: its save already said
  // "learning-changed", which is what the page follows.
  await mock.emit("learned-words", [
    { kind: "word", term: "Kiro", heard: "Quiro" },
  ]);
  await page.waitForTimeout(300);
  expect(await reads()).toBe(before);
  await mock.emit("learning-changed", null);
  await expect.poll(reads).toBeGreaterThan(before);
});

test("the Words page tells an empty list from a failed read", async ({
  page,
}) => {
  await mockTauri(page);
  await page.addInitScript(() => {
    const ipc = (window as any).__TAURI_INTERNALS__;
    const invoke = ipc.invoke;
    ipc.invoke = (cmd: string, args: unknown) =>
      cmd === "get_learned_words"
        ? Promise.reject("locked")
        : invoke(cmd, args);
  });
  await openLearning(page, "Words");
  await expect(page.getByText(/Couldn't read the saved words/)).toBeVisible();
  await expect(page.getByText(/No words yet/)).toHaveCount(0);
});

test("undoing one announcement leaves the next one", async ({ page }) => {
  const mock = await mockTauri(page, { delays: { remove_learned_news: 800 } });
  await page.goto("/");
  await mock.emit("learned-words", [
    { kind: "form", term: "Qwen", heard: "Quinn" },
  ]);
  await page.getByRole("button", { name: "Undo" }).click();
  await mock.emit("learned-words", [
    { kind: "form", term: "Kiro", heard: "Quiro" },
  ]);
  await page.waitForTimeout(1_200);
  await expect(page.getByText(/Learned: Kiro/).first()).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Undo" }).first(),
  ).toBeVisible();
});

test("a retried Undo only redoes what failed", async ({ page }) => {
  const mock = await mockTauri(page);
  await page.addInitScript(() => {
    const ipc = (window as any).__TAURI_INTERNALS__;
    const invoke = ipc.invoke;
    let failed = false;
    ipc.invoke = (cmd: string, args: any) => {
      if (cmd === "delete_style_rule" && args.id === 2 && !failed) {
        failed = true;
        return Promise.reject("disk full");
      }
      return invoke(cmd, args);
    };
  });
  await page.goto("/");
  await mock.emit("learned-words", [
    { kind: "rule", id: 1, rule: "A" },
    { kind: "rule", id: 2, rule: "B" },
  ]);
  await page.getByRole("button", { name: "Undo" }).click();
  await page.getByRole("button", { name: "Undo" }).first().click();
  await expect(page.getByRole("button", { name: "Undo" })).toHaveCount(0);
  const deleted = (await mock.calls())
    .filter((c) => c.cmd === "delete_style_rule")
    .map((c) => (c.args as { id: number }).id);
  expect(deleted).toEqual([1, 2]);
});

test("the Words page says when memory could not be read", async ({ page }) => {
  await mockTauri(page, { results: { learning_memory_unreadable: true } });
  await openLearning(page, "Words");
  await expect(page.getByText(/Couldn't read the saved words/)).toBeVisible();
});

test("the Words page says it is loading", async ({ page }) => {
  await mockTauri(page, { delays: { get_learned_words: 1_500 } });
  await openLearning(page, "Words");
  await expect(
    page.getByRole("status").filter({ hasText: "Loading" }),
  ).toBeVisible();
});

test("unreadable memory still shows the user's own words", async ({ page }) => {
  await mockTauri(page, {
    results: {
      learning_memory_unreadable: true,
      get_learned_words: [
        {
          word: {
            term: "Gavriel",
            heard: [],
            count: 1,
            last_seen: 0,
            active: true,
            source: "manual",
          },
          expires_at: null,
        },
      ],
    },
  });
  await openLearning(page, "Words");
  await expect(page.getByRole("alert")).toBeVisible();
  await expect(page.locator("li", { hasText: "Gavriel" })).toBeVisible();
});

test("the loading status is there before it speaks", async ({ page }) => {
  await mockTauri(page);
  // The first frame and the words' read both wait for the test.
  await page.addInitScript(() => {
    const queued: FrameRequestCallback[] = [];
    let held = true;
    (window as any).__releaseFrames = () => {
      held = false;
      queued.splice(0).forEach((f) => f(performance.now()));
    };
    const raf = window.requestAnimationFrame.bind(window);
    window.requestAnimationFrame = (f) => (held ? (queued.push(f), 0) : raf(f));
    let release: () => void = () => {};
    const read = new Promise<void>((r) => (release = r));
    (window as any).__releaseRead = () => release();
    const ipc = (window as any).__TAURI_INTERNALS__;
    const invoke = ipc.invoke;
    ipc.invoke = (cmd: string, args: unknown) =>
      cmd === "get_learned_words"
        ? read.then(() => invoke(cmd, args))
        : invoke(cmd, args);
  });
  await openLearning(page, "Words");
  const status = page.locator("[data-words-status]");
  await expect(status).toHaveText("");
  // Empty, it is still in the accessibility tree, ready to speak.
  await expect(page.getByRole("status").and(status)).toHaveCount(1);
  await page.evaluate(() => (window as any).__releaseFrames());
  await expect(status).toContainText("Loading");
  await page.evaluate(() => (window as any).__releaseRead());
  await expect(status).toHaveText("");
});
