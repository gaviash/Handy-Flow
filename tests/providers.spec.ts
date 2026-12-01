import { expect, test } from "@playwright/test";
import { DEFAULT_SETTINGS, mockTauri } from "./fixtures/tauri-mock";

const empty = { provider_id: "", model: "", reasoning: "Off" };
const choice = (provider_id: string, model: string, reasoning = "Off") => ({
  provider_id,
  model,
  reasoning,
});
const providerSettings = {
  features: {
    rewrite: choice("openai", "gpt-4o-mini"),
    rewrite_fallback: empty,
    learning_validator: choice("groq", "openai/gpt-oss-120b", "Medium"),
    transcription_api: choice("groq", "whisper-large-v3"),
  },
  provider_models: {
    openai: [{ id: "gpt-4o-mini", speech: false }],
    groq: [
      { id: "llama-3.3-70b-versatile", speech: false },
      { id: "openai/gpt-oss-120b", speech: false, reasoning: true },
      { id: "whisper-large-v3", speech: true },
    ],
    custom: [{ id: "local-chat", speech: false }],
  },
  post_process_api_keys: { openai: "configured", groq: "configured" },
};

test("models differ per feature and selections persist on reload", async ({
  page,
}) => {
  const mock = await mockTauri(page, { settings: providerSettings });
  const open = async () => {
    await page.getByRole("button", { name: "Models", exact: true }).click();
  };
  await page.goto("/");
  await open();
  const rewrite = page.getByRole("group", { name: "Rewrite", exact: true });
  const validator = page.getByRole("group", { name: "Learning validator" });
  const speech = page.getByRole("group", { name: "Speech API", exact: true });
  await expect(rewrite.getByLabel("Provider")).toHaveValue("openai");
  await expect(validator.getByLabel("Provider")).toHaveValue("groq");
  await expect(
    speech
      .getByRole("combobox", { name: "Model", exact: true })
      .locator("option"),
  ).toHaveText(["Choose a model", "whisper-large-v3"]);
  const validatorModel = validator.getByRole("combobox", {
    name: "Model",
    exact: true,
  });
  await expect(validatorModel.locator("option")).toHaveText([
    "Choose a model",
    "openai/gpt-oss-120b · reasoning",
    "llama-3.3-70b-versatile",
  ]);
  await validator
    .getByRole("combobox", { name: "Reasoning", exact: true })
    .selectOption("High");
  await expect
    .poll(async () =>
      (await mock.calls()).find((call) => call.cmd === "set_feature_model"),
    )
    .toMatchObject({
      args: {
        feature: "LearningValidator",
        choice: choice("groq", "openai/gpt-oss-120b", "High"),
      },
    });
  await expect(
    validator.getByRole("combobox", { name: "Reasoning", exact: true }),
  ).toHaveValue("High");
  await page.reload();
  await open();
  await expect(
    rewrite.getByRole("combobox", { name: "Model", exact: true }),
  ).toHaveValue("gpt-4o-mini");
  await expect(
    validator.getByRole("combobox", { name: "Reasoning", exact: true }),
  ).toHaveValue("High");
  await validatorModel.selectOption("llama-3.3-70b-versatile");
  await expect(
    validator.getByRole("combobox", { name: "Reasoning", exact: true }),
  ).toHaveCount(0);
});

test("a provider in use cannot be removed", async ({ page }) => {
  await mockTauri(page, {
    settings: {
      ...providerSettings,
      features: {
        ...providerSettings.features,
        rewrite: choice("custom", "local-chat"),
      },
      post_process_providers: DEFAULT_SETTINGS.post_process_providers,
    },
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Models", exact: true }).click();
  await page.getByRole("button", { name: /^Providers/ }).click();
  await page.getByRole("button", { name: /^Custom/ }).click();
  await page.getByRole("button", { name: "Remove provider" }).click();
  await expect(
    page.getByText("Provider in use by Rewrite").first(),
  ).toBeVisible();
  await page.getByRole("button", { name: "Transcription models" }).click();
  await expect(
    page
      .getByRole("group", { name: "Rewrite", exact: true })
      .getByLabel("Provider"),
  ).toHaveValue("custom");
});

test("a decision model serves the learning validator only", async ({
  page,
}) => {
  const groq = [
    ...providerSettings.provider_models.groq,
    { id: "clef-omni", speech: false, decision: true },
  ];
  await mockTauri(page, {
    settings: {
      ...providerSettings,
      features: {
        ...providerSettings.features,
        rewrite: choice("groq", "llama-3.3-70b-versatile"),
      },
      provider_models: { ...providerSettings.provider_models, groq },
    },
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Models", exact: true }).click();
  const model = (name: string) =>
    page
      .getByRole("group", { name, exact: true })
      .getByRole("combobox", { name: "Model", exact: true })
      .locator("option");
  await expect(model("Learning validator")).toHaveText([
    "Choose a model",
    "clef-omni · decision",
    "openai/gpt-oss-120b · reasoning",
    "llama-3.3-70b-versatile",
  ]);
  await expect(model("Rewrite").filter({ hasText: "clef-omni" })).toHaveCount(
    0,
  );
  await page.getByRole("button", { name: /^Providers/ }).click();
  await page.getByRole("button", { name: /^Groq/ }).click();
  const row = page.getByRole("listitem").filter({ hasText: "clef-omni" });
  await expect(row.getByLabel("Decision model")).toBeChecked();
  await expect(row.getByLabel("Speech")).toBeDisabled();
  await expect(row.getByLabel("Reasoning")).toBeDisabled();
});

const status = (feature: string, extra: Record<string, unknown> = {}) => ({
  feature,
  provider_label: null,
  model: null,
  automatic: false,
  problem: "NotChosen",
  reasoning: "Off",
  model_reasons: false,
  secours_used: null,
  at_quota: false,
  ...extra,
});

test("each feature card shows its main model and its secours", async ({
  page,
}) => {
  await mockTauri(page, {
    settings: providerSettings,
    results: {
      get_feature_statuses: [
        status("TranscriptionFallback"),
        status("RewriteFallback", {
          problem: null,
          provider_label: "Groq",
          model: "llama-3.3-70b-versatile",
          secours_used: { at: 1_700_000_000, reason: "Quota" },
        }),
      ],
    },
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Models", exact: true }).click();
  const card = (name: string) => page.getByRole("region", { name });
  for (const name of [
    "Rewrite",
    "Speech API",
    "Learning validator",
    "Style judge",
  ])
    await expect(card(name)).toBeVisible();
  await expect(
    card("Speech API").getByRole("button", { name: /^Fallback:/ }),
  ).toHaveText("Fallback: Local model");
  await expect(
    card("Rewrite").getByRole("button", { name: /^Fallback:/ }),
  ).toHaveText("Fallback: Uses Groq · llama-3.3-70b-versatile");
  await expect(card("Rewrite")).toContainText(
    /Fallback used at .+: quota reached/,
  );
  // Closed by default: only the main choices show.
  await expect(
    page.getByRole("group", { name: "Rewrite fallback" }),
  ).toHaveCount(0);
});

test("the arrow opens one secours, by keyboard too, and saves it alone", async ({
  page,
}) => {
  const mock = await mockTauri(page, { settings: providerSettings });
  await page.goto("/");
  await page.getByRole("button", { name: "Models", exact: true }).click();
  const arrow = page
    .getByRole("region", { name: "Speech API" })
    .getByRole("button", { name: /^Fallback:/ });
  await expect(arrow).toHaveAttribute("aria-expanded", "false");
  await arrow.focus();
  await page.keyboard.press("Enter");
  await expect(arrow).toHaveAttribute("aria-expanded", "true");
  const secours = page.getByRole("group", { name: "Speech API fallback" });
  await expect(secours).toBeVisible();
  await expect(
    page.getByRole("group", { name: "Rewrite fallback" }),
  ).toHaveCount(0);
  await secours.getByLabel("Provider").selectOption("groq");
  await expect(
    secours
      .getByRole("combobox", { name: "Model", exact: true })
      .locator("option"),
  ).toHaveText(["Choose a model", "whisper-large-v3"]);
  await secours
    .getByRole("combobox", { name: "Model", exact: true })
    .selectOption("whisper-large-v3");
  await expect
    .poll(async () =>
      (await mock.calls()).filter((call) => call.cmd === "set_feature_model"),
    )
    .toEqual([
      {
        cmd: "set_feature_model",
        args: {
          feature: "TranscriptionFallback",
          choice: choice("groq", "whisper-large-v3"),
        },
      },
    ]);
  await arrow.focus();
  await page.keyboard.press("Space");
  await expect(secours).toHaveCount(0);
  // Saved: still there after a reload.
  await page.reload();
  await page.getByRole("button", { name: "Models", exact: true }).click();
  await arrow.click();
  await expect(
    secours.getByRole("combobox", { name: "Model", exact: true }),
  ).toHaveValue("whisper-large-v3");
});

test("the style judge card names the model that writes its lessons", async ({
  page,
}) => {
  const groq = [
    ...providerSettings.provider_models.groq,
    { id: "clef-omni", speech: false, decision: true },
  ];
  const uses = { problem: null, provider_label: "Groq" };
  await mockTauri(page, {
    settings: {
      ...providerSettings,
      features: {
        ...providerSettings.features,
        learning_validator: choice("groq", "clef-omni"),
        learning_validator_fallback: choice("groq", "llama-3.3-70b-versatile"),
      },
      provider_models: { ...providerSettings.provider_models, groq },
    },
    results: {
      get_feature_statuses: [
        status("LearningValidator", { ...uses, model: "clef-omni" }),
        status("ValidatorFallback", {
          ...uses,
          model: "llama-3.3-70b-versatile",
        }),
        status("Rewrite", { ...uses, model: "gpt-4o-mini" }),
      ],
    },
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Models", exact: true }).click();
  await expect(page.getByRole("region", { name: "Style judge" })).toContainText(
    "Validator fallback: Uses Groq · llama-3.3-70b-versatile",
  );
});

test("background features never say a model at quota is skipped", async ({
  page,
}) => {
  const groq = [
    ...providerSettings.provider_models.groq,
    { id: "clef-omni", speech: false, decision: true },
  ];
  const uses = { problem: null, provider_label: "Groq", at_quota: true };
  await mockTauri(page, {
    settings: {
      ...providerSettings,
      features: {
        ...providerSettings.features,
        learning_validator: choice("groq", "clef-omni"),
      },
      provider_models: { ...providerSettings.provider_models, groq },
    },
    results: {
      get_feature_statuses: [
        status("LearningValidator", { ...uses, model: "clef-omni" }),
        status("Rewrite", { ...uses, model: "gpt-4o-mini" }),
      ],
    },
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Models", exact: true }).click();
  await expect(
    page.getByRole("region", { name: "Rewrite", exact: true }),
  ).toContainText("Quota reached");
  await expect(
    page.getByRole("region", { name: "Learning validator" }),
  ).not.toContainText("Quota reached");
  // The judge borrows the rewrite model here, and keeps retrying it.
  await expect(page.getByRole("region", { name: "Style judge" })).toContainText(
    "Rewrite model: Uses Groq",
  );
  await expect(
    page.getByRole("region", { name: "Style judge" }),
  ).not.toContainText("Quota reached");
});

test("the style judge card says when the validator is off", async ({
  page,
}) => {
  const groq = [
    ...providerSettings.provider_models.groq,
    { id: "clef-omni", speech: false, decision: true },
  ];
  await mockTauri(page, {
    settings: {
      ...providerSettings,
      features: {
        ...providerSettings.features,
        learning_validator: choice("groq", "clef-omni"),
      },
      provider_models: { ...providerSettings.provider_models, groq },
    },
    results: {
      get_feature_statuses: [
        status("LearningValidator", { problem: "ContextOff" }),
        status("ValidatorFallback", {
          problem: null,
          provider_label: "Groq",
          model: "llama-3.3-70b-versatile",
        }),
      ],
    },
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Models", exact: true }).click();
  await expect(page.getByRole("region", { name: "Style judge" })).toContainText(
    "context sharing is off",
  );
});
