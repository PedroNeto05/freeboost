import { ImageOff } from "lucide-react";
import { useId } from "react";
import { useTranslation } from "react-i18next";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { cs2ProfilePhoto } from "@/lib/cs2-profile-photos";
import type { Cs2Profile } from "@/lib/types";
import { cn } from "@/lib/utils";

export function ProfileCard({
  profile,
  selected,
  onSelect,
}: {
  profile: Cs2Profile;
  selected: boolean;
  onSelect: () => void;
}) {
  const { t } = useTranslation("cs2bench");
  const id = useId();
  const photo = cs2ProfilePhoto(profile.id);
  return (
    <Button
      type="button"
      variant="outline"
      aria-labelledby={`${id}-name`}
      aria-describedby={`${id}-description${profile.provisional ? ` ${id}-status` : ""}`}
      aria-pressed={selected}
      className={cn(
        "h-auto min-w-0 flex-col items-start justify-start gap-0 overflow-hidden rounded-lg p-0 text-left whitespace-normal",
        selected &&
          "border-primary bg-primary/10 ring-1 ring-primary hover:border-primary hover:bg-primary/[0.12] focus-visible:ring-3 focus-visible:ring-offset-2 focus-visible:ring-offset-background dark:hover:bg-primary/[0.12]",
      )}
      onClick={onSelect}
    >
      <span
        className={cn(
          "aspect-[4/3] w-full shrink-0 overflow-hidden border-b border-border bg-muted/30",
          selected && "border-primary/40",
        )}
      >
        {photo ? (
          <img src={photo} alt={t("profile.photoAlt", { profile: profile.name })} className="size-full object-cover" />
        ) : (
          <span className="grid size-full place-items-center text-muted-foreground" aria-hidden="true">
            <ImageOff className="size-8" />
          </span>
        )}
      </span>
      <span className="flex w-full flex-1 flex-col items-start gap-1 p-3">
        <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
          <span id={`${id}-name`}>{profile.name}</span>
          {profile.provisional ? (
            <Badge id={`${id}-status`} variant="outline">
              {t("profile.provisional")}
            </Badge>
          ) : null}
        </span>
        <span id={`${id}-description`} className="text-xs leading-relaxed font-normal text-muted-foreground">
          {profile.description}
        </span>
      </span>
    </Button>
  );
}
