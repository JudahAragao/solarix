# Design — Múltiplos arquivos `.rsx` + importação de CSS (adendo v0.2.0)

Data: 2026-12-30
Status: aprovado pelo proprietário (Proposta 1-A e Proposta 2-A), aguardando
builder check e plano de implementação.

## 1. Intenção e porquê

O contrato v0.2.0 hoje compila **um único** `.rsx` (`app.source`) e não tem
nenhum mecanismo de CSS. Este adendo adiciona duas capacidades mantendo a
versão 0.2.0 e todas as invariantes:

1. **Componentes em arquivos `.rsx` separados** — `src/menu.rsx` importado em
   `src/app.rsx` com `mod menu; use menu::Menu;` (sintaxe Rust, sem sintaxe
   nova).
2. **Importação de CSS dentro do `.rsx`** — diretiva de topo
   `css!("menu.css")` embute o CSS na saída gerada; o documento recebe um
   único `<style data-solarix-css="…">` no `<head>`.

Por quê: sem isso, todo o app vive em um arquivo só e não há forma contratada
de estilizar componentes.

## 2. Goals

- `mod menu;` + `use menu::Menu;` em `app.rsx` funciona em cliente (WASM) e
SSR, em `solarix dev`, `solarix build` (ssr e static) e produção, com a mesma
árvore de módulos nos dois alvos.
- `css!("rel/path.css")` como item de topo em qualquer `.rsx` da árvore:
injeção única por chave no `<head>`, adotado na hidratação, atualizado no HMR
sem reload.
- Determinismo: mesma fonte → mesma saída, ordem de estilos estável
(descoberta em profundidade, ordem de origem).
- As mudanças de contrato entram no mesmo change set (AGENTS.md §14).

## 3. Non-goals (fora do escopo deste adendo)

- CSS modules / escopo de classes / hashing de nomes.
- `@import` de terceiros, pré-processadores (Sass/Less), rewrite de `url()`.
- Corpo inline em `css!` (só caminho de arquivo em string literal).
- Sintaxe JSX-like `import Menu from "./menu.rsx"`.
- Compilar `.rsx` fora da árvore de módulos alcançável a partir do entrypoint.
- Suporte a múltiplos arquivos no CLI single-file `solarix-c` nem no padrão
  `build.rs` dos exemplos (continuam single-file; documentado).
- HMR por módulo: qualquer mudança continua reconstruindo a geração inteira
  (comportamento atual do watcher).
- Servir `.css` como asset com hash / `<link rel="stylesheet">`.

## 4. Restrições

- AGENTS.md: `rustc` autoritativo; sem sintaxe nova onde Rust resolve; saída
  determinística; hidratação estrita valida só dentro do root; sem novas
  dependências; escopo `src/generated/` é build-owned.
- Hidratação: estilos precisam ficar **fora** do `<div id="root">` — o SSR
  renderiza apenas o conteúdo interno do root, logo o CSS vai no `<head>`
  via montador de documento, nunca como irmão do conteúdo SSR.
- O pipeline de geração (cliente + SSR) deve continuar compilando a mesma
  fonte duas vezes sem divergir de slot IDs.

## 5. Abordagens consideradas

### 5.1 Layout de saída multi-arquivo

- **(A) Espelho por alvo com entrada `mod.rs` — ESCOLHIDA.**
  `src/generated/client/mod.rs` + espelho (`client/menu.rs`,
  `client/menu/item.rs`…); `src/generated/ssr/mod.rs` + espelho idêntico;
  `src/generated/styles.rs` compartilhado. O `mod menu;` original é preservado
  sem reescrita; o rustc resolve tudo pelas regras nativas.
  Spike validou: `mod` dentro de `include!` resolve relativo ao arquivo
  incluído; submódulo de arquivo real segue a regra `foo.rs` → `foo/`.
- **(B) Reescrever `mod name;` → `#[path = "…"]`** — rejeitada: mágica no
  compilador, depende do span dentro de `include!`, mais um eixo de teste.
- **(C) Saída achatada única compartilhada entre alvos** — rejeitada: colisão
  de tipo (`DomNode` vs HTML) entre cliente e SSR.

### 5.2 Entrega do CSS

- **(A) CSS embutido + `<style>` no `<head>` — ESCOLHIDA.** Sem pipeline de
  assets; funciona igual em dev, SSR, static e produção; troca ao vivo no HMR.
- **(B) Asset + `<link>` com hash** — rejeitada: exige manifesto, MIME,
  rota nova no servidor; benefício irrelevante no tamanho alvo.

### 5.3 Sintaxe do import de CSS

- **(A) `css!("caminho.css");` como item de topo — ESCOLHIDA.** Item Rust
  comum; o compilador reconhece a macro em posição de topo; diagnóstico
  próprio se aparecer em posição inválida.
- **(B) Atributo em tag (`<style href=…>`)** — rejeitada: mistura CSS com o
  modelo de nodes/templates e criaria um node dinâmico novo.

## 6. Design decidido

### 6.1 Descoberta e compilação multi-arquivo

- Entrada = `[app] source` (inalterado, ex. `src/app.rsx`).
- O compilador passa a reportar no artefato os decls de módulo de topo
  (`mod name;` / `pub mod name;`) — o CLI resolve `name` para
  `<dir do declarante>/name.rsx` **ou** `<dir>/name/mod.rsx` (forma
  diretório, aceita pelo rustc). Descoberta transitiva a partir do entry;
  só arquivos alcançáveis são compilados.
- Se nenhuma das formas `.rsx` existir (inclusive havendo `name.rs` puro),
  o CLI emite diagnóstico explícito `E-MOD-SOURCE` apontando o decl e o
  arquivo esperado — nunca deixa o rustc falhar com caminho
  `src/generated/…` confuso, e nunca copia `.rs` puro para os espelhos
  (caminhos relativos/`include_str!` dentro dele quebrariam e o conteúdo
  estaria sujeito a um alvo que ele pode não suportar). Workaround
  documentado: transformar em `.rsx` ou declarar o módulo a partir de um
  arquivo escrito à mão (`src/client.rs`).
- Saída: `src/generated/client/mod.rs` (entrada) + espelho da árvore sob
  `src/generated/client/`; idem `src/generated/ssr/`. O `include!` nos
  templates do scaffold muda para `include!("generated/client/mod.rs")` e
  `include!("../generated/ssr/mod.rs")`.
- `use menu::Menu;` funciona por uniform paths no mesmo escopo do `mod`
  (spike confirmado). `mod name;` sem `name.rsx` e sem `name.rs` continua
  sendo erro do próprio rustc (mensagem aponta `src/generated/…`, aceitável;
  documentar).
- Watcher: passa a observar também `.css` (além de `.rsx`), com as mesmas
  regras de ignore (generated/target/.git). Qualquer mudança continua
  gerando uma geração nova completa.
- `solarix-c` single-file e os `build.rs` dos exemplos: inalterados.

### 6.2 Diretiva `css!`

- Sintaxe: `css!("caminho/relativo.css");` no topo do `.rsx`, caminho
  relativo ao diretório do próprio `.rsx`.
- O compilador reconhece `css!` fora de strings/comentários/chars:
  - em posição de topo → lê o arquivo no tempo de compilação;
  - em posição aninhada → diagnóstico acionável (`css!` só é suportado como
    item de topo);
  - literal que não é string simples, arquivo inacessível → diagnóstico com
    arquivo/linha/coluna/span e código `E-CSS-*`.
- O artefato carrega `styles: Vec<(key, content)>` na ordem de descoberta
  (arquivos em profundidade, `css!` em ordem de origem), deduplicados por
  chave. **Chave = caminho do CSS relativo à raiz do projeto com `/`**
  (ex.: `src/menu.css`) — assim dois `.rsx` que importam o mesmo arquivo
  geram uma entrada só.
- O compilador ganha acesso a sistema de arquivos **só** para `css!`
  (leitura relativa ao diretório do `.rsx` declarante — assinatura ganha
  base path implícita pelo próprio caminho fonte que já recebe). O artefato
  carrega, para cada entrada, o caminho resolvido **e o span** do literal.
- O caminho resolvido deve permanecer dentro da raiz do projeto; fora →
  diagnóstico `E-CSS-PATH` emitido **pelo compilador** (ele normaliza a
  partir do parâmetro `file`, que é sempre relativo à raiz — o CLI garante
  isso ao passar os caminhos), com span do literal. O artefato carrega a
  chave já normalizada.
- `solarix-c` (single-file) aceita `css!`: o código gerado embute a própria
  lista como `pub static __SOLARIX_CSS: &[(&str, &str)]` (com
  `#[allow(dead_code)]` quando não consumida) — conteúdo disponível, sem
  pipeline de injeção. No pipeline completo, cada arquivo gerado mantém
  esse const e o agregador é o `styles.rs` escrito pelo CLI a partir dos
  artefatos (não por parsing da saída).
- O CLI grava `src/generated/styles.rs`:

  ```rust
  pub static SOLARIX_STYLES: &[(&str, &str)] = &[("src/menu.css", "…")];
  ```

### 6.3 Injeção no documento

- **Cliente**: `src/client.rs` ganha `include!("generated/styles.rs");` e
  chama `solarix::dom::inject_styles(SOLARIX_STYLES)` no início de `mount()`
  e `hydrate()`. Comportamento de `inject_styles` por chave:
  1. existe `<style data-solarix-css="key">` com conteúdo igual → adota (não
     faz nada);
  2. existe com conteúdo diferente → atualiza o texto (é o caso do HMR);
  3. não existe → cria no `<head>`, na ordem da lista.
  Dedup por chave garantida na agregação. Ao final, remove do `document`
  quaisquer `<style data-solarix-css>` cuja chave não esteja mais na lista
  (css removido entre gerações).
- **SSR/dev/produção**: os montadores de documento existentes em
  `solarix-cli` (caminhos que hoje resolvem/injetam o shell — dev server,
  `run_ssr_server`, `render_production_shell`, prerender) passam a injetar
  as tags de estilo antes de `</head>`, mesma ordem e chave. O conteúdo é
  escapado para contexto de `<style>`: toda ocorrência de `</` vira `<\/`
  (em CSS válido `<` só aparece dentro de strings, onde `\/` é escape
  válido de `/`), espelhando a regra de payloads em `<script>`.
- **Hidratação**: estilos ficam no `<head>`, fora do root validado — nenhuma
  mudança na validação estrita. O cliente adota pelo atributo.
- **HMR**: troca de `.css` → geração nova → root HMR (dispose + mount) →
  `inject_styles` atualiza só o conteúdo alterado, sem reload de página.
- **`solarix build`**: `render_production_shell` injeta no shell; no modo
  static o prerender continua sendo só o corpo do documento.

### 6.4 Pontos de contrato a atualizar (mesmo change set, AGENTS.md §14)

| Documento | Mudança |
|---|---|
| `IMPLEMENTATION_CONTRACT_ADDENDUM.md` | decisões novas: árvore de módulos multi-`.rsx`, layout `generated/{client,ssr}`, diretiva `css!`, injeção no head |
| `AGENTS.md` | §11.1 autoriza as duas capacidades; §5 (regras do compilador: `css!`, decls de módulo) |
| `DEV_SERVER_SPEC.md` | `app.source` deixa de ser "single entrypoint" (vira raiz da árvore); watcher observa `.css`; injeção de estilo no head; gates de teste |
| `COMPILER_SPEC.md` | `css!`, reporte de `mod`s, estilos no artefato |
| `DOM_RUNTIME_SPEC.md` | `inject_styles` (cliente): adotar/atualizar/criar por chave, poda de chaves obsoletas |
| `IMPLEMENTATION_PLAN.md` / `IMPLEMENTATION_QUESTIONNAIRE.md` | registro do adendo (o addendum prevalece) |
| `SOLARIX_ALL_SPECS.md` | regenerado por `scripts/generate-all-specs.sh` |
| `MIGRATION_GUIDE_v0.2.0.md` / `RELEASE_NOTES_v0.2.0.md` | nota do adendo |

### 6.5 Migração de apps scaffoldados

O v0.2.0 **não foi publicado** (crates.io só tem 0.1.0) — nenhum shim de
compatibilidade. Os caminhos de `include!` nos templates do scaffold mudam
(`generated/app_client.rs` → `generated/client/mod.rs`; `app_ssr.rs` →
`ssr/mod.rs`). Um app scaffoldado antes desta mudança quebra no próximo
`cargo run` com "couldn't read generated/app_client.rs"; o `solarix dev`
detecta o include obsoleto em `src/client.rs`/`src/bin/solarix-ssr.rs` e
falha com diagnóstico apontando `MIGRATION_GUIDE_v0.2.0.md` (a correção é
regenerar os templates ou editar dois `include!`). A guide documenta a
troca.

## 7. Testes mínimos (portões da §13)

- E2E: **o scaffold padrão não muda** (continua só `app.rsx`, sem demo);
  o teste de scaffold cria `menu.rsx` + `menu.css` com `css!` por cima do
  scaffold e verifica: `cargo run` sobe, SSR retorna o `<style>` no `<head>`
  antes do root, o cliente hidrata sem erro, e editar `menu.css` dispara
  geração nova. Gate de produção sem material de dev inalterado.

- Compilador: fixtures compile-pass/fail — `css!` válido, arquivo ausente,
  literal inválido, `css!` aninhado, `mod` reportado, ordem/dedup de estilos
  no artefato, saída `solarix-c` com `__SOLARIX_CSS`.
- CLI: descoberta transitiva (entry → menu → item), forma `name/mod.rsx`,
  layout espelhado nos dois alvos, `E-MOD-SOURCE` para `mod` sem `.rsx`,
  `styles.rs` agregado, caminho fora do projeto rejeitado com span,
  detecção de include obsoleto pós-migração, watcher dispara com `.css`,
  shell de dev/build contém os `<style>` com chave e escape.
- SSR: escape de `</style`, ordem determinística, saída de corpo intacta
  (estilos não aparecem dentro do root).
- DOM (wasm): `inject_styles` — cria, dedup, adota igual, atualiza diferente
  (HMR), poda chave obsoleta.

## 8. Riscos conhecidos

- Padrão de `include!` validado por spike em rustc do toolchain do projeto
  (rust-toolchain.toml); se o toolchain mudar, o teste E2E do scaffold pega.
- Existe mais de um caminho de montagem de documento no `solarix-cli`; os
  dois pontos já estão mapeados (`render_html`, `render_production_shell`),
  mas um teste por modo (dev ssr on/off, build ssr/static) garante que
  nenhum caminho fica sem estilo ou com estilo duplicado.
- Reescrita de paths em testes existentes do CLI (asserts em
  `src/generated/app_client.rs`) — churn esperado e aceito.

## 9. O que fica para o builder

- Posicionar a injeção de estilos nos **dois** pontos de montagem de
  documento já mapeados: `render_html` (dev, ssr on/off — acompanha
  `inject_dev_block`) e `render_production_shell` (build, ssr/static).
  `run_ssr_server` não muda: o filho só substitui `__SOLARIX_SSR_CONTENT__`
  num shell que já contém os estilos.
- Passar os estilos da etapa de compilação até `render_html` (hoje essa
  função recebe root/config/generation — a geração corrente precisa
  carregar os artefatos).
- Detalhar o reconhecimento de `css!` usando o scanner/estados léxicos
  existentes (sem regex solta sobre o fonte).
- Generalizar o remapping de diagnósticos gerado→`.rsx` do `run_cargo_build`
  para os múltiplos arquivos espelhados (mesmo par `generated_file`/
  source-map, um por arquivo alcançado).
- Escolher o padrão de teste DOM existente (wasm-bindgen-test já usado no
  repo) para `inject_styles`.
- Decidir nomes de códigos de diagnóstico `E-CSS-*`/`E-MOD-SOURCE`
  seguindo o padrão atual.
