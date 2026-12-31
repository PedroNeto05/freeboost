import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { VIEWMODEL_KEYS, VIEWMODEL_PRESETS } from "@/previa/viewmodel-presets";
import { useCs2Setup } from "@/stores/cs2-setup";

export function Cs2ViewmodelPresets() {
  const { t } = useTranslation("games");
  const selected = useCs2Setup(
    (s) => VIEWMODEL_PRESETS.find((preset) => VIEWMODEL_KEYS.every((key, i) => s.values[key] === preset.values[i]))?.id,
  );
  const setValue = useCs2Setup((s) => s.setValue);

  return (
    <div role="group" aria-label={t("setup.viewmodelPresets.label")} className="flex flex-wrap gap-2">
      {VIEWMODEL_PRESETS.map(({ id, name, values }) => (
        <Button
          key={id}
          type="button"
          variant="outline"
          aria-pressed={selected === id}
          className="aria-pressed:border-primary aria-pressed:ring-2 aria-pressed:ring-primary/50"
          onClick={() => VIEWMODEL_KEYS.forEach((key, i) => setValue(key, values[i]))}
        >
          {t(`setup.viewmodelPresets.${name}`)}
        </Button>
      ))}
    </div>
  );
}
