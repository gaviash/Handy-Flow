import { test, expect } from "@playwright/test";
import { mockTauri } from "./fixtures/tauri-mock";

// A prompt with ${output} gets no context (no preferences, rules, names
// or words): the editor must not suggest that format.
test("the prompt editor doesn't suggest ${output}", async ({ page }) => {
  await mockTauri(page, {
    settings: { post_process_enabled: true },
    results: {
      get_feature_statuses: [
        {
          feature: "Rewrite",
          provider_label: "Groq",
          model: "llama",
          automatic: false,
          problem: null,
          reasoning: "Off",
          model_reasons: false,
        },
      ],
    },
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Enhancement", exact: true }).click();
  await page.getByText(/^Expert settings/).click();
  await page
    .getByRole("button", { name: /^Prompt/ })
    .first()
    .click();
  await page.getByRole("button", { name: "Create New Prompt" }).click();
  const instructions = page.getByRole("textbox", {
    name: "Prompt Instructions",
  });
  await expect(instructions).toBeVisible();
  await expect(instructions).not.toHaveAttribute("placeholder", /\$\{output\}/);
  await expect(page.getByText("${output}")).toHaveCount(0);
});
