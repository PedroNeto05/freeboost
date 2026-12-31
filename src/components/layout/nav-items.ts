import {
  CircuitBoard,
  Crosshair,
  Gamepad2,
  Gauge,
  History,
  LayoutDashboard,
  Layers,
  type LucideIcon,
  Package,
  ScanSearch,
  Settings,
  Sparkles,
  Wrench,
} from "lucide-react";
import type { PageId } from "@/stores/navigation";

// Rótulos: `layout:nav.<id>` e `layout:nav.groups.<grupo>` (src/locales/*/layout.json).
export interface NavItem {
  id: PageId;
  icon: LucideIcon;
}

export interface NavGroup {
  id: "overview" | "optimize" | "system";
  items: NavItem[];
}

export const NAV_GROUPS: NavGroup[] = [
  {
    id: "overview",
    items: [{ id: "dashboard", icon: LayoutDashboard }],
  },
  {
    id: "optimize",
    items: [
      { id: "profiles", icon: Layers },
      { id: "optimizations", icon: Gauge },
      { id: "cleanup", icon: Sparkles },
      { id: "deepscan", icon: ScanSearch },
      { id: "games", icon: Gamepad2 },
      { id: "cs2", icon: Crosshair },
    ],
  },
  {
    id: "system",
    items: [
      { id: "hardware", icon: CircuitBoard },
      { id: "apps", icon: Package },
      { id: "repair", icon: Wrench },
      { id: "restore", icon: History },
    ],
  },
];

export const SETTINGS_ITEM: NavItem = { id: "settings", icon: Settings };
