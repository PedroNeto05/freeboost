import { useCallback, useState } from "react";
import { ProfilePreview } from "@/components/profiles/profile-preview";
import type { TweakProfile } from "@/lib/types";

/** Painel de revisão de um perfil: `openProfile` abre, `panel` vai no fim da tela. */
export function useProfilePanel() {
  const [selected, setSelected] = useState<TweakProfile | null>(null);
  const [open, setOpen] = useState(false);
  const openProfile = useCallback((profile: TweakProfile) => {
    setSelected(profile);
    setOpen(true);
  }, []);
  return {
    openProfile,
    openId: open ? selected?.id : undefined,
    panel: selected ? <ProfilePreview key={selected.id} profile={selected} open={open} onOpenChange={setOpen} /> : null,
  };
}
