import type { ReactNode } from "react";
import { ChevronRight } from "lucide-react";
import { Item, ItemActions, ItemContent, ItemDescription } from "@/components/ui/item";
import { cn } from "@/lib/utils";

interface SettingsRowProps {
  /** Nome da opção (texto curto). */
  title: ReactNode;
  /** Uma linha explicando o que faz. */
  description?: ReactNode;
  /** Controle à direita: Switch, Button, Checkbox... */
  control?: ReactNode;
  /** Informação curta à direita, antes do controle (ex.: tamanho, "Ativo"). Texto discreto, números alinhados. */
  meta?: ReactNode;
  /** Elemento à esquerda (ex.: Checkbox de seleção). */
  leading?: ReactNode;
  /** Conteúdo extra sob a descrição (avisos curtos, badges com significado). */
  extra?: ReactNode;
  /** Ao lado do título (ex.: botão de informações). */
  titleAddon?: ReactNode;
  /**
   * id do controle. Com `clickable`, a linha inteira vira <label> (clicar em qualquer ponto
   * alterna o controle); sem ele, só o título vira <label>.
   */
  htmlFor?: string;
  /** A linha inteira é clicável (precisa de `htmlFor` ou de um Checkbox/Switch dentro). */
  clickable?: boolean;
  /** Atenua a linha (ex.: item já aplicado / indisponível). */
  muted?: boolean;
  /**
   * Linha de navegação: a linha inteira vira um <button> com seta à direita.
   * Não combine com `control` interativo (botão dentro de botão).
   */
  onClick?: () => void;
  className?: string;
}

/**
 * Linha padrão de lista agrupada: título + descrição à esquerda, meta + controle à direita.
 * Use dentro de <Section> ou <SettingsGroup> (as divisórias vêm do contêiner).
 */
export function SettingsRow({
  title,
  description,
  control,
  meta,
  leading,
  extra,
  titleAddon,
  htmlFor,
  clickable = false,
  muted = false,
  onClick,
  className,
}: SettingsRowProps) {
  const isLink = onClick !== undefined;
  const titleNode =
    htmlFor && !clickable ? (
      <label htmlFor={htmlFor} className="cursor-pointer">
        {title}
      </label>
    ) : (
      title
    );

  const text = (
    <ItemContent className="min-w-0 gap-0.5">
      {/* Título sem line-clamp (o ItemTitle do shadcn corta em 1 linha e quebraria o flex com addons). */}
      <div
        data-slot="item-title"
        className="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm leading-snug font-medium"
      >
        {titleNode}
        {/* Addons quebram de linha juntos (o botão de info nunca fica sozinho na linha de baixo). */}
        {titleAddon ? <span className="inline-flex shrink-0 items-center gap-2">{titleAddon}</span> : null}
      </div>
      {description ? <ItemDescription className="line-clamp-none">{description}</ItemDescription> : null}
      {extra ? <div className="mt-1.5 flex flex-wrap items-center gap-x-3 gap-y-1.5 text-xs">{extra}</div> : null}
    </ItemContent>
  );

  const content = (
    <>
      {leading ? (
        // One block, so the icon stays beside the title when a taller control centers the text.
        <div className="flex min-w-0 flex-1 items-start gap-4">
          <div className="flex shrink-0 items-center pt-0.5">{leading}</div>
          {text}
        </div>
      ) : (
        text
      )}
      {meta || control || isLink ? (
        <ItemActions className="max-w-[65%] min-w-0 shrink-0 gap-4">
          {meta ? <span className="min-w-0 truncate text-sm text-muted-foreground tabular-nums">{meta}</span> : null}
          {control}
          {isLink ? <ChevronRight className="size-4 text-muted-foreground" /> : null}
        </ItemActions>
      ) : null}
    </>
  );

  const classes = cn(
    // Divisória própria (o Item do shadcn tem borda transparente, que anularia o divide-y do grupo).
    "min-h-16 flex-nowrap gap-4 rounded-none border-x-0 border-t-0 border-b border-border px-4 py-3 last:border-b-0",
    (clickable || isLink) &&
      "cursor-pointer hover:bg-muted/40 has-disabled:cursor-default has-disabled:hover:bg-transparent",
    isLink && "text-left focus-visible:relative focus-visible:z-10 focus-visible:ring-inset",
    muted && "[&_[data-slot=item-description]]:text-muted-foreground [&_[data-slot=item-title]]:text-muted-foreground",
    className,
  );

  if (isLink) {
    return (
      <Item asChild className={classes}>
        <button type="button" onClick={onClick}>
          {content}
        </button>
      </Item>
    );
  }
  if (clickable) {
    return (
      <Item asChild className={classes}>
        <label htmlFor={htmlFor}>{content}</label>
      </Item>
    );
  }
  return <Item className={classes}>{content}</Item>;
}
