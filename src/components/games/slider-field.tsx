import { useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Slider } from "@/components/ui/slider";
import { formatExact } from "@/lib/format";
import { StatusMessage } from "@/components/layout/status-message";

/** Número digitado, com vírgula ou ponto e até 6 casas (o que o motor de CFG escreve). */
const NUMBER = /^-?(\d+([.,]\d{0,6})?|[.,]\d{1,6})$/;

const round = (value: number) => Number(value.toFixed(6));

interface SliderFieldProps {
  label: string;
  value: number;
  /** Valor lido da CFG: voltando à posição dele dentro da faixa, volta o valor exato. */
  initial?: number;
  /** Faixa do controle deslizante (a do menu do jogo). */
  min: number;
  max: number;
  step: number;
  /** Faixa que o comando aceita, para o valor digitado. */
  accepts: readonly [number, number];
  integer?: boolean;
  onChange: (value: number, commit?: boolean) => void;
  testId?: string;
  describedBy?: string;
}

/** Controle deslizante com campo para digitar o valor, inclusive os que o passo do controle não alcança. */
export function SliderField(props: SliderFieldProps) {
  const { label, value, initial, min, max, step, accepts, integer = false, onChange, testId, describedBy } = props;
  const { t } = useTranslation("games");
  const id = useId();
  /** Texto em edição; `null` mostra o valor atual, sem arredondar. */
  const [draft, setDraft] = useState<string | null>(null);
  /** Valor de antes da edição, para Esc e para o que não for aceito. */
  const before = useRef(value);
  /** O que foi recusado: a mensagem vale enquanto o valor mantido não mudar. */
  const [rejected, setRejected] = useState<{ kept: number; fraction: boolean } | null>(null);
  const invalid = draft === null && rejected?.kept === value;

  const parse = (text: string) => {
    if (!NUMBER.test(text.trim())) return null;
    const number = Number(text.trim().replace(",", "."));
    const inRange = number >= accepts[0] && number <= accepts[1];
    // Num comando inteiro o CS2 recusa até "8,0": nada de casa decimal.
    return inRange && !(integer && /[.,]/.test(text)) ? number : null;
  };

  const type = (text: string) => {
    if (draft === null) before.current = value;
    setDraft(text);
    setRejected(null);
    // Já vale enquanto se digita, se for um número aceito.
    const number = parse(text);
    if (number !== null) onChange(number, false);
  };

  const commit = () => {
    if (draft === null) return;
    const number = parse(draft);
    setDraft(null);
    if (number !== null) return onChange(number);
    onChange(before.current, false);
    const fraction = integer && NUMBER.test(draft.trim()) && /[.,]/.test(draft);
    setRejected({ kept: before.current, fraction });
  };

  const onKeyDown = (event: React.KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Enter") return commit();
    if (event.key === "Escape") {
      if (draft !== null) onChange(before.current, false);
      setDraft(null);
      setRejected(null);
      return;
    }
    if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
    event.preventDefault();
    const next = round(value + (event.key === "ArrowUp" ? step : -step));
    setDraft(null);
    setRejected(null);
    onChange(Math.min(accepts[1], Math.max(accepts[0], next)));
  };

  const clamp = (number: number) => Math.min(max, Math.max(min, number));
  /** Passo do controle mais próximo do valor importado. */
  const initialStep =
    initial !== undefined && initial >= min && initial <= max
      ? round(Math.round((initial - min) / step) * step + min)
      : undefined;
  const slide = ([position]: number[]) => {
    const next = round(position);
    setDraft(null);
    setRejected(null);
    onChange(initial !== undefined && next === initialStep ? initial : next);
  };

  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center justify-between gap-2">
        <Label htmlFor={id} className="min-w-0 text-base leading-snug">
          {label}
        </Label>
        <Input
          id={id}
          data-testid={testId}
          aria-label={t("setup.valueOf", { name: label })}
          aria-invalid={invalid}
          aria-describedby={invalid ? [describedBy, `${id}-error`].filter(Boolean).join(" ") : describedBy}
          inputMode="decimal"
          autoComplete="off"
          className="w-24 shrink-0 text-right text-base tabular-nums md:text-base"
          value={draft ?? formatExact(value)}
          onChange={(event) => type(event.target.value)}
          onBlur={commit}
          onKeyDown={onKeyDown}
        />
      </div>
      {/* Um valor fora do menu: o controle mostra a ponta sem mudar o valor. */}
      <Slider
        aria-label={label}
        aria-describedby={describedBy}
        aria-valuetext={formatExact(value)}
        min={min}
        max={max}
        step={step}
        value={[clamp(value)]}
        onValueChange={slide}
      />
      {invalid && (
        <StatusMessage id={`${id}-error`} role="alert" tone="error">
          {rejected.fraction
            ? t("setup.wholeOnly")
            : t(integer ? "setup.acceptsInteger" : "setup.accepts", {
                min: formatExact(accepts[0]),
                max: formatExact(accepts[1]),
              })}
        </StatusMessage>
      )}
    </div>
  );
}
