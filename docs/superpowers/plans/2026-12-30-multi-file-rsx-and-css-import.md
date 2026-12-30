# Multi-file `.rsx` + `css!` Import Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Adicionar ao v0.2.0 (a) importação de componentes `.rsx` separados via `mod name; use name::X;` e (b) importação de CSS via diretiva `css!("arquivo.css")`, com injeção única no `<head>`, sem mudar a versão.

**Architecture:** O compilador ganha um pre-pass léxico que reconhece `css!` e decls `mod` no nível de topo, lê o CSS no tempo de compilação e devolve `styles`/`modules` no artefato. O `solarix-cli` passa a compilar a árvore de módulos alcançada a partir de `[app] source`, espelhando-a em `src/generated/client/` e `src/generated/ssr/` (entrada = `mod.rs`, resolução nativa do rustc dentro do `include!` — validada por spike), agrega `src/generated/styles.rs`, e injeta `<style data-solarix-css>` no `<head>` nos dois pontos de montagem de documento. O cliente adota/atualiza/poda estilos em `mount`/`hydrate`.

**Tech Stack:** Rust 2024, `std` apenas (nenhuma dependência nova), `web-sys`/`wasm-bindgen` para `inject_styles`, `wasm-bindgen-test` para testes DOM, testes em `tempdir` para o CLI.

**Spec:** `docs/superpowers/specs/2026-12-30-multi-file-rsx-and-css-import-design.md` (obrigatório ler junto — este plano argumenta a partir dele).

## Global Constraints

- Versão continua **0.2.0**; nenhuma invariância v0.1.0 é relaxada (AGENTS.md §3).
- Sem novas dependências em nenhum `Cargo.toml`.
- Saída determinística: mesma fonte → mesmos bytes; ordem de estilos = ordem de descoberta (entry primeiro, `css!` em ordem de origem, dedup por chave mantendo a primeira).
- Chave de estilo = caminho do CSS relativo à raiz do projeto com `/` (ex.: `src/menu.css`); escaping de HTML em contexto `<style>`: toda ocorrência de `</` vira `<\/` **somente** na montagem do documento (não no código gerado).
- Códigos de diagnóstico novos: `E-CSS-SYNTAX`, `E-CSS-POSITION`, `E-CSS-FILE`, `E-CSS-PATH`, `E-CSS-BASE`, `E-MOD-SOURCE`, `E-SCAFFOLD-STALE` — todos com arquivo/linha/coluna/span e mensagem acionável.
- `src/generated/` continua build-owned; nunca servir `.css`/`.rsx` como rota nova.
- Nenhum `unwrap`/`expect` em caminhos de input do usuário, fs ou DOM.
- Layout gerado (decisão do design §6.1): entrada em `src/generated/{client,ssr}/mod.rs`, irmãos espelhados sob o mesmo diretório, `src/generated/styles.rs` compartilhado (só o cliente o consome).

## Review Focus

Estes são os modos de falha que o design implica mas que nenhum task cobre sozinho — cada linha aponta o teste que a prende:

1. **Diagnóstico do rustc vindo de um `.rsx` aninhado precisa remapear para o `.rsx` certo** (hoje `cargo_diagnostics` aceita um único `generated_file`) → teste no Task 5: erro de tipo forçado em `menu.rsx` deve reportar `file = src/menu.rsx`.
2. **Estilos nunca podem cair dentro do `<div id=root">`** (quebraria hidratação estrita) → teste no Task 5: HTML de dev/build tem `<style>` antes do root, e o conteúdo SSR (token `__SOLARIX_SSR_CONTENT__`) não contém `<style>`.
3. **HMR**: conteúdo de `<style>` mudou → atualiza sem reload; chave removida → poda → teste wasm no Task 3 (`inject_styles` atualiza diferente, mantém igual, poda ausente).
4. **Falsos positivos do scan léxico**: `css!`/`mod` dentro de string, comentário, char, raw string, macro com body, identificador (`model`), acesso de campo (`x.css`) → testes nos Tasks 1 e 2.
5. **Determinismo do pipeline**: duas execuções de `compile_tree` sobre a mesma fonte produzem árvore gerada byte-a-byte idêntica e mesma ordem de estilos → teste no Task 4.

---

### Task 1: Compilador — API `compile_artifact_at`, campos novos do artefato e diretiva `css!`

**Files:**
- Modify: `crates/solarix-compiler/src/lib.rs` (API, `CompileArtifact`, pré-pass)
- Create: `crates/solarix-compiler/src/directives.rs` (scan léxico de `css!`)
- Modify: `crates/solarix-compiler/src/main.rs` (usar a API com base)
- Test: `crates/solarix-compiler/tests/compiler.rs`

**Interfaces:**
- Consumes: `Diagnostic::at(file, source, span, code, message)` (existente), `Target` (existente).
- Produces (usados pelos Tasks 4/5/6):
  ```rust
  pub fn compile_artifact_at(
      source: &str, file: &str, base: Option<&Path>, target: Target,
  ) -> Result<CompileArtifact, Vec<Diagnostic>>;
  // compile_artifact(source, file, target) passa a delegar com base = None.

  pub struct CompileArtifact {
      pub code: String,
      pub source_map: Vec<SourceMapEntry>,
      pub modules: Vec<ModuleDecl>,   // Task 2 preenche; Task 1 já adiciona o campo
      pub styles: Vec<StyleEntry>,
  }
  pub struct StyleEntry { pub key: String, pub content: String, pub line: usize, pub column: usize }
  ```
  `StyleEntry.key` = caminho relativo à raiz normalizado a partir de `file` (parâmetro, ex. `"src/app.rsx"`) + literal do `css!`; `content` = conteúdo lido via `base.join(literal)`.
  `main.rs` do `solarix-c` passa a chamar `compile_artifact_at(&source, &input_display, input.parent(), target)` e escreve `.code`.

- [ ] **Step 1: Escrever os testes falhando** (em `tests/compiler.rs`; usa `tempdir` como os fixtures existentes):
  - `css_directive_embeds_stylesheet_and_reports_style`: `src/app.rsx` com `css!("app.css");` + `base` apontando para dir com `app.css` → artefato tem `styles == [("src/app.css", conteúdo)]`, `code` **não** contém `css!`, contém `pub static __SOLARIX_CSS` com o conteúdo.
  - `css_directive_missing_file_diagnoses`: arquivo inexistente → `Err` com `code == "E-CSS-FILE"`, `line/col` apontando o literal.
  - `css_directive_non_string_literal_diagnoses`: `css!(42);` → `E-CSS-SYNTAX`.
  - `css_directive_nested_position_diagnoses`: `fn f() { css!("x.css"); }` → `E-CSS-POSITION`.
  - `css_directive_in_string_or_comment_is_ignored`: fonte contendo `// css!("a.css");` e `let s = "css!(\"b.css\")";` → `styles` vazio, `css!` preservado no código.
  - `css_directive_path_escape_diagnoses`: `css!("../fora.css")` → `E-CSS-PATH`.
  - `css_without_base_diagnoses`: `compile_artifact` (sem base) + `css!` → `E-CSS-BASE`.
  - `css_directive_without_semicolon_diagnoses`: `css!("a.css")` sem `;` → `E-CSS-SYNTAX`.
  - `css_multiple_directives_single_const`: dois `css!` no mesmo arquivo → um único `__SOLARIX_CSS` com as duas entradas na ordem de origem.
  - `css_content_multiple_css_files` (ordem): chamada duas vezes com files diferentes → ordem = ordem de origem.
- [ ] **Step 2: Rodar e ver falhar**
  Run: `cargo test -p solarix-compiler --test compiler css_`
  Expected: FAIL (símbolo `compile_artifact_at` não existe / campos ausentes).
- [ ] **Step 3: Implementar `directives.rs`**
  Pré-pass sobre o fonte com máquina de estados (reusar os padrões de `lex.rs` para string normal/raw/byte, char, lifetime, comentário de linha e bloco aninhado — **regex sobre o fonte é proibido**, AGENTS §5.1): a profundidade de `{}` é contada fora desses estados; `css` como palavra inteira seguida de `!` (não preceded por `.` nem parte de outro identificador) com profundidade 0 inicia a diretiva; parse de `(` literal-string simples `)` `;`. Retorna `Vec<CssDirective { span, literal, line, column }>` + diagnósticos `E-CSS-*` nas posições erradas. `css!` reconhecido é **substituído** na saída: a primeira ocorrência vira o `pub static __SOLARIX_CSS: &[(&str, &str)] = &[…]` (conteúdo como literal Rust via `format!("{:?}", content)`), as demais viram vazio. Literal escapado com `#[allow(dead_code)]`.
- [ ] **Step 4: Normalização de caminho e leitura**
  `key` = `Path::new(file).parent()` + literal, normalizado lexicalmente (componentes `ParentDir` com pop; pop além do começo, caminho absoluto ou vazio → `E-CSS-PATH` com span). Leitura: `fs::read_to_string(base.join(literal))` → falha → `E-CSS-FILE` (mensagem cita o caminho e sugere verificar o literal). `base == None` → `E-CSS-BASE` antes de qualquer leitura. `compile_artifact_at` orquestra: chama o scan, aplica a substituição no fonte **antes** do fluxo normal de codegen (o `code` final sai do pipeline existente), e coleta `styles` na ordem de origem. `compile_artifact` vira wrapper com `base = None`.
- [ ] **Step 5: Rodar e ver passar**
  Run: `cargo test -p solarix-compiler --test compiler css_` → PASS; depois `cargo test -p solarix-compiler` completo → PASS (nenhum teste existente quebra).
- [ ] **Step 6: Commit**
  `git add crates/solarix-compiler && git commit -m "compiler: css! directive with artifact styles"`

---

### Task 2: Compilador — decls de módulo no artefato

**Files:**
- Modify: `crates/solarix-compiler/src/directives.rs` (mesmo pré-pass do Task 1)
- Modify: `crates/solarix-compiler/src/lib.rs` (`ModuleDecl`)
- Test: `crates/solarix-compiler/tests/compiler.rs`

**Interfaces:**
- Consumes: infra do pré-pass do Task 1.
- Produces (usado pelo Task 4):
  ```rust
  pub struct ModuleDecl { pub name: String, pub line: usize, pub column: usize }
  // CompileArtifact.modules: decls em ordem de origem
  ```

- [ ] **Step 1: Testes falhando** (em `tests/compiler.rs`):
  - `module_decls_reported_in_source_order`: `mod menu;\npub mod ui;\n` → `modules == ["menu", "ui"]` com line/col corretos.
  - `inline_mod_not_reported`: `mod menu { }` → vazio.
  - `mod_in_string_or_macro_not_reported`: `println!("mod x;")` e `macro_rules! m { () => { mod q; }; }` → vazio.
  - `path_attributed_mod_not_reported`: `#[path = "other.rs"] mod menu;` → vazio (o rustc resolve sozinho).
  - `identifier_containing_mod_not_reported`: `let model = 1;` e `use a::modern;` → vazio.
  - `mod_decl_preserved_in_output`: `mod menu;` aparece literalmente no `code` gerado (sem reescrita).
- [ ] **Step 2: Rodar e ver falhar**
  Run: `cargo test -p solarix-compiler --test compiler module_` → FAIL.
- [ ] **Step 3: Implementar no mesmo pré-pass**
  Palavra `mod` inteira com profundidade 0, opcionalmente precedida de `pub`/`pub(...)` e de atributos `#[...]`; o que vem depois do identificador é `;` (registra) ou `{` (inline, não registra). Se um atributo `#[path` termina logo antes (espaço/comentário permitido entre), não registra. `line/column` = offsets do span via `line_column` existente. Nada é reescrito no código.
- [ ] **Step 4: Rodar e ver passar**
  Run: `cargo test -p solarix-compiler` → PASS.
- [ ] **Step 5: Commit**
  `git add crates/solarix-compiler && git commit -m "compiler: report top-level module decls in artifact"`

---

### Task 3: DOM — `inject_styles`

**Files:**
- Modify: `crates/solarix-dom/src/lib.rs` (função nova; ou módulo `styles.rs` se o lib.rs estiver grande demais — padrão do crate: funções soltas em lib.rs)
- Test: `crates/solarix-dom/tests/dom.rs` (padrão `#[wasm_bindgen_test]` existente)

**Interfaces:**
- Consumes: `web_sys`/`js_sys` já usados pelo crate.
- Produces (usado pelo Task 6):
  ```rust
  pub fn inject_styles(styles: &[(&str, &str)]) -> Result<(), JsValue>;
  ```

- [ ] **Step 1: Testes falhando** (em `tests/dom.rs`, seguindo o estilo dos testes existentes; cada teste limpa `document.head` ao fim):
  - `inject_styles_creates_tags_in_order`: duas chaves → dois `<style data-solarix-css="k">` no head, na ordem dada, conteúdo = valor.
  - `inject_styles_adopts_identical_content`: chamar duas vezes com o mesmo conteúdo → continua com um tag (idêntico, sem duplicar).
  - `inject_styles_updates_changed_content`: pré-existente com conteúdo velho → texto substituído pelo novo (caso HMR).
  - `inject_styles_prunes_removed_keys`: dois tags existentes, lista nova só com uma chave → a outra é removida do documento.
- [ ] **Step 2: Rodar e ver falhar**
  Run: `cargo test -p solarix-dom --target wasm32-unknown-unknown` (ou o comando que os testes DOM do repo já usam — verificar em `crates/solarix-dom`/scripts; se o target não estiver instalado, `rustup target add wasm32-unknown-unknown`) → FAIL (função não existe).
- [ ] **Step 3: Implementar `inject_styles`**
  Algoritmo: (1) obter `document.head()` (sem head → `Err` com mensagem); (2) para cada `(key, css)`: iterar os filhos do head procurando `style` com atributo `data-solarix-css == key` (**sem** `query_selector` com o key — paths têm caracteres especiais; comparar o atributo lido); igual → adota; diferente → `set_text_content(css)`; ausente → criar `style`, `set_attribute("data-solarix-css", key)`, `set_text_content(css)`, anexar ao head; (3) coletar o conjunto de keys da lista e remover do `document` todo `style[data-solarix-css]` cujo atributo não esteja no conjunto (iterar `document.getElementsByTagName("style")`). Não há escaping aqui (`textContent` é literal).
- [ ] **Step 4: Rodar e ver passar**
  Run: mesmo comando do Step 2 → PASS; `cargo clippy -p solarix-dom --target wasm32-unknown-unknown --all-targets` sem erros novos.
- [ ] **Step 5: Commit**
  `git add crates/solarix-dom && git commit -m "dom: inject_styles adopt/update/prune by key"`

---

### Task 4: CLI — `compile_tree` (descoberta, espelho, `styles.rs`, `E-MOD-SOURCE`)

**Files:**
- Create: `crates/solarix-cli/src/tree.rs` (função nova; módulo declarado em `lib.rs`)
- Modify: `crates/solarix-compiler` só se precisar expor algo (não deve)
- Test: `crates/solarix-cli/src/lib.rs` (`mod tests`) ou `crates/solarix-cli/tests/` se existir padrão — usar o mesmo lugar dos testes de scaffold atuais (em `lib.rs`)

**Interfaces:**
- Consumes: `compile_artifact_at`, `CompileArtifact.modules/styles`, `Config { source, .. }` (existentes).
- Produces (usado pelo Task 5):
  ```rust
  pub(crate) struct CompiledUnit {
      pub relative: String,          // "src/menu.rsx", forward slashes
      pub client: CompileArtifact,
      pub ssr: CompileArtifact,
  }
  pub(crate) struct CompiledTree {
      pub units: Vec<CompiledUnit>,          // entry primeiro, depois descoberta
      pub styles: Vec<(String, String)>,     // (key, content) dedup por key, ordem de descoberta
  }
  pub(crate) fn compile_tree(root: &Path, config: &Config, generation: u64)
      -> Result<CompiledTree, DevError>;
  ```

- [ ] **Step 1: Testes falhando** (tempdir com scaffold mínimo escrito à mão — reaproveitar helpers de escrita dos testes de scaffold existentes):
  - `compile_tree_writes_mirrored_modules`: `src/app.rsx` com `mod menu; use menu::Menu;` + `src/menu.rsx` + `src/menu/item.rsx` com `mod item;` → existem `src/generated/client/mod.rs`, `client/menu.rs`, `client/menu/item.rs`, `ssr/mod.rs`, `ssr/menu.rs`, `ssr/menu/item.rs`; `client/menu.rs` contém `Menu`, `ssr/menu.rs` contém a variante SSR.
  - `compile_tree_collects_and_dedups_styles`: `app.rsx` e `menu.rsx` importam o mesmo `src/menu.css` → `styles == [("src/menu.css", …)]` uma entrada; ordem = entry antes de menu.
  - `compile_tree_writes_styles_rs`: `src/generated/styles.rs` contém `pub static SOLARIX_STYLES: &[(&str, &str)] = &[("src/menu.css", "…")];`.
  - `compile_tree_missing_sibling_module_diagnoses`: `mod util;` sem `util.rsx` → `E-MOD-SOURCE` com `file = src/app.rsx`, `line` do decl, mensagem citando `src/util.rsx`.
  - `compile_tree_directory_form_supported`: `mod nav;` + `src/nav/mod.rsx` → compila para `client/nav/mod.rs`.
  - `compile_tree_is_deterministic`: rodar duas vezes → todos os arquivos gerados byte-a-byte iguais e `styles` idêntico.
  - `compile_tree_removes_stale_outputs`: gerar com `menu.rsx`, apagar `menu.rsx` (e o decl), gerar de novo → `client/menu.rs` não existe mais.
  - `compile_tree_entry_always_mod_rs`: `app.source = "src/views/app.rsx"` → entrada em `client/mod.rs` e irmão declarado nela em `client/<nome>.rs`.
- [ ] **Step 2: Rodar e ver falhar**
  Run: `cargo test -p solarix-cli compile_tree` → FAIL (módulo não existe).
- [ ] **Step 3: Implementar `compile_tree`**
  Algoritmo: fila = `[config.source]`, `HashSet` de caminhos já compilados (dedup → ciclos terminam); para cada arquivo: ler (`E-SOURCE-READ` existente), `compile_artifact_at` para `Client` e `Ssr` com `base = root.join(dir do arquivo)` (erros de compilação → `compiler_diagnostics` existente, `generation`); para cada `modules` do artefato: candidatos `dir_decl/<name>.rsx` e `dir_decl/<name>/mod.rsx` — existe algum → enfileira (o **caminho gerado** é `gen_dir(decl).join(<name>.rs ou <name>/mod.rs)` onde `gen_dir` = `client/` ou `ssr/` + caminho do dir do declarante relativo ao dir do **entry**); nenhum → `E-MOD-SOURCE`. Antes de escrever: limpar `src/generated/client` e `src/generated/ssr` (recriar), escrever entrada em `<alvo>/mod.rs`, demais no espelho, e `styles.rs` agregado (dedup por key mantendo a primeira, vindo dos artefatos de **todos** os units na ordem da fila). Nomes de arquivo gerado com extensão `.rs` espelhando o `.rsx` (`x.rsx` → `x.rs`, `x/mod.rsx` → `x/mod.rs`).
- [ ] **Step 4: Rodar e ver passar**
  Run: `cargo test -p solarix-cli compile_tree` → PASS; `cargo test -p solarix-cli` completo → PASS.
- [ ] **Step 5: Commit**
  `git add crates/solarix-cli crates/solarix-compiler && git commit -m "cli: compile module tree into mirrored generated dirs"`

---

### Task 5: CLI — pipeline completo (build, dev, diagnósticos multi-arquivo, injeção no head, watcher)

**Files:**
- Modify: `crates/solarix-cli/src/lib.rs` (`build_generation_inner`, `build`, `run_cargo_build`, `cargo_diagnostics`, `source_map_json`, `render_html`, `render_production_shell`, `snapshot_inputs`, `classify_changes`, `restore_generated`)
- Test: `crates/solarix-cli/src/lib.rs` (`mod tests`)

**Interfaces:**
- Consumes: `compile_tree`, `CompiledTree` (Task 4).
- Produces:
  ```rust
  fn run_cargo_build(root: &Path, args: &[&str], phase: &str,
      maps: &[(&str, &[SourceMapEntry])],   // era: (source_map, generated_file) único
      generation: u64) -> Result<(), DevError>;
  fn render_html(root, config, generation, token, js_url, wasm_url, generation_root,
      styles: &[(String, String)]) -> Result<RenderedShell, DevError>;
  fn render_production_shell(shell: &str, config: &Config, mode: BuildMode,
      prerendered: Option<&str>, styles: &[(String, String)]) -> Result<String, DevError>;
  ```
  Chamadas existentes de validação sem compilação (linha ~748) passam `&[]`.

- [ ] **Step 1: Testes falhando** (novos, junto aos existentes de shell/watcher):
  - `dev_html_contains_styles_before_head_close`: `render_html` com `styles = [("src/menu.css", ".a{}</style>")]` → saída contém `<style data-solarix-css="src/menu.css">.a{}<\/style>` antes de `</head>` (escaping `</` verificado).
  - `ssr_content_never_contains_styles`: com `config.ssr = true`, o valor do `RenderedShell.html` tem o estilo no head **e** o conteúdo dentro de `__SOLARIX_SSR_CONTENT__` permanece sem `<style>` (o style está fora do token) → garante que nunca cai dentro do root.
  - `production_shell_contains_styles_both_modes`: `render_production_shell` nos modos `ssr` e `static` com `styles` não vazio → `<style …>` antes de `</head>`; com `&[]` → inalterado.
  - `cargo_diagnostics_maps_nested_generated_file`: fixture: `maps = [("src/generated/client/menu.rs", entries_de_menu)]` + mensagem rustc com `file_name` nesse caminho → `DiagnosticMessage.file == "src/menu.rsx"` (linha/coluna do source map de menu). Este é o teste do Review Focus 1.
  - `watcher_tracks_css_and_classifies_both_targets`: `snapshot_inputs` inclui `src/menu.css`; `classify_changes` com mudança só em `.css` → `(true, true)`.
  - `generation_failure_restores_generated_tree`: escrever árvore gerada, falhar uma geração (fonte quebrada) → árvore restaurada byte-a-byte (snapshots dos diretórios, substituindo o restore de 2 arquivos).
- [ ] **Step 2: Rodar e ver falhar**
  Run: `cargo test -p solarix-cli` → FAIL nos novos (funções com assinatura antiga/novos testes).
- [ ] **Step 3: Trocar as duas chamadas de compilação por `compile_tree`**
  Em `build_generation_inner` (~1639) e no `build` (~769): substituir leitura+2×`compile_artifact`+2 escritas por `compile_tree`; montar `maps` = `[(gen_path, entries)]` por unit e por alvo (client para o build WASM, ssr para o build nativo); `source_map_json` ganha campo `"modules"` (`{ "client": {path: entries}, "ssr": {…} }` mantendo `version: 1` e os campos atuais); `restore_generated` vira snapshot/restauração dos diretórios `generated/{client,ssr}` + `styles.rs`.
- [ ] **Step 4: `run_cargo_build`/`cargo_diagnostics` multi-map**
  `is_generated` passa a casar com qualquer `(file, map)` do slice; o remap usa o `source_map` do par casado (mesma lógica de containment atual). Atualizar as duas chamadas por build.
- [ ] **Step 5: Injeção de estilos nos dois montadores**
  Função auxiliar `fn style_tags(styles: &[(String, String)]) -> String` (escapa `</`→`<\/`, ordena como a lista, uma tag por chave) e inserção antes de `</head>` (fallback: anexar no fim, como `inject_dev_block`). `render_html` recebe `styles` e aplica no `template` (antes do branch `!config.ssr`) — assim o shell gravado para o filho SSR e o HTML servido no modo client-only já os contêm. `render_production_shell` aplica igual. `build_generation_inner` passa `&tree.styles` para `render_html`; `build` passa `&tree.styles` nas linhas 859/866.
- [ ] **Step 6: Watcher**
  `snapshot_inputs`: tracked inclui `x == "css"`. `classify_changes`: `(Some("css"), _) => { client_changed = true; ssr_changed = true; }`.
- [ ] **Step 7: Rodar e ver passar**
  Run: `cargo test -p solarix-cli` → PASS (existentes + novos). `cargo clippy -p solarix-cli --all-targets` sem erros novos.
- [ ] **Step 8: Commit**
  `git add crates/solarix-cli && git commit -m "cli: wire module tree, multi-file diagnostics, head style injection, css watcher"`

---

### Task 6: Scaffold, detecção de include obsoleto e `solarix-c`

**Files:**
- Modify: `crates/solarix-cli/src/lib.rs` (templates `src/client.rs`, `src/bin/solarix-ssr.rs`; validação `E-SCAFFOLD-STALE`; asserts de teste que citam paths gerados)
- Modify: `crates/solarix-compiler/src/main.rs` (já trocado no Task 1 — aqui só confirmar `--check` e usage)
- Test: `crates/solarix-cli/src/lib.rs` (`mod tests`)

**Interfaces:**
- Consumes: `inject_styles` (Task 3), layout gerado (Task 4).
- Produces: scaffold final; `E-SCAFFOLD-STALE`.

- [ ] **Step 1: Testes falhando**:
  - `scaffold_client_template_includes_styles_and_injects`: template `src/client.rs` contém `include!("generated/client/mod.rs");`, `include!("generated/styles.rs");` e `solarix::dom::inject_styles(SOLARIX_STYLES)?;` como **primeira** instrução de `mount()` e de `hydrate()`.
  - `scaffold_ssr_bin_includes_mirrored_entry`: template do bin contém `include!("../generated/ssr/mod.rs");`.
  - `stale_scaffold_include_diagnoses`: app com `src/client.rs` contendo `generated/app_client.rs` → erro `E-SCAFFOLD-STALE` citando `MIGRATION_GUIDE_v0.2.0.md` (idem para `generated/app_ssr.rs` no bin).
  - Atualizar asserts existentes que citam `src/generated/app_client.rs` / `app_ssr.rs` (ex.: testes de remap ~5067) para os caminhos novos `src/generated/client/mod.rs` / `ssr/mod.rs`.
- [ ] **Step 2: Rodar e ver falhar**
  Run: `cargo test -p solarix-cli` → FAIL.
- [ ] **Step 3: Alterar templates e validação**
  Templates conforme Interfaces. Detecção: na validação de config/scaffold do `solarix dev` (após leitura de `solarix.toml`), ler `src/client.rs` e `src/bin/solarix-ssr.rs` se existirem; se contiverem `generated/app_client.rs`/`generated/app_ssr.rs` → `E-SCAFFOLD-STALE` com mensagem de migração. Confirmar que `solarix-c --check` continua funcionando (usa `compile_artifact_at` com base; `--check` só valida).
- [ ] **Step 4: Rodar e ver passar**
  Run: `cargo test -p solarix-cli` → PASS; `cargo test -p solarix-compiler` → PASS.
- [ ] **Step 5: Commit**
  `git add crates/solarix-cli crates/solarix-compiler && git commit -m "scaffold: mirrored includes, style injection, stale include diagnostic"`

---

### Task 7: Contrato e documentação (AGENTS §14 — mesmo change set)

**Files:**
- Modify: `IMPLEMENTATION_CONTRACT_ADDENDUM.md`, `AGENTS.md` (§5, §11.1), `DEV_SERVER_SPEC.md` (§5 config, §7 pipeline, §11 watcher, §17 build, §20 fronteiras, §13 gates), `COMPILER_SPEC.md`, `DOM_RUNTIME_SPEC.md` (`inject_styles`), `IMPLEMENTATION_PLAN.md`, `IMPLEMENTATION_QUESTIONNAIRE.md`, `MIGRATION_GUIDE_v0.2.0.md` (troca dos dois `include!`), `RELEASE_NOTES_v0.2.0.md`
- Run: `scripts/generate-all-specs.sh`

- [ ] **Step 1: Addendum** — registrar as decisões aprovadas (multi-`.rsx` por `mod`+descoberta, layout `src/generated/{client,ssr}/mod.rs` espelhado, `css!("…")` de topo, chave root-relative, injeção no `<head>` nos dois montadores, E-CSS-*/E-MOD-SOURCE/E-SCAFFOLD-STALE, sem CSS modules, sem shim por não publicado).
- [ ] **Step 2: AGENTS.md** — §11.1 autoriza as duas capacidades no v0.2.0; §5 adiciona as regras (scan léxico sem regex, `css!` só no topo, descoberta transitiva só de `.rsx`, espelho por alvo, `rustc` resolve os módulos).
- [ ] **Step 3: Specs de subsystemo** — DEV_SERVER_SPEC: `app.source` vira raiz da árvore (remover "single entrypoint"), watcher observa `.css`, injeção no head, gate de teste novo; COMPILER_SPEC: `css!`/`modules`/`styles` no artefato + códigos; DOM_RUNTIME_SPEC: contrato de `inject_styles` (adotar/atualizar/criar/podar); PLAN/QUESTIONNAIRE: nota do adendo.
- [ ] **Step 4: Migeração e notas** — MIGRATION_GUIDE: tabela dos dois `include!` antigos → novos + detecção `E-SCAFFOLD-STALE`; RELEASE_NOTES_v0.2.0: seção das duas capacidades.
- [ ] **Step 5: Regenerar artefato**
  Run: `scripts/generate-all-specs.sh && git diff --stat SOLARIX_ALL_SPECS.md` → diff presente e coerente.
- [ ] **Step 6: Commit**
  `git add '*.md' && git commit -m "docs: v0.2.0 addendum for multi-file rsx and css import"`

---

### Task 8: E2E e verificação final

**Files:**
- Modify: `scripts/verify-v020-e2e.sh`, possivelmente `scripts/verify-v020-build.sh`

- [ ] **Step 1: Estender o e2e do host** — após o scaffold existente do script: escrever `src/menu.rsx` (componente com classe), `src/menu.css`, e editar `src/app.rsx` para `mod menu; use menu::Menu;` + `<Menu />`; então:
  - `cargo run` sobe → `curl /` contém `<style data-solarix-css="src/menu.css">` **antes** de `<div id="app"` (grep com ordem: posição do style < posição do root);
  - editar `menu.css` (mudar conteúdo) → após o debounce, `curl /` mostra o conteúdo novo (watcher de `.css`);
  - `solarix build` → `target/solarix/build/index.html` contém a tag de estilo.
- [ ] **Step 2: Rodar o e2e**
  Run: `bash scripts/verify-v020-e2e.sh` → PASS.
- [ ] **Step 3: Bateria completa**
  Run: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, `scripts/generate-all-specs.sh` (sem diff sujo), `bash scripts/verify-v020-build.sh` e `bash scripts/verify-v020-production.sh` quando aplicável neste ambiente.
  Expected: tudo PASS; qualquer teste que **não** puder rodar aqui (ChromeDriver, wasm) é reportado como não executado — nunca como passou.
- [ ] **Step 4: Commit**
  `git add scripts && git commit -m "e2e: module import + css injection scenario"`

---

## Notas para quem executa

- Ordem: 1 → 2 → 3 → 4 → 5 → 6 → 7 → 8. Tasks 1/2 e 3 são paralelizáveis entre si; 4 depende de 1+2; 5 de 4; 6 de 3+5; 7 e 8 no fim.
- Se um teste existente quebrar por mudança de path gerado, atualizar o assert para o caminho novo (o layout é build-owned; o comportamento público não muda).
- `rust-toolchain.toml` define o toolchain — rodar tudo com ele (não instalar toolchain diferente).
