# Plan 10 : contexte de développement (2026-11-25 ; réécrit le 2026-12-24 après vérification sur ce PC et avec le code de la 0.3.10)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans (exécution native) to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Codex `gpt-6.2-sol`, raisonnement élevé, mode fast, relit sans rien modifier chaque lot puis la branche.

**Goal :** Handy écrit juste les noms de fichiers et de branches du projet ouvert, dans VS Code (et ses variantes) et dans un terminal.
**Architecture :** à l'appui, un fil d'arrière-plan trouve le projet de la fenêtre active et liste ses noms, en mémoire. Après la transcription, les noms annoncés (« le fichier… », « la branche… ») ou dits avec leur extension sont proposés à la reformulation, sous la forme « heard as » qu'elle connaît déjà. Rien n'attend jamais l'index.
**Tech Stack :** Rust, git en ligne de commande, API Win32, React.
**Références :** `archive/plans-willow/10-v2.md` (codes A1 à C6 cités ici). La version du 25/11, avec la mise à jour du 26/11, est dans l'historique git.

Dépend des plans 2 et 4. Passe avant les plans 9 et 11.

## A. Décisions

| Qui | Décision |
|---|---|
| Gavri, 25/11 | Noms de fichiers et de branches seulement. Jamais le contenu d'un fichier, aucun identifiant de code lu sur le disque. |
| Plan du 25/11 | Pas de `@fichier` automatique. Index en mémoire seulement. Jamais `.env`, clés ni secrets. Rien hors du profil utilisateur, liens et jonctions résolus. |
| Orchestrateur, 24/12, sans réponse de Gavri | Pas d'onglets VS Code comme signal (B3). Pas de remplacement automatique quand la reformulation échoue (B4) : « test » deviendrait `test.rs`. |

## B. Vérifié sur ce PC le 24/12 (lecture seule)

- **Projet dans VS Code : trouvable.** `openedWindows` est vide, mais VS Code ajoute chaque dossier à `backupWorkspaces.folders` et l'écrit dès l'ouverture d'une fenêtre (lu dans son code, `registerFolderBackup`). Cette liste contient donc toujours les dossiers ouverts, plus quelques anciens. Recoupée avec le nom de dossier du titre, elle donne ici un seul résultat, alors que l'onglet actif est une conversation.
- **Le dossier ouvert n'est pas toujours un dépôt.** Ici il en contient un, dans un sous-dossier. `git ls-files` à la racine ne donne rien.
- **git suit les jonctions Windows** : un fichier situé hors du projet sort dans la liste. Sans `-z`, `réunion.md` sort échappé (A6).
- **Agents (A5)** : `claude.exe` et `codex.exe` sont des enfants de `Code.exe`. Le projet vient donc de la fenêtre, pas de l'agent.
- **Usage** : 60 des 74 lectures de contexte du journal actuel sont dans VS Code, aucune dans un terminal. Le terminal reste utile à d'autres utilisateurs.
- **Ce que la reconnaissance écrit** (4 enregistrements de synthèse, Qwen3-ASR et Parakeet) : `ASRCanText`, `fixLessonRetry tries`, `fixe lesson retrize`, `Fit Payment Gateway`, `Cantext page`, `Docker Compose.yall`, `invoiceservice.py`. Tous à 0,20 d'écart ou moins du vrai nom.
- **Écho du prompt (A4) : déjà corrigé.** `recites` ne compte plus une suite de mots contenue dans un seul nom de la liste.

## C. Conception

```
appui         fenêtre → projet → liste des noms, en arrière-plan      [si autorisé]
ASR           inchangée
transcrit     projet de la fenêtre du relâchement → liste prête ? sinon rien
reformulation termes (inchangé) + noms entendus : asr_context.rs (heard as "asr context")
```

| # | Décision (mienne, corrigeable) |
|---|---|
| 1 | **VS Code, Insiders, Cursor, VSCodium, Windsurf** (seul VS Code est vérifié ici ; les autres en sont des copies) : le dernier segment du titre avant le nom de l'application (un nom de profil VS Code connu est sauté) doit être le nom d'un dossier local de `backupWorkspaces.folders`, et d'un seul. Dossier distant (SSH, WSL), espace multi-dossiers, titre personnalisé : aucun projet. |
| 2 | **Terminal** : la dernière invite lisible avant le curseur (`PS C:\…>`, `C:\…>`, Git Bash) ; sinon le répertoire courant des processus lancés par ce terminal, s'ils sont tous dans un même dossier du profil. Deux onglets dans deux projets : aucun projet. C'est le seul moyen d'aider un agent (Claude Code, Codex) lancé dans un terminal. |
| 3 | **Tout ce qui touche le disque ou un autre processus se fait à l'appui**, dans son fil : `storage.json` et répertoires sont gardés en mémoire. Au relâchement, retrouver le projet est un calcul pur. |
| 4 | **Aucun numéro de session.** Un index est rangé sous sa racine et cherché avec la racine calculée au relâchement : l'index d'un autre projet ne peut pas servir. Les répertoires d'un terminal ne valent que pour la même fenêtre. |
| 5 | Racine acceptée : strictement sous le dossier de l'utilisateur, hors `AppData`, liens résolus. |
| 6 | Index : 2 s au plus, 20 000 noms distincts, profondeur 6. Dans un dépôt, `git ls-files` (`-c`, puis `-o --exclude-standard`) ; ailleurs, parcours des dossiers. Dossiers sautés : ceux qui commencent par un point, `node_modules`, `target`, `dist`, `build`, `out`, `bin`, `obj`, `vendor`, `venv`, `__pycache__`, `coverage`. Aucun lien n'est suivi. Dépôt que git refuse, ou git absent : rien pour ce dossier (le parcourir listerait ce qu'il ignore). |
| 7 | Refait à l'appui s'il a plus de 30 s ; plus de 10 min s'il a été long (1 s ou plus), incomplet ou refusé. Une construction à la fois. Simple, et vrai aussi pour un worktree où `.git` est un fichier. |
| 8 | Git : `-z`, `core.fsmonitor=false`, sans fenêtre, tué à l'échéance (ce qui est déjà lu est gardé). Ni `git status`, ni `ls-files -m`, ni `git log` : un dépôt piégé peut y lancer une commande. |
| 9 | Noms jamais gardés : `.env*`, `*.pem`, `*.key`, `*.pfx`, `*.p12`, `*.ppk`, `*.kdbx`, `*.jks`, `*.keystore`, `id_rsa*`, `id_dsa*`, `id_ecdsa*`, `id_ed25519*`, `credentials*`, `secrets*` ; verrous et `.min.js` ; identifiants aléatoires ; suites de 6 chiffres ou plus ; plus de 60 caractères. |
| 10 | **La reconnaissance vocale ne reçoit rien de nouveau.** Elle écrit déjà le nom à 20 % près (B) ; l'effet d'un prompt plus long sur chaque dictée n'est pas mesuré ; et ainsi aucun mot appris ne peut être évincé (A3, C5). |
| 11 | **`HOUSE_PROMPT` ne change pas** : la forme `(heard as "…")` y est déjà expliquée, avec sa prudence (« seulement si la phrase en parle »). |
| 12 | Terminal : dans `extract_terms`, seulement identifiants et fichiers (A9). La tâche « agent reconnu par processus » du 25/11 est abandonnée (C1). |
| 13 | Titre (A1, A2) : nom d'application retiré ; premier segment gardé seulement s'il ressemble à un fichier, sauf s'il est seul ; ces termes passent avant les autres. |
| 14 | Historique (A11) : seuls les noms entendus rejoignent `c.terms`, donc `context_terms`. Journal : des nombres et des durées, jamais un nom. |
| 15 | Réglage `project_names`, allumé par défaut, dans Réglages → Contexte ; indépendant de l'apprentissage (A12). Rien si « Lire la destination », « Envoyer le contexte » ou la part écran de l'amélioration est éteint, ni pour une application exclue, un champ privé ou non vérifié. |
| 16 | Voir ce qui a servi (B5) : le message exact est déjà affiché dans « Dernières dictées ». Rien à ajouter. |

## D. Quand un nom est-il « entendu » ?

On compare des clés collées (B1) : lettres et chiffres en minuscules, accents retirés. Une fenêtre va de 1 à 6 mots de la dictée, sans traverser une ponctuation. Au-delà de 50 ms de recherche, aucun nom. Les mots « point », « dot », « slash », « tiret » et « underscore » dits à l'intérieur sont ignorés. Écart accepté : une lettre sur cinq.

| Cas | Règle |
|---|---|
| extension dite ou écrite (`invoiceservice.py`, « actions point rs ») | comparé aux fichiers de cette extension exacte |
| annoncé : « fichier », « file », « composant », « component », « module », « script » juste avant | comparé aux fichiers, sans leur extension |
| annoncé : « branche », « branch » juste avant | comparé aux branches |
| ni l'un ni l'autre (« regarde asr context », « un cours Kubernetes ») | rien, comme aujourd'hui |
| un seul mot courant après l'annonce (« le fichier audio ») | rien |
| « un fichier… », « une nouvelle branche… », « le module **de** paiement » | rien |
| deux noms à égalité (`asr_context.rs`, `asr_context.md`) | rien, sauf extension dite |
| déjà écrit exactement | rien à proposer |

## E. Global Constraints

- **Aucune régression.** Sans nom entendu, la requête de reformulation est identique octet pour octet à celle d'avant (hors tâche 5). Le code de la reconnaissance n'est pas touché.
- **Aucune dictée n'attend** l'index, git, le disque ni un autre processus.
- **Chaque test est écrit et vu en échec avant son code.** Données inventées. Aucun test ne prend le clavier, le focus, le micro ou le presse-papiers.
- Les noms du projet ne rejoignent jamais `Capture.terms` : l'apprentissage ne les voit pas.
- Aucune dépendance nouvelle ; seulement des fonctions de plus de la caisse `windows`.
- Tests : `cd src-tauri && PATH="$PWD/transcribe-libs:$PATH" CARGO_BUILD_JOBS=6 cargo test --lib` ; `bun run build && bun run lint && bun run check:translations` ; Playwright pour la page Contexte. Attendu : 0 échec.
- Branche `feat/contexte-dev`. Un commit par tâche, seuls les fichiers touchés sont formatés. Pas de build release : l'orchestrateur en fait un seul.
- Logique dans `project.rs` et `project/` ; modifications courtes dans les fichiers partagés avec le plan 9.

## F. Review Focus

1. Prose ordinaire dans VS Code (« un cours Kubernetes », « demande à Claude Code ») : aucun nom proposé. → tâche 3, `ordinary_words_are_left_alone`.
2. Fenêtre changée pendant la parole : jamais les noms de l'autre projet. → tâche 2, `an_index_only_serves_its_own_root` ; tâche 4, `another_window_forgets_the_terminal_folders`.
3. Longue dictée et gros projet : la recherche reste sous 100 ms dans l'application. → tâche 3, `a_long_dictation_stays_fast`, puis mesure.
4. Dépôt refusé par git (« dubious ownership ») : rien, sans erreur. → tâche 2, `a_repository_git_refuses_gives_nothing`.
5. Réglage éteint entre l'appui et le relâchement : rien n'est envoyé. → tâche 4, `nothing_when_a_setting_or_the_field_forbids_it`.

## G. Acceptation

| Cas | Attendu |
|---|---|
| « ouvre le fichier asr context » | `asr_context.rs` proposé |
| « sur la branche fix lesson retries » | `fix/lesson-retries` proposé |
| « lance le test », « un fichier audio » | rien |
| « réunion budget point md » | `réunion_budget.md` |
| « regarde asr context », sans annonce | comme aujourd'hui |
| deux projets ouverts | celui de la fenêtre active ; même nom de dossier : aucun |
| titre d'une conversation, fenêtre ouverte à l'instant | bon projet |
| deux onglets de terminal dans deux projets, sans invite lisible | aucun projet |
| terminal intégré de VS Code | projet de la fenêtre |
| 200 000 fichiers | dictée sans retard, index partiel, pas de nouvel essai avant 10 min |
| `.env`, clés, dossier hors profil, jonction vers l'extérieur | jamais dans l'index |
| terminal avec Codex | aucun mot de sa barre d'état |

## H. Tâches

### Tâche 1 : quel projet
**Files :** Create `src-tauri/src/project.rs`, `src-tauri/src/project/root.rs` ; Modify `lib.rs` (`mod project`), `Cargo.toml` (`Wdk_System_Threading`, `Win32_System_Diagnostics_Debug`, `Win32_System_Diagnostics_ToolHelp`), `vscode.rs` (`FLAVOURS` en `pub(crate)`).
**Produit :**
```rust
pub fn vscode_root(title: &str, storage_json: &str) -> Option<PathBuf>;
pub fn prompt_root(before: &str, home: &Path) -> Option<PathBuf>;          // dernière invite lisible
pub fn common_root(dirs: &[PathBuf], home: &Path) -> Option<PathBuf>;      // le dossier qui contient tous les autres
pub fn allowed(root: &Path, home: &Path) -> Option<PathBuf>;               // chemin résolu, ou refus
#[cfg(windows)] pub fn working_dirs(pid: u32) -> Vec<PathBuf>;             // ce processus et ses descendants
```
- [x] Tests `vscode_root` : `the_window_title_picks_its_folder` (onglet fichier, conversation, `●`), `two_folders_with_one_name_give_none`, `a_profile_name_is_skipped`, `a_remote_folder_gives_none`, `an_unknown_folder_gives_none`, `broken_storage_gives_none`, `accents_and_spaces_in_the_path_are_decoded`, `a_tab_named_like_another_project_is_not_it`.
- [x] Tests terminal : `the_last_prompt_wins` (PowerShell, cmd, Git Bash `~/…` et `/c/…`), `no_prompt_gives_none`, `nested_folders_share_a_root`, `two_projects_give_none`, `folders_outside_home_do_not_count`, `a_child_process_shows_its_folder` (vrai processus lancé dans un dossier temporaire).
- [x] Tests `allowed` : `home_itself_and_appdata_are_refused`, `a_junction_out_of_home_is_refused`.
- [x] Commit `feat(dev): which project is open`.

### Tâche 2 : les noms du projet
**Files :** Create `src-tauri/src/project/index.rs` ; Modify `context/mod.rs` (`is_opaque` en `pub(crate)`).
**Produit :**
```rust
pub enum Kind { File, Branch }
pub struct Name { pub text: String, pub kind: Kind, pub stem: Vec<char>, pub extension: Vec<char> }
pub struct Index { pub names: Vec<Name>, pub slow: bool }
pub fn build(root: &Path, limits: &Limits) -> Index;        // Limits { time: 2 s, names: 20 000, depth: 6 }
pub fn ready(root: &Path) -> Option<Arc<Index>>;            // cache seulement
pub fn refresh(root: PathBuf, home: PathBuf);               // rend la main tout de suite
```
- [x] Tests dans des dossiers temporaires : `tracked_and_new_files_are_listed_ignored_ones_are_not`, `accented_names_are_whole`, `a_repository_inside_the_folder_is_found`, `a_folder_inside_a_repository_works`, `a_worktree_works` (`.git` est un fichier), `a_repository_without_commit_has_files_and_no_branch`, `without_git_the_folders_are_walked`, `a_repository_git_refuses_gives_nothing`, `links_are_never_followed` (dans git et hors git), `secrets_and_noise_are_left_out`, `limits_give_a_partial_index`, `a_missing_folder_gives_an_empty_index`.
- [x] Tests du cache : `an_index_only_serves_its_own_root`, `a_fresh_index_is_kept_and_a_slow_one_waits_ten_minutes`, `one_build_at_a_time`.
- [x] Commit `feat(dev): file and branch names of the project`.

### Tâche 3 : ce qui a été entendu
**Files :** Create `src-tauri/src/project/heard.rs`.
**Produit :** `pub struct Heard { pub name: String, pub said: String }` ; `pub fn heard(ix: &Index, transcription: &str) -> Vec<Heard>` (partie D).
- [x] Tests, avec les formes mesurées en B : `announced_names_are_found`, `a_said_extension_is_enough`, `several_names_in_one_dictation`, `a_cue_only_gives_its_kind`, `ordinary_words_are_left_alone`, `a_name_already_right_gives_nothing`, `twins_give_nothing`, `a_long_dictation_stays_fast` (20 000 noms).
- [x] Mesure sur la prose française du dépôt (`docs/`) avec les noms du dépôt : lire toutes les propositions, corriger les règles si une est fausse. Résultat en partie K.
- [x] Commit `feat(dev): names heard in a dictation`.

### Tâche 4 : brancher
**Files :** Modify `project.rs`, `actions.rs` (`start`, `stop`), `context/mod.rs` et `context/windows.rs` (`window_title`), `settings.rs` (`project_names`), `tests/fixtures/app-settings.json`.
**Produit :** `project::prepare(settings: &AppSettings)` (à l'appui, rend la main tout de suite) ; `project::hints(settings: &AppSettings, capture: &Capture, transcription: &str) -> Vec<String>` (`asr_context.rs (heard as "asr context")`).
- [x] Tests : `a_heard_name_becomes_a_hint`, `nothing_when_a_setting_or_the_field_forbids_it`, `another_window_forgets_the_terminal_folders`, `the_release_title_picks_the_project` (stockage lu à l'appui, titre du relâchement), `a_hint_reaches_the_rewrite_message`.
- [x] Indices ajoutés à `llm_context.terms` de la dictée seulement, et seulement si elle est reformulée : ni Polish, ni transformation, ni instruction vocale.
- [x] Journal : `project: 812 names in 140 ms, slow=false` ; `project: 2 names heard in 1 ms`.
- [x] Commit `feat(dev): project names reach the rewrite`.

### Tâche 5 : moins de bruit
**Files :** Modify `context/mod.rs` (`extract_terms`), `context/windows.rs` (son appel), `learning_e2e_tests.rs` (appels).
- [x] Figer d'abord ce qui ne doit pas changer : les termes d'un éditeur et d'une page web restent les mêmes hors titre.
- [x] Tests : `a_terminal_gives_only_identifiers` (barre d'état inventée : `GPT-9.9-Sol`, `PM`, `Localiser` absents ; `asr_context.rs`, `compute_total` présents), `a_conversation_title_is_not_a_term`, `the_file_and_project_come_first` (page avec 30 libellés répétés), `the_app_name_is_not_a_term` (Cursor, Windsurf).
- [x] Commit `fix(context): terminal chrome and conversation titles are not vocabulary`.

### Tâche 6 : réglage
**Files :** Modify `project.rs` (commande `change_project_names_setting`), `lib.rs`, `src/bindings.ts`, `src/stores/settingsStore.ts`, `ContextPage.tsx`, traductions. Test Playwright.
- [x] Interrupteur « Noms du projet ouvert » sous « Envoyer le contexte », Windows seulement. Texte : « Dans VS Code et le terminal, lit les noms de fichiers et de branches du projet pour bien les écrire. Quelques noms partent avec la dictée ; jamais le contenu des fichiers. » Skill Impeccable.
- [x] Playwright : visible, bascule, commande envoyée, clavier seul.
- [x] Commit `feat(settings): project names can be turned off`.

### Tâche 7 : revue et fusion
- [x] Revue Codex de chaque lot (1 et 2 ; 3 et 4 ; 5 et 6), puis de la branche entière. Chaque constat vérifié dans le code, corrigé avec un test ou écarté avec sa raison (partie K).
- [x] Essai réel sans rien toucher au bureau : `cargo test --lib project::live -- --ignored --nocapture` affiche des nombres (projet trouvé ou non, noms, durée) pour la fenêtre VS Code ouverte.
- [ ] Tests complets, accord de l'orchestrateur, fusion dans `main`.

## I. Écarté

| Quoi | Pourquoi |
|---|---|
| JetBrains, Zed, Visual Studio, Sublime | Autre format d'état pour chacun ; à ajouter sur demande |
| Espaces multi-dossiers, dossiers distants (SSH, WSL) | Niche ; aucun projet, comme aujourd'hui |
| Projets hors du profil (`D:\`, `C:\dev`) | Décision gardée ; un réglage « dossiers autorisés » si un utilisateur le demande (C4) |
| Branches distantes jamais extraites | Des centaines de noms dans un gros dépôt ; niche |
| Fichier suivi mais ajouté ensuite à `.gitignore` | Seul son nom est lu ; les noms de secrets sont exclus à part |
| Noms donnés à la reconnaissance vocale (Whisper) | Décision 10. À rouvrir si des noms sont trop abîmés pour être retrouvés, avec une mesure |
| Noms non annoncés (« regarde asr context ») | Une phrase ordinaire deviendrait un nom de fichier ; à assouplir si l'usage montre qu'il en manque |
| Choisir l'onglet de terminal actif | Aucun lien fiable entre onglet et processus : doute = aucun projet |
| kebab-case dans `is_identifier` (B3b) | Touche les termes de tous les écrans de code ; les branches viennent maintenant de l'index |
| Ajouter Windsurf au mode lecteur d'écran | Hors de ce plan |

## J. Non vérifié d'avance

L'effet des indices sur la reformulation en ligne : la forme `(heard as "…")` est déjà en service pour les mots appris, mais aucun essai Groq n'est fait ici (les clés sont dans le coffre de Gavri, que ce plan n'ouvre pas). À observer sur les premières dictées réelles.

## K. Résultats

**Relecture Codex du plan (24/12), avis NON, corrigé avant de coder.** Accepté : plus rien vers la reconnaissance vocale ; annonce ou extension exigée ; aucune lecture de disque au relâchement ; dépôt refusé = rien ; égalité = rien ; `known_names` de la jonction laissé tel quel ; part écran respectée. Écarté :
- *« Un ancien dossier homonyme peut être pris pour le bon »* : le dossier ouvert est toujours dans la liste (vérifié dans le code de VS Code), il y aurait donc deux homonymes, donc aucun projet.
- *« Retirer le nettoyage des titres et du terminal »* : un titre de conversation part aujourd'hui comme vocabulaire à chaque dictée. Les tests figent tout le reste.
- *« Retirer la lecture du répertoire des processus du terminal »* : sans elle, un agent lancé dans un terminal n'a jamais de projet. Une erreur y coûte peu, puisqu'un nom doit être annoncé.
- *« Éteint par défaut »* et *« rien dans `context_terms` »* : seuls des noms que l'utilisateur vient de dire partent ou sont gardés.

**Exécuté le 24/12.** Tests Rust : 905 réussis, 0 échec, 25 ignorés. Écran Contexte : 30 tests Playwright réussis. 16 comparaisons d'images de l'écran Apparence échouent, à l'identique sur `main` avant ce plan (images du 30/11 plus à jour).

- **Essai sur le vrai projet ouvert dans VS Code** (nombres seulement) : projet trouvé, 978 fichiers et 4 branches en 0,17 s.
- **Prose du dépôt** (2 003 lignes, 9 documents) : 3 propositions, dont 2 justes et 1 fausse (`test.rs` rapproché de `tests.rs`).
- **Durée de la recherche**, compilée avec optimisation, 20 000 noms très proches : 13 ms par nom annoncé ; coupée à 50 ms.

**Revues Codex du code** : lot 1, branche entière, dernières corrections. Corrigé, chaque fois avec un test : dossier portant le nom d'un profil VS Code ; « le fichier audio a disparu » ; extension `md` prise pour un mot ; fin de phrase et virgule ; dépôt refusé redemandé toutes les 30 s ; branche qui cachait un fichier du même nom ; verrou de construction rendu par un refus ; `Dockerfile` et `Notes.txt` perdus du titre ; recherche sans limite de temps ; index préparé pour une dictée sans reformulation. Écarté :

| Constat | Pourquoi |
|---|---|
| git énumère le contenu d'une jonction avant que Handy le jette | Rien n'est gardé, 2 s au plus ; l'éviter demande de refaire les règles d'ignorance de git |
| Ancienne invite après `cd B; claude`, onglet ouvert pendant la dictée, onglet d'administrateur illisible | Rare, et sans effet tant qu'aucun nom n'est annoncé |
| Indice noté dans l'historique avec une consigne à l'ancien format `${output}` | L'écart existe déjà pour tous les termes ; le nom vient d'être dit |
| Deux écritures de réglages au même instant | Vrai pour tous les réglages, avant ce plan |
| Un dernier balayage peut dépasser les 50 ms | De 2 ms environ, avec 20 000 noms |
| `vendor` suivi par git, « c sharp parser », tube git non borné | Niche |

**Effet sur la vraie reformulation (24/12, `bench-weaver/project_names.py`, 20 appels, dictées inventées).** Sans réflexion : 6 noms justes sur 6 avec l'indice, 1 sur 6 sans ; le reste de la phrase est intact. Deux phrases pièges : « la file attente unique » devenait un nom de fichier (corrigé : en français, « la file » est une queue) ; « la branche export clients » d'une entreprise prend un tiret si une branche git porte exactement ce nom (laissé : rare, un tiret de trop). Un seul passage, un seul modèle.

**Terminal, gardé après la relecture finale :** seuls les identifiants et les fichiers restent dans les termes (décision 12).
