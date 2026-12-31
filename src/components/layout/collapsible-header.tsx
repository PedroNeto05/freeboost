import type { ComponentProps } from "react";
import { ChevronDown } from "lucide-react";
import { Button } from "@/components/ui/button";
import { CollapsibleTrigger } from "@/components/ui/collapsible";
import { cn } from "@/lib/utils";

/**
 * Cabeçalho recolhível, o mesmo em todo o app: 15px, peso médio, pelo menos 48px de altura, seta de 20px e a
 * linha inteira clicável. Use dentro de um <Collapsible>.
 */
export function CollapsibleHeader({ variant = "ghost", className, children, ...props }: ComponentProps<typeof Button>) {
  return (
    <CollapsibleTrigger asChild>
      <Button
        type="button"
        variant={variant}
        className={cn(
          "h-auto min-h-12 w-full justify-between gap-3 px-4 py-2 text-left text-[15px] whitespace-normal [&[data-state=open]>svg]:rotate-180",
          variant === "ghost" && "aria-expanded:bg-transparent aria-expanded:hover:bg-muted",
          className,
        )}
        {...props}
      >
        <span className="min-w-0">{children}</span>
        <ChevronDown aria-hidden="true" className="size-5 text-muted-foreground transition-transform duration-200" />
      </Button>
    </CollapsibleTrigger>
  );
}
