import React from "react";
import ReactDOM from "react-dom/client";
import { QueryClientProvider } from "@tanstack/react-query";
// Primeiro: inicializa o i18next (síncrono, recursos no bundle) antes de qualquer tela renderizar.
import "@/lib/i18n";
import { AppGate, bootWithAntiCheatGate } from "@/components/layout/app-gate";
import { guardFileDrops } from "@/lib/file-drop-guard";
import { queryClient } from "@/lib/queries";
import { startTheme } from "@/lib/theme";
import { startTaskbarProgress } from "@/lib/taskbar-progress";

startTheme();
guardFileDrops();
startTaskbarProgress();

function render() {
  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <React.StrictMode>
      <QueryClientProvider client={queryClient}>
        <AppGate />
      </QueryClientProvider>
    </React.StrictMode>,
  );
}

// O backend precisa saber o idioma antes de montar qualquer texto (as telas disparam queries ao montar).
// `set_locale` e `anticheat_gate` são locais e imediatos, não uma tela de loading. Se FACEIT ou
// Gamers Club estiverem abertos, não pré-carrega nada e mostra só a tela de bloqueio.
void bootWithAntiCheatGate().finally(render);
