# FreeBoost

App de otimização de PC **exclusivo para Windows 10/11** (sem suporte a macOS/Linux/mobile; instalador NSIS) (foco em gamers de CS2 / FACEIT / Gamers Club).
Tauri 2 + Rust (backend) e React 19 + TypeScript + Vite + Tailwind v4 + shadcn/ui (frontend). App **bilíngue: inglês (`en`) e
português (`pt-BR`)**, com troca de idioma na interface; nada de texto fixo para o usuário (ver regra 7 e `docs/i18n.md`).
Docs do projeto e README principal em inglês (README secundário em pt-BR).

## Regras do projeto (do dono)

1. **Anti-cheat safe, sempre.** Nada pode interferir em FACEIT AC, Gamers Club AC, Vanguard, EAC, BattlEye nem em arquivos do CS2/Steam.
   Todo código que mexe em serviços, processos, arquivos ou registro passa por `src-tauri/src/safety.rs`
   (`ensure_service_allowed`, `ensure_path_allowed`, `ensure_registry_allowed`). Proibido: test signing, bcdedit de assinatura,
   injeção de DLL, editar memória de processos, IFEO de executáveis de jogos, parar serviços protegidos.
   Tweaks arriscados (Isolamento do Núcleo, Defender) só com `risk: Dangerous` + `anticheat_warning`.
   **Exceção aprovada pelo dono:** os perfis de vídeo do CS2 (`src-tauri/src/cs2bench/`) podem editar o
   `cs2_video.txt` da conta Steam ativa (linhas de `CS2_VIDEO_KEYS`) e, no `cs2_machine_convars.vcfg`, o contraste dos
   jogadores (`r_player_visibility_mode`, ativado pelos perfis; o usuário pode desativar). Cada perfil define a
   tela (`CS2_SCREEN_KEYS`: modo de exibição, proporção, resolução e taxa). O usuário pode alterá-la ou manter a atual.
   A tela só muda pelo Aplicar. Os perfis definem `fps_max` em 999; o usuário pode escolher
   outro valor ou manter o atual. `fps_max_ui$2` só muda quando o usuário escolhe. Sempre com backup e validação de
   `safety::ensure_cs2_config_edit_allowed`. Brilho, monitor e `cs2_user_*` nunca. Somente o benchmark pode restaurar
   o `fps_max` e o `cl_hud_telemetry_frametime_show` que o mapa zera, ler o `console.log` e criar a tarefa `\FreeBoost\ResumeBenchmark`.
   **Exceção aprovada pelo dono em 29/12/2026:** entre os benchmarks, só o completo pode mudar a tela e os gráficos
   temporariamente, com backup em disco antes da primeira mudança e devolução após cada rodada ou na recuperação.
   Toda gravação exige o CS2 fechado e passa por `safety::ensure_cs2_config_edit_allowed`. Mudanças posteriores do
   usuário são preservadas. As restrições dos outros arquivos e do benchmark atual continuam valendo.
   Outra exceção aprovada pelo dono: só o arquivo `autoexec.cfg` da pasta cfg do CS2 instalado, e só o bloco do FreeBoost dentro dele (`safety::ensure_cs2_autoexec_edit_allowed`, com o jogo fechado).
   `ensure_path_allowed` continua bloqueando todo o resto da Steam/CS2. Fecha o jogo só com `WM_CLOSE` (nunca mata processo).
2. **Bibliotecas em vez de código na mão.** Se existe lib React/crate que resolve, use. Componentes de UI: shadcn/ui
   (`npx shadcn@latest add <comp>`). Nunca escreva à mão componente que o shadcn já tem.
3. **Projeto/arquivos iniciais só via ferramentas** (create-tauri-app, shadcn CLI, `cargo add`, `npm run tauri add`).
4. **Leve e eficiente.** Sem polling desnecessário, sem libs pesadas (nada de recharts/moment/lodash inteiro).
5. **Sem telas de loading.** Estado global com Zustand, dados com TanStack Query (`src/lib/queries.ts`), prefetch no boot
   (`prefetchAll`). Trocar de tela tem que ser instantâneo. Nada de `React.lazy` nas páginas.
6. **Temas:** Seguir o sistema, Claro, Escuro (padrão) e Verde escuro. Use só cores semânticas.
   Toda tela nova deve funcionar nos temas claro e escuros.
7. **Tudo em inglês e português (i18n).** Nenhum texto visível fixo no código (React ou Rust): frontend com
   `t()` do react-i18next e chaves em `src/locales/{en,pt-BR}/<área>.json`; backend com `t!` do rust-i18n e chaves em
   `src-tauri/locales/<área>.yml` (as duas línguas no mesmo arquivo). Toda chave nova nos dois idiomas; cada área só
   mexe nos próprios arquivos de tradução. Formatação de número/data/tamanho só via `src/lib/format.ts`. Notas do
   `CHANGELOG.md` com as metades `<!-- lang:en -->` e `<!-- lang:pt-BR -->`. Convenções, glossário e tom: `docs/i18n.md`.
8. **Todo bug corrigido ganha teste de regressão.** Bug achado em QA, revisão, teste ao vivo ou pelo dono só é
   corrigido junto com um teste que falharia sem a correção (para nunca mais voltar). Se for impossível testar
   (visual puro, hardware real), diga isso explicitamente no relatório e no commit.

## Estrutura

- `src-tauri/src/lib.rs` — registra módulos e comandos.
- `src-tauri/src/{tweaks,cleanup,deepscan,memory}/` — ajustes, limpeza, Deep Scan e memória RAM.
- `src-tauri/src/{cs2bench,gpu_settings,hardware,repair}/` — vídeo e benchmark do CS2, driver, hardware e reparos.
- `src-tauri/src/cs2cfg.rs`, `src-tauri/src/backups.rs` — CFG do CS2 e backups do FreeBoost.
- `src-tauri/src/{system,restore,apps,games}.rs` — sistema, restauração, aplicativos e jogos.
- `src-tauri/src/{programs,leftovers}.rs` — programas instalados e restos da desinstalação completa.
- `src-tauri/src/util/` e `src-tauri/src/safety.rs` — utilitários e validações de segurança.
- `src/lib/types.ts`, `src/lib/api.ts` — tipos e chamadas ao backend; mantenha-os em sincronia com as structs Rust.
- `src/pages/` — telas, incluindo `Cs2Page.tsx` e `RepairPage.tsx`.
- `src/components/games/` e `src/previa/` — componentes de jogos e prévia do CS2.
- `src/stores/` — estado global com Zustand.
- `src/locales/` e `src-tauri/locales/` — traduções; inicialização em `src/lib/i18n.ts` e `src-tauri/src/i18n.rs`.
- `docs/` — guias de testes, i18n, arte da prévia do CS2, driver gráfico e leituras da BIOS.

## Comandos

- `npm run tauri dev` — app em desenvolvimento; use terminal como administrador para os ajustes.
- `npm run tauri build` — gera o instalador.
- `cd src-tauri; cargo check` / `cargo test --lib` — verificação e testes do backend.
- `npx tsc --noEmit` — checa tipos do frontend e chaves de tradução.
- `npm run test` / `npm run test:watch` — testes do frontend; guia em `docs/testing.md`.
- `npm run i18n:check` — confere traduções do frontend e CHANGELOG; `cargo test --lib i18n` confere as do backend.
- `npm run lint` / `npm run lint:fix` — oxlint.
- `npm run format` / `npm run format:check` — oxfmt; `cargo fmt` formata Rust.
- `npm run notices:generate` / `npm run notices:check` — gera / confere avisos de dependências.

Hooks do husky (instalados pelo `npm install`): **pre-commit** roda oxlint + oxfmt nos arquivos staged (lint-staged) e
`cargo fmt --check` se houver `.rs` (e `i18n:check` se mudar `src/locales` ou o `CHANGELOG.md`); **pre-push** roda `tsc --noEmit`, `npm run test`, os testes de `scripts/` com `node --test`, `cargo clippy --all-targets -- -D warnings` e
`cargo test --lib`. Nunca use `--no-verify`: corrija o problema. O CI (`.github/workflows/ci.yml`) repete tudo em
push/PR na `main`. Enviar a tag `v<versão>` dispara `release.yml`, que gera e confere o instalador NSIS num Release em rascunho (guia: `docs/releasing.md`).

No Windows, o PATH desta máquina não carrega scoop automaticamente em shells novos; se `cargo`/`npm` não forem encontrados:
`$env:Path = [Environment]::GetEnvironmentVariable('Path','User') + ';' + [Environment]::GetEnvironmentVariable('Path','Machine'); $env:CARGO_HOME=[Environment]::GetEnvironmentVariable('CARGO_HOME','User'); $env:RUSTUP_HOME=[Environment]::GetEnvironmentVariable('RUSTUP_HOME','User')`
