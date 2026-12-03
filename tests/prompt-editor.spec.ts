import { test, expect, type Page } from "@playwright/test";
import { mockTauri } from "./fixtures/tauri-mock";

const REWRITE_READY = [
  {
    feature: "Rewrite",
    provider_label: "Groq",
    model: "llama",
    automatic: false,
    problem: null,
    reasoning: "Off",
    model_reasons: false,
  },
];

const openPrompts = async (page: Page, selected = "adaptive_house") => {
  await mockTauri(page, {
    settings: {
      post_process_enabled: true,
      post_process_selected_prompt_id: selected,
    },
    results: { get_feature_statuses: REWRITE_READY },
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Enhancement", exact: true }).click();
  await page.getByText(/^Expert settings/).click();
  await page
    .getByRole("button", { name: /^Prompt/ })
    .first()
    .click();
};

// A prompt with ${output} gets no context (no preferences, rules, names
// or words): the editor must not suggest that format.
test("the prompt editor doesn't suggest ${output}", async ({ page }) => {
  await openPrompts(page);
  await page.getByRole("button", { name: "Create New Prompt" }).click();
  const instructions = page.getByRole("textbox", {
    name: "Prompt Instructions",
  });
  await expect(instructions).toBeVisible();
  await expect(instructions).not.toHaveAttribute("placeholder", /\$\{output\}/);
  await expect(page.getByText("${output}")).toHaveCount(0);
});

test("a prompt with ${output} says it gets no context", async ({ page }) => {
  await openPrompts(page, "default_improve_transcriptions");
  // Announced when typed: the note lives in a polite live region.
  await expect(
    page
      .locator('[aria-live="polite"]')
      .getByText(/This prompt uses \$\{output\}: it gets no context/),
  ).toBeVisible();
  await expect(page.getByText(/as your settings allow/)).toBeVisible();
});
