> [!CAUTION]
> **⚠️ IMPORTANTE: baixe o FreeBoost somente por este repositório.**
>
> O único FreeBoost oficial, e o único pelo qual eu me responsabilizo, é o que está em [github.com/PedroNeto05/freeboost](https://github.com/PedroNeto05/freeboost). Baixe o instalador apenas na [página de Releases](https://github.com/PedroNeto05/freeboost/releases) deste repositório. Cópias de qualquer outro site, repositório, link de vídeo ou mensagem não são oficiais e podem conter malware.

# FreeBoost

[English](README.md) | **Português (Brasil)**

Otimizador de PC para Windows 10/11, focado em quem joga CS2, FACEIT e Gamers Club, feito para não interferir em anti-cheat. Disponível em inglês e português do Brasil.

Somente Windows (sem suporte a macOS, Linux ou celular). Feito com Tauri 2 (Rust), React 19 e TypeScript.

## Recursos

- **Painel**: resumo do PC (processador, memória, placa de vídeo e discos), uso de CPU/RAM ao vivo e otimização rápida com os ajustes recomendados.
- **Perfis**: conjuntos prontos de ajustes, como CS2 Competitivo e Máximo Desempenho, com prévia do que vai mudar e do que já está feito.
- **Otimizações**: dezenas de ajustes do Windows (desempenho, jogos, rede, privacidade, aparência e placa de vídeo), cada um com explicação, nível de risco, aviso de anti-cheat quando se aplica e detecção do estado real.
- **Jogos**: perfis recomendados e dicas para os jogos instalados.
- **Counter-Strike 2**:
  - Perfis de vídeo editáveis Equilibrado, Desempenho, Competitivo e Skins, benchmark de FPS opcional e otimizações do Windows.
  - Orientações sobre Reflex ou Anti-Lag 2 no jogo, conforme a placa de vídeo. Compare os ajustes dos drivers AMD e NVIDIA com as recomendações. Aplique e reverta os ajustes AMD com recomendação única. Na NVIDIA é só leitura, e as opções do Painel de Controle não foram testadas em uma placa real. Um perfil do CS2 no Adrenalin pode substituir os valores globais.
  - Copie opções de inicialização individuais ou a linha inteira para a Steam e veja dicas para o jogo. Se quiser, configure o autoexec.cfg para executar a sua CFG, com backup e opção de desfazer.
  - **Mira e HUD**: ajuste mira, viewmodel, radar e HUD com uma prévia aproximada. Importe uma CFG se quiser, inclusive arrastando-a para a tela, e exporte outra só com as suas mudanças, sem perder o resto. Nada é gravado no jogo. A exportação recusa pastas da Steam e do CS2.
  - Um botão flutuante abre o CS2 pela Steam. A Steam precisa estar aberta.
- **Latência de entrada**: a aba Jogos mostra o diagnóstico da taxa de atualização, os ajustes de jogos compatíveis com o Windows e as opções de baixa latência dentro dos jogos.
- **Limpeza**: arquivos temporários e caches. Limpeza e Deep Scan podem limpar caches de shaders do DirectX, NVIDIA, AMD e Intel para resolver problemas ou liberar espaço, não para ganhar FPS. Eles vêm desmarcados e não são apagados com um jogo conhecido aberto ou quando não é possível verificar se há um jogo aberto. A aba Memória RAM lista os apps abertos do maior para o menor uso de memória e fecha os que você escolher (primeiro o fechamento normal para apps com janela; os sem janela só podem ser forçados, com confirmação). Processos do Windows, jogos, launchers, anti-cheats, antivírus e programas de hardware nunca são listados nem fechados.
- **Deep Scan**: encontra arquivos, entradas do registro e pastas órfãs de programas. Confere as pastas selecionadas novamente antes de movê-las para a Lixeira.
- **Hardware & BIOS**: checagens de XMP/EXPO, dual channel, Resizable BAR, taxa de atualização do monitor, Secure Boot, TPM, Isolamento do Núcleo e outras, com o passo a passo de cada uma. Teste a maior taxa de atualização na resolução atual aqui ou na aba Latência do CS2, com reversão automática e backup.
- **Mais leituras da BIOS**: núcleos e threads do processador, pentes e tensão da memória e a conexão PCIe da placa de vídeo, além de guias para as opções que o Windows não lê. Somente leitura.
- **Reparos do Windows**: verifique e repare arquivos do sistema com SFC e DISM, analise o volume do Windows com CHKDSK e encontre entradas locais inválidas no PATH com instruções para corrigi-las.
- **Andamento das ferramentas**: operações demoradas mostram o tempo decorrido e, quando disponível, a porcentagem ou a contagem de itens. O reparo dos arquivos do sistema mostra o DISM e o SFC em etapas separadas.
- **Apps**: programas instalados com o último uso, apps da Microsoft Store dispensáveis e programas que abrem com o Windows. A desinstalação completa deixa você revisar o que sobrou. A automática usa comandos silenciosos compatíveis ou tenta avançar no desinstalador. A barra do lote avisa quando você precisa continuar. As duas usam a Lixeira e fazem backup do registro. Dá para desinstalar vários programas em lote, um de cada vez.
- **Restauração**: pontos de restauração do Windows, backups dos ajustes do Windows e do CS2, as cópias do registro feitas pelo Deep Scan e pela limpeza da desinstalação e a opção **Reverter tudo** para os ajustes do Windows e do driver AMD. Dá para apagar backups do FreeBoost sem uso aqui ou na Limpeza.
- **Temas**: em **Configurações > Geral**, escolha **Seguir o sistema**, **Claro**, **Escuro** (padrão) ou **Verde escuro**. Seguir o sistema acompanha a aparência dos aplicativos do Windows, mesmo com o FreeBoost aberto.
- **Atualização automática**: o app procura uma versão nova ao abrir e pergunta se você quer atualizar.

## Perfis de vídeo do CS2

1. Em **Counter-Strike 2**, escolha **Equilibrado**, **Desempenho**, **Competitivo** ou **Skins**. Cada cartão explica o que o perfil prioriza.
2. Abra **Configurações**, abaixo dos cartões, para ver o que será aplicado. Edite cada opção ou escolha **Manter valor atual** para preservar o valor em uso. Desempenho usa 1024×768 e Competitivo usa 1280×960, ambos em tela cheia 4:3. Equilibrado usa tela cheia em janela em 1920×1080 (16:9). Skins usa a configuração gráfica Muito alto e tela cheia em janela na maior resolução disponível, dando preferência à proporção nativa do monitor. O FPS fica mais baixo. Aplicar mantém a resolução atual se a do perfil estiver indisponível. Os perfis definem o limite de FPS no jogo (fps_max) em 999. Você pode escolher outro valor ou manter o atual. O limite nos menus só muda se você editar. Os perfis ativam Aumentar contraste dos jogadores, que você pode desativar ali.
3. Feche o CS2, a FACEIT e o Gamers Club e mantenha a Steam aberta com a conta conectada. Confira quantos ajustes vão mudar e clique em **Aplicar**. O FreeBoost grava as configurações de vídeo escolhidas e guarda um backup. Use **Reverter vídeo do CS2** para recuperar os valores originais.

Use **Testar e aplicar** para combinar os mesmos ajustes de vídeo com as otimizações do Windows desse perfil e comparar FPS médio e 1% low antes e depois. O teste usa a tela atual nas duas medições. As duas medições rodam sem limite de FPS, e no fim fica o limite no jogo do perfil. Aplique a mudança do limite nos menus antes de testar. O teste exige o mapa CS2 FPS BENCHMARK DUST2 da Oficina e pode pedir um reinício para concluir os ajustes do Windows.

O **Benchmark completo** mostra o que limita o seu FPS no CS2: placa de vídeo, processador, memória ou um limite de FPS. Leva cerca de 18 minutos, abre o CS2 seis vezes e muda a resolução e os gráficos durante o teste. Suas configurações têm backup antes e voltam no fim. Feche a FACEIT, o Gamers Club e outros programas de anti-cheat antes de começar.

O Competitivo prioriza imagem limpa e FPS alto, sem antisserrilhado e com todas as sombras dinâmicas. O Desempenho põe o FPS acima de tudo com a resolução de 1024×768 e sombras dinâmicas só do sol. O Equilibrado usa como referência uma amostra de 31 profissionais do ProSettings e traz MSAA 4x, filtragem anisotrópica 4x e detalhe dos sombreadores alto. [Configurações de jogadores do CS2 no ProSettings](https://prosettings.net/lists/cs2/) · [Guia de vídeo do ProSettings](https://prosettings.net/guides/cs2-options/)

## Segurança com anti-cheat

A regra número um do projeto: o FreeBoost não pode interferir em FACEIT AC, Gamers Club AC, Riot Vanguard, Easy Anti-Cheat nem BattlEye, nem nos arquivos do CS2 e da Steam, salvo as exceções abaixo. O FreeBoost protege os serviços, drivers, pastas e chaves do registro usados por esses anti-cheats, pela Steam e pelos jogos. Operações em serviços, arquivos e registro passam pelas checagens de `src-tauri/src/safety.rs`.

O que o app **nunca** faz:

- Mexer em serviços, drivers, pastas ou chaves de registro de anti-cheats, da Steam ou de jogos, fora das duas exceções do CS2 abaixo. As checagens de `safety.rs` também bloqueiam os serviços do Windows dos quais jogos e anti-cheats dependem.
- Injetar DLL, ler ou editar memória de outro processo, usar test signing, mexer na assinatura de drivers pelo `bcdedit` ou criar regras de IFEO para executáveis de jogos.
- Encerrar jogos à força. Os jogos são fechados com pedido de fechamento de janela (`WM_CLOSE`, o mesmo do Alt+F4 ou do botão X), nunca com término do processo. A lista de processos vem de um snapshot do sistema (Toolhelp), sem abrir handle em processo nenhum. A aba Memória RAM pode forçar o fechamento de apps permitidos e selecionados após confirmação; o ajuste de remoção do OneDrive também força o fechamento do `OneDrive.exe`.

**Exceção aprovada pelo dono:** os perfis do CS2 podem gravar um conjunto limitado de opções gráficas e de tela no `cs2_video.txt` da conta conectada à Steam. Só **Aplicar** grava as opções de tela, conforme o perfil e as suas escolhas. No `cs2_machine_convars.vcfg` da mesma conta, podem mudar só Aumentar contraste dos jogadores (`r_player_visibility_mode`), que os perfis ativam se você não escolher outra coisa, o limite de FPS no jogo (`fps_max`), definido em 999 por padrão, a menos que você escolha outro valor, e o limite nos menus (`fps_max_ui$2`), só quando você o altera. O benchmark, que só roda quando você inicia, também restaura a linha `fps_max` original depois que o mapa da Oficina a altera. O FreeBoost guarda backup dos dois arquivos antes de editá-los, confere cada gravação com `ensure_cs2_config_edit_allowed` e mantém bloqueados os demais arquivos da Steam e do CS2, salvo a exceção do autoexec.cfg abaixo. O benchmark também abre o jogo pela Steam, lê o `console.log` e cria uma tarefa agendada temporária se precisar continuar após um reinício. Ele exige a Steam aberta e a FACEIT e o Gamers Club fechados.

**Segunda exceção aprovada pelo dono:** só o arquivo `autoexec.cfg` da pasta `game\csgo\cfg` do CS2 instalado, e só quando você pede em Opções de inicialização, para o jogo executar a sua CFG. O que já estava no arquivo continua byte a byte: o FreeBoost faz um backup, acrescenta ou atualiza o próprio bloco marcado e consegue tirá-lo depois. A sua CFG nunca é alterada, e a gravação só acontece com o CS2 fechado (conferido de novo logo antes de gravar).

Outras proteções:

- Com a FACEIT ou a Gamers Club abertas, o FreeBoost não altera nada e pede para fechá-las primeiro. Com o Riot Vanguard aberto, só mostra um aviso.
- Ajustes arriscados (como desligar o Isolamento do Núcleo ou mexer no Defender) ficam marcados como perigosos, com aviso de anti-cheat e confirmação.
- Se o cliente da FACEIT (ou o FACEIT AC) estiver instalado, o ajuste Desativar Isolamento do Núcleo fica travado, porque ele desliga a Integridade de Memória (HVCI) e o FACEIT AC não inicia com ela desligada.
- Cada ajuste que você liga ou desliga tem o valor original guardado. "Reverter tudo" restaura esses valores, e o app pode criar um ponto de restauração do Windows antes de ajustes perigosos.

## Instalação

1. Baixe o instalador `FreeBoost_X.Y.Z_x64-setup.exe` somente na [página de Releases](https://github.com/PedroNeto05/freeboost/releases) deste repositório.
2. Execute o instalador. O app é instalado para todos os usuários do PC.

O FreeBoost instalado sempre abre como administrador (o Windows mostra o aviso do Controle de Conta de Usuário). Isso é necessário porque boa parte dos ajustes grava em áreas do sistema: registro da máquina (HKLM), serviços, plano de energia, pontos de restauração e limpeza de pastas do Windows.

Ao desinstalar, a opção **Remover todas as configurações e os backups** (desmarcada por padrão) também apaga os dados locais e os backups do FreeBoost, então use **Reverter tudo** e **Reverter vídeo do CS2** antes se quiser voltar às configurações originais.

### Aviso do Windows SmartScreen

O executável e o instalador do FreeBoost são distribuídos sem assinatura Authenticode, porque o projeto não paga por um certificado de assinatura de código. O Windows pode mostrar "O Windows protegeu o computador". Para continuar, clique em **Mais informações** e depois em **Executar assim mesmo**.

As atualizações automáticas são outra coisa: usam a assinatura do updater do Tauri. Antes de instalar uma atualização, o FreeBoost confere essa assinatura com a chave pública embutida no app e recusa atualização sem assinatura válida.

## Requisitos

- Windows 10 ou 11, 64 bits.
- Microsoft Edge WebView2. Se o WebView2 não estiver instalado, o instalador do FreeBoost precisa de internet para baixá-lo. Para um PC offline, instale o WebView2 com o instalador autônomo Evergreen antes de executar o instalador do FreeBoost.

## Desenvolvimento

### Pré-requisitos

- [Node.js](https://nodejs.org/) (LTS).
- [Rust](https://www.rust-lang.org/tools/install) (stable).
- Visual Studio Build Tools com "Desenvolvimento para desktop com C++" e o WebView2. Veja os [pré-requisitos do Tauri](https://v2.tauri.app/start/prerequisites/).

### Rodando

```powershell
npm install
npm run tauri dev
```

Rode o terminal como administrador, senão os ajustes que precisam de permissão de administrador não funcionam.

Para gerar o instalador localmente: `npm run tauri build`.

### Checagens

Na raiz do projeto:

```powershell
npm run lint           # oxlint
npm run format:check   # oxfmt
npm run i18n:check     # traduções e changelog bilíngue
npm run build          # TypeScript e build do frontend
npm run test           # testes do frontend (Vitest)
```

Em `src-tauri`:

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --lib
```

O `npm install` instala os hooks do Husky. O **pre-commit** verifica lint e formatação dos arquivos em stage, a formatação de alterações em Rust e as traduções quando os arquivos de idioma ou o changelog mudam. O **pre-push** verifica os tipos do TypeScript e roda os testes do frontend e do backend e o Clippy. Nunca use `--no-verify`: corrija o problema. O GitHub Actions roda todas as checagens em pushes e pull requests para a `main`. [Guia de testes](docs/testing.md)

### Estrutura

```
src/                    frontend React
  pages/                uma tela por arquivo (*Page.tsx)
  components/           componentes por tela; ui/ = shadcn/ui
  lib/                  types.ts, api.ts (wrappers do invoke), queries.ts (TanStack Query)
  stores/               estado global (Zustand)
src-tauri/              backend Rust
  src/lib.rs            registra módulos e comandos
  src/safety.rs         checagens anti-cheat de serviços, caminhos e registro
  src/tweaks/           catálogo de ajustes, perfis, backup e reversão
  src/cs2bench/         perfis de vídeo e benchmark do CS2
  src/cs2cfg.rs         exportação de CFG do CS2
  src/gpu_settings/     ajustes dos drivers AMD e NVIDIA
  src/games.rs          detecção de jogos e orientações
  src/apps.rs           apps e programas de inicialização
  src/programs.rs       programas instalados
  src/leftovers.rs      o que as desinstalações Completa e Automática encontram e apagam
  src/usage.rs          uso de programas
  src/restore.rs        pontos de restauração e backups
  src/system.rs         informações do sistema
  src/cleanup/          limpeza
  src/deepscan/         Deep Scan
  src/repair/           reparos do Windows (SFC, DISM, verificação de disco, entradas do PATH)
  src/hardware/         checagens de hardware e BIOS
  src/util/             PowerShell, registro, processos, pastas de dados
```

Os tipos em `src/lib/types.ts`, os wrappers em `src/lib/api.ts` e as structs Rust (serde em camelCase) precisam ficar em sincronia.

### Como contribuir

- **Segurança com anti-cheat.** Todo código que mexe em serviços, processos, arquivos ou registro passa por `safety.rs` (`ensure_service_allowed`, `ensure_path_allowed`, `ensure_registry_allowed`); fechar processos passa por `ensure_process_close_allowed`. Os perfis e o benchmark do CS2 usam `ensure_cs2_config_edit_allowed` para checar cada gravação nas configurações do jogo, e a opção do autoexec.cfg usa `ensure_cs2_autoexec_edit_allowed`. Marque ajustes arriscados como perigosos e inclua um aviso sobre anti-cheat. Pull request que enfraquece essas regras não entra.
- **Bibliotecas em vez de código na mão.** Componentes de UI vêm do shadcn/ui (`npx shadcn@latest add <componente>`); crates e libs React prontas antes de escrever do zero.
- **Leve.** Sem polling desnecessário e sem libs pesadas (nada de recharts, moment ou lodash inteiro). Sem telas de loading: os dados são carregados no boot com TanStack Query.
- **Tema e idioma.** Use cores semânticas (`bg-card`, `text-primary`, `text-warning`...) e garanta que cada tela nova funcione nos temas Claro, Escuro e Verde escuro. Use os arquivos de tradução para os textos da interface em inglês e português do Brasil.

## Release (para mantenedores)

1. Atualize a versão no `package.json` e no `src-tauri/Cargo.toml` (as duas precisam ser iguais).
2. Escreva a seção `## [X.Y.Z]` no `CHANGELOG.md`, com `<!-- lang:en -->` e `<!-- lang:pt-BR -->` em linhas próprias antes das notas de cada idioma. Use um item de texto por linha para a release e para a tela **Novidades** do app.
3. Faça o commit, crie a tag `vX.Y.Z` e envie a tag.

O GitHub Actions roda o CI, confere se as versões batem com a tag e cria uma release em rascunho com o instalador NSIS, a assinatura do updater do Tauri (`.sig`) e o `latest.json`. Revise e publique a release para disponibilizar a atualização.

Guarde a chave privada do updater no secret `TAURI_SIGNING_PRIVATE_KEY` do repositório e a senha, se houver, em `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. A chave privada deve corresponder à chave pública em `src-tauri/tauri.conf.json`.

## Licença

Veja os [avisos de terceiros](THIRD-PARTY-NOTICES.txt) para as dependências incluídas e a [documentação da prévia do CS2](docs/cs2-preview-art.md) para as imagens da Valve.

O FreeBoost é software livre, distribuído sob a GNU General Public License v3.0 (veja o arquivo [LICENSE](LICENSE)). Você pode usar, estudar, modificar e redistribuir o app, mas versões modificadas que forem distribuídas precisam continuar sob a GPL-3.0, com o código-fonte aberto e os avisos de licença mantidos.
