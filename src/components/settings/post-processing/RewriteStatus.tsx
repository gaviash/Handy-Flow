import React from "react";
import { useTranslation } from "react-i18next";
import { StatusHeader } from "@/components/ui";
import { Button } from "../../ui/Button";
import { useFeatureStatuses } from "../models/FeatureModelsCard";

const k = (key: string) => `settings.transformsPage.${key}`;

/** For the pages that use the rewrite's model, whether or not dictation is
 * enhanced: which one it is, or where to choose it. */
export const RewriteStatus: React.FC<{ onShowModels?: () => void }> = ({
  onShowModels,
}) => {
  const { t } = useTranslation();
  const rewrite = useFeatureStatuses().find((s) => s.feature === "Rewrite");
  const ready =
    !!rewrite?.provider_label &&
    (!rewrite.problem || rewrite.problem === "RewriteOff");
  return (
    <StatusHeader
      tone={ready ? "ok" : "warn"}
      title={
        ready
          ? t(k("ready"), {
              provider: rewrite?.provider_label,
              model: rewrite?.model,
            })
          : t(k("setup"))
      }
    >
      {!ready && (
        <Button size="sm" variant="outline" onClick={onShowModels}>
          {t("settings.enhancement.openModels")}
        </Button>
      )}
    </StatusHeader>
  );
};
