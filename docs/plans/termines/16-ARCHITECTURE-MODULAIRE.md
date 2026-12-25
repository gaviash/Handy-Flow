# Plan 16 — Architecture modulaire (2026-11-29, révisé le 2026-11-29)

> Pour les agents d’implémentation. Exécuter les tâches dans l’ordre avec `superpowers:subagent-driven-development`. Faire relire les changements par un agent distinct avant l’intégration.

**Objectif.** Faciliter les changements du dictionnaire, du style et du contexte en donnant à chaque responsabilité un propriétaire et des points d’entrée identifiables. Les deux fichiers que les plans 3 à 14 modifient le plus sont visés : `learning.rs` (4 230 lignes, touché par les plans 3 à 7) et `TranscribeAction::stop` dans `actions.rs` (900 lignes dans une seule fonction, touchée par les plans 3, 4, 7, 8, 10, 11 et 14).

**Architecture.** Conserver le module `learning` comme point d’entrée Rust. `learning.rs` devient une façade : il déclare des sous-modules privés par responsabilité et réexporte ce que le reste du crate utilise, si bien que les appelants gardent leurs chemins `crate::learning::…`. Les commandes Tauri appartiennent au module qui rend le service. L’orchestration relie les modules, qui gardent chacun leurs règles métier. Dans `actions.rs`, seuls les deux blocs de `stop()` que les plans suivants modifient deviennent des fonctions.

**Socle technique.** Rust, Tauri/Specta, React, SQLite, stockage `learned.bin`.

**Références.** Les parcours, données et cas d’acceptation viennent des [plans 3](03-SUIVI-DES-CORRECTIONS.md), [4](04-MOTS-ET-DICTIONNAIRE.md) et [5](05-STYLE-APPRIS.md). Les règles communes de [suivi](SUIVI-DETAILLE.md) s’appliquent. Les chemins de code ci-dessous partent de la racine `Handy/`. Les numéros de ligne sont ceux du 29/11, avant le plan 3 : les retrouver avec `rg` au démarrage.

## A. Quand le faire

1. **Finir et valider le plan 3.** Ses motifs d’historique, ses leçons en attente et ses tests de suivi servent de référence au plan 16. Partir de son commit d’intégration.
2. **Exécuter le premier lot (partie C) avant le plan 4, et le second lot (partie D) avant le plan 7.** Les plans 4 et 5 modifient `learning.rs`. Dans `actions.rs`, le plan 4 ne touche que la reformulation (`custom_words`) : le second lot ne le bloque pas. Les blocs extraits par le second lot sont modifiés par les plans 3 et 7 (après-collage), 8 et 10 (transcription) et 14 (annulation). Le plus simple est d’enchaîner les deux lots, à condition que le plan 3 soit commité. Prévoir **3 h 30 à 5 h 30** pour le premier lot et **2 h 30 à 3 h 30** pour le second, mise à jour des plans comprise, vérifications et revue comprises, hors compilation native à froid. Les deux lots sont intégrés et relus séparément.
3. **Mettre à jour les plans suivants à la fin de chaque lot** (tâches 5 et 8). Les chemins, fonctions et branchements cités dans les plans 3 à 15 suivent le code intégré. Au démarrage de chaque plan, l’agent vérifie seulement que les noms cités existent encore (`rg`). Le plan 5 doit aussi intégrer ses décisions J et K sur l’apprentissage circulaire.

Attendre le plan 15 économiserait une passe sur les documents aujourd’hui, mais laisserait les agents modifier la même zone de code pendant les plans 4 et 5. Une refonte globale dès maintenant déplacerait des composants dont les besoins vont évoluer, notamment le juge de style et le contexte de conversation. Les deux lots ont donc un périmètre précis et un résultat vérifiable avant de poursuivre.

**Hors périmètre.** `managers/model.rs` (3 387 lignes), `settings.rs` (3 004) et `managers/transcription.rs` (2 816) restent tels quels : aucun plan à venir ne les modifie beaucoup. Pas de trait, d’injection de dépendances ni de bus d’événements : chaque service n’a qu’une implémentation. Le front (836 lignes au plus par fichier) n’est pas concerné.

## B. Contrats à préserver

- **Apprentissage.** Garder les signatures et les usages de `learning::observe`, `end_observation`, `touch_used`, `plain_terms`, `terms_for`, `active_rules`, `apply_learned` et des autres fonctions appelées hors de `learning`. Une API de module peut regrouper plusieurs fonctions. Introduire un trait seulement si plusieurs implémentations ou un besoin de test concret le justifient.
- **Dictée et confidentialité.** Conserver l’ordre des opérations, les contrôles de cible et de confidentialité, les annulations, les motifs d’historique et la cadence de suivi du plan 3. Dans `stop()`, chaque `await`, `return`, garde (`FinishGuard`, `Stop`) et contrôle d’annulation reste au même point du déroulé.
- **Données.** Conserver la lecture des réglages, des historiques et des `learned.bin` existants, y compris les leçons du plan 3. Tester sur des fixtures ou dans un répertoire temporaire.
- **Interface Tauri.** Conserver les noms de commande, arguments, réponses et événements dans les deux lots. `src/bindings.ts` est généré depuis Rust et doit rester identique. Un changement ultérieur de contrat est livré avec ses consommateurs et ses tests dans le même plan.
- **Déplacements purs.** Un commit de déplacement ne change aucune logique. Seuls changent les chemins, les `use` et la visibilité. Les corrections repérées pendant le déplacement vont dans un commit à part ou dans `SUIVI-DETAILLE.md`.
- **Agents.** Les tâches qui touchent les mêmes fichiers de production ou bindings sont intégrées dans l’ordre. Un même agent possède la modification d’un contrat et de ses appelants. Les revues ou les travaux sur fichiers disjoints peuvent avancer en parallèle.

## C. Premier lot : découper `learning.rs`

Cible, avec les plages du 29/11 :

| Sous-module | Contenu | Lignes ≈ | Plans qui le modifient |
|---|---|---|---|
| `learning/text.rs` | `Tag`, `key`, `distance`, `align`, `region`, `unify`, `mismatch`, `plausible`, `worth_judging`, `find_ignoring_blanks`, `Located`, `locate`, `locate_tail`, `region_near` | 17–148, 1602–1905 | 3 |
| `learning/words.rs` | `Candidate`, `Local`, `local_candidates`, `MEANING_WORDS`, `GRAMMAR_PAIRS`, `record_word`, `forget_word`, `drop_form`, `mark_used`, `replace_heard`, verdicts et revalidation | 438–975, 1127–1450, 1825–1857 | 4 |
| `learning/store.rs` | `Memory`, `Learned`, `StyleRule`, `Lesson`, `Event`, `MEMORY`, `with_memory`, chargement, sauvegarde, `dpapi`, `prune`, leçons et statistiques | 149–437, 977–1126 | 4, 5 |
| `learning/commands.rs` | les commandes Tauri de l’apprentissage (`get_learned_words`, `delete_learned_word`, `get_style_rules`…) | 1500–1600 | 4, 5 |
| `learning/watch.rs` | `End`, `motif`, constantes de cadence, `Watch` et ses helpers | 1905–2250 | 3, 7 |

La boucle `observe`, `end_observation`, `mark_end`, `announce` et les fonctions publiques courtes (`terms_for`, `plain_terms`, `active_rules`, `apply_learned`, `count`) restent dans `learning.rs`. Le tableau est un guide : un helper utilisé par deux sous-modules va dans celui qui le possède métier, et l’autre l’importe. Les helpers partagés, par exemple `unify`, gardent une seule définition.

**Tests.** C’est la convention Rust : les tests unitaires vivent dans le module qu’ils testent (`#[cfg(test)] mod tests`), ce qui leur donne accès aux fonctions privées. Chaque groupe de tests part avec son code. Quand le bloc de tests d’un sous-module dépasse environ 400 lignes, le placer dans un fichier voisin avec `#[cfg(test)] mod tests;`, comme `managers/model/download.rs` et `download/tests.rs`. `learning_e2e_tests.rs` reste en place et ne change que ses `use`.

### Tâche 1 — Figer la référence

- [ ] Relever le commit du plan 3 intégré et vérifier les noms des fonctions de suivi avec `rg`. Identifier les suites existantes pour le terminal replié, les lectures lentes, l’envoi par Entrée, les motifs d’historique et les anciennes mémoires.
- [ ] Depuis `src-tauri/`, lancer `cargo test --release --lib` avec le runtime natif du projet. Sur Windows, utiliser le `transcribe-libs` du checkout dans le `PATH` si nécessaire. Reporter le résultat de référence, le nombre de tests et `wc -l src/learning.rs src/actions.rs`. Les cas du plan 3 doivent être verts avant le déplacement.
- [ ] Générer `src/bindings.ts` et garder une copie de référence pour la comparaison des tâches 3 et 4.

### Tâche 2 — Isoler la machine d’état de suivi

**Fichiers.** Créer `src-tauri/src/learning/watch.rs`. Modifier `src-tauri/src/learning.rs`.

**Contrat.** `learning.rs` déclare `mod watch` et reste l’entrée des appelants. `Watch`, `End`, les méthodes de lecture et leurs helpers privés relèvent de `watch.rs`. La boucle `observe` garde la lecture UI Automation, le sondage d’Entrée, les effets sur l’historique et le déclenchement du juge et du validateur. `POLL` reste auprès de la boucle.

- [ ] Déplacer la machine d’état et ses tests ensemble. Garder les signatures de `Watch::new`, `wait`, `enter`, `read`, `kept` telles qu’intégrées par le plan 3. Ouvrir la visibilité au parent uniquement pour ce dont il se sert (`pub(super)`). Exposer le compteur de lectures via une méthode si `observe` en a besoin pour son journal.
- [ ] Vérifier les cas de lecture lente, d’envoi et de terminal replié avec `cargo test --release --lib learning::`. Vérifier la boucle de réutilisation avec `cargo test --release --lib learning_e2e_tests`.
- [ ] Livrer un commit de déplacement relisible. La revue compare les branches et seuils déplacés avec le plan 3, notamment le texte retenu et le motif en fin d’observation.

### Tâche 3 — Déplacer le reste de `learning.rs` par responsabilité

**Fichiers.** Créer `learning/text.rs`, `learning/words.rs`, `learning/store.rs`, `learning/commands.rs`. Modifier `learning.rs` et `lib.rs`.

**Contrat.** Un sous-module par commit, dans l’ordre `text`, `store`, `words`, `commands`, chacun avec ses tests. Les sous-modules sont privés (`mod`, pas `pub mod`), sauf `commands`, que `lib.rs` référence. `learning.rs` réexporte par `pub use` ou `pub(crate) use` uniquement les éléments utilisés hors de `learning`, d’après `rg 'learning::' src-tauri/src`. Les éléments utilisés seulement entre sous-modules prennent `pub(super)`. `MEMORY` et `MEMORY_UNSAFE_TO_SAVE` restent privés à `store.rs`. Les autres sous-modules passent par `with_memory` et les opérations de `store`.

- [ ] Déplacer chaque sous-module, compiler, lancer `cargo test --release --lib learning`, puis commiter. Le nombre de tests reste celui de la tâche 1.
- [ ] Pour `commands.rs`, référencer chaque commande par son nouveau chemin dans `collect_commands!` de `lib.rs`. Vérifier que `src/bindings.ts` est identique à la copie de référence.
- [ ] Lancer `cargo clippy --release` sans nouvel avertissement, puis la suite complète `cargo test --release --lib`.

### Tâche 4 — Rattacher les commandes ASR à la transcription

**Fichiers.** `src-tauri/src/learning/commands.rs`, `src-tauri/src/commands/transcription.rs`, `src-tauri/src/lib.rs`.

**Contrat.** Déplacer `get_asr_support(AppHandle) -> Option<AsrSupport>` et `change_asr_context_setting(AppHandle, AsrContextSettings) -> Result<(), String>` dans `commands::transcription`. Les noms IPC et le comportement de validation restent identiques. `TranscriptionManager` continue de lire le vocabulaire via `learning::plain_terms`.

- [ ] Déplacer les deux fonctions en conservant leurs annotations Tauri/Specta et remplacer leurs chemins dans `collect_commands!`.
- [ ] Vérifier que `rg -n 'TranscriptionManager|change_asr_context_setting|get_asr_support' src-tauri/src/learning` ne retourne aucune ligne. Vérifier que `src/bindings.ts` est identique à la copie de référence.
- [ ] Rejouer `cargo test --release --lib`, puis `bun node_modules/typescript/bin/tsc --noEmit` et `bun run test:playwright -- tests/learning.spec.ts` depuis la racine. Attendu pour chaque commande, zéro échec. Faire relire le commit indépendamment des déplacements précédents.

### Tâche 5 — Donner aux agents la carte des responsabilités

- [ ] Ajouter une courte section dans `AGENTS.md`, sous l’architecture backend :
  - la carte de `learning/` (un sous-module par ligne et sa responsabilité). Les fonctions de la partie D y sont ajoutées par la tâche 8 ;
  - où brancher le suivi d’une correction, demander le vocabulaire, ajouter une commande Tauri et préparer le contexte, avec `learning::plain_terms` et `commands::transcription::get_asr_support` comme exemples ;
  - **la règle « cœur pur, enveloppe d’entrées-sorties »** que le code suit déjà : toute nouvelle logique d’apprentissage est une fonction sur `&mut Memory` et `now: i64`, testée sans `AppHandle`, comme `keep_lesson`, `record_word` ou `prune`. Les fonctions qui prennent `AppHandle` se limitent à charger, appeler cette fonction, sauvegarder et émettre ;
  - un renvoi à la partie F pour les plans suivants.
- [ ] Reporter les commits vérifiés, les tests et les points ouverts dans `docs/plans/termines/SUIVI-DETAILLE.md`.

### Tâche 5 bis — Mettre à jour les plans suivants après le premier lot

**Fichiers.** `docs/plans/04-*.md` à `15-*.md` (seule la copie de `Handy/docs/plans` est tenue à jour).

**Contrat.** On ne met à jour que des **références** : ce que chaque plan veut faire ne change pas, sauf les adaptations des plans 4 et 5 écrites dans la partie F. Une référence de code se fait par chemin et nom de fonction, jamais par numéro de ligne, car les numéros changent à chaque plan.

- [ ] Lister les références avec `rg -n 'learning\.rs|get_asr_support|change_asr_context_setting|\.rs:[0-9]+' docs/plans/0[4-9]*.md docs/plans/1[0-5]*.md` (une quinzaine au 29/11, surtout dans les plans 4 à 7).
- [ ] Remplacer chaque `learning.rs` par le sous-module qui possède le code visé (`learning/words.rs`, `learning/store.rs`…), ou par `learning.rs` si c’est la façade. Remplacer chaque `fichier.rs:NNN` par `fichier.rs` (`nom_de_fonction`).
- [ ] Appliquer aux plans 4 et 5 leurs adaptations de la partie F, dans leurs lignes **Files** et leurs tâches.
- [ ] Ajouter en tête de chaque plan concerné une ligne « **Branchement (plan 16).** » qui reprend sa ligne de la partie F.
- [ ] Vérifier que la commande `rg` de la première étape ne trouve plus ni ancien chemin ni numéro de ligne, puis faire un commit `docs:` séparé. La revue vérifie qu’aucune décision d’un plan n’a changé en dehors de la partie F.

## D. Second lot : extraire deux blocs de `TranscribeAction::stop`

`stop()` va de `actions.rs:1174` à 2076 et descend jusqu’à 56 espaces d’indentation. On n’en restructure pas le déroulé : on extrait en fonctions les deux blocs que les plans suivants modifient (« extraire une fonction », sans changement de logique). Le reste de `stop()` ne bouge pas. Les lignes citées sont celles du 29/11, avec le plan 3 en cours : les retrouver par les commentaires cités.

### Tâche 6 — Extraire la transcription de la prise

**Fichiers.** `src-tauri/src/actions.rs`.

**Contrat.** Le bloc qui va de `let asr = get_settings(&ah).asr_context;` à la construction de `asr_report` (≈ lignes 1330–1444, commentaire « Transcribe concurrently with WAV save ») devient une fonction `async` privée, par exemple `transcribe_take`. Ce bloc choisit entre l’API de transcription et le modèle local, attend l’écran, gère l’annulation par Échap et le repli local.

- **Entrées (7).** `&AppHandle`, `&TranscriptionManager`, `&AudioRecordingManager`, `cancel_generation`, `samples: Vec<f32>` (déplacé : `tm.transcribe_recording` le consomme et la copie pour le WAV est faite avant), `private_rx` et `screen_rx`. Sept paramètres restent sous le seuil de `clippy::too_many_arguments`. Ne pas créer de struct d’arguments.
- **Sortie.** Une petite struct privée avec `result` (le `Result` de la transcription), `report` (le rapport F114) et `started: Instant`. `started` doit être renvoyé, car la mesure démarre **après** l’attente de l’écran et le journal de la ligne ≈ 1486 l’utilise. Le recréer dans l’appelant changerait la durée affichée.
- **À ne pas « corriger » pendant le déplacement.** `tm.transcribe_recording` reste un appel bloquant dans la tâche async, `.filter(|_| !samples.is_empty())` reste malgré sa redondance, et les deux `tm.set_asr_screen(screen_kept.clone())` du repli restent en place. Chaque changement de ce type relève d’un autre commit.

- [ ] Extraire le bloc et compiler. `cargo test --release --lib` reste vert, avec le même nombre de tests.
- [ ] Facultatif, mais c’est le seul test utile : sortir la fusion du rapport (≈ lignes 1427–1444) en fonction pure `merge_asr_report(cloud, local, screen_waited)`, et la tester sur deux cas, un échec de l’API avec un rapport local (l’erreur et `echo_dropped` sont gardés) et un succès de l’API. Ne pas créer de faux `AppHandle` pour tester la fonction entière.
- [ ] Livrer un commit. La revue utilise `git diff --color-moved=dimmed-zebra` et vérifie chaque `await`, `return` et contrôle d’annulation.

### Tâche 7 — Extraire la décision et l’exécution du suivi après collage

**Fichiers.** `src-tauri/src/actions.rs`.

**Constat.** Le suivi après collage n’est pas un bloc d’un seul tenant. Il a trois morceaux :

1. une préparation avant le fil de collage (≈ lignes 1819–1842 : `why_unwatched`, `not_pasted`, `unwatched`, `observed`, `kept`) ;
2. un `mark_end` quand le texte n’est pas collé (≈ lignes 1893–1903) ;
3. `touch_used` puis `observe` ou `mark_end`, dans le bras `Ok(PasteOutcome::Pasted)` d’un `match` qui calcule aussi l’issue et l’avis (≈ lignes 1917–1934).

**Contrat.**

- Le morceau 1 devient une fonction **pure** `watch_plan(sensitive, excluded, unchecked, paste_on, learning, field, final_text, history_id, observed_app) -> WatchPlan`. `WatchPlan` est une struct privée qui regroupe `observed`, `unwatched`, `skipped_why` et `failed_why`. Avec 9 paramètres, cette fonction dépasse le seuil de clippy : soit elle prend la `Capture` et les réglages, soit elle reçoit `#[allow(clippy::too_many_arguments)]`, comme `context/windows.rs:345`.
- Les morceaux 2 et 3 deviennent `follow_paste(app, &pasted, &plan, &spoken, &kept, terminal, window)`. Elle est appelée une seule fois, dans le fil de collage, à la place du morceau 2, donc après le second contrôle d’annulation et avant le `match pasted`. C’est le seul déplacement d’ordre accepté : `touch_used` et `observe` passent avant le journal « Text pasted successfully » et avant `notices::clear`, qui n’en dépendent pas.
- Mêmes conditions de confidentialité, d’exclusion et de cible, et mêmes points d’entrée de `learning`. Un champ mot de passe ne reçoit toujours aucun motif.

- [ ] Écrire d’abord les tests de `watch_plan`, à côté des tests existants de `why_unwatched` et `not_pasted` : mot de passe (aucun motif, rien d’observé), application exclue, champ non lu (`unreadable`), méthode de collage « aucune » (`no_paste`) et cas suivi.
- [ ] Extraire, compiler, rejouer `cargo test --release --lib` et `cargo test --release --lib learning_e2e_tests`.
- [ ] Livrer un commit relu comme la tâche 6. La revue vérifie qu’aucun appel à `learning` n’a lieu sur les chemins annulés.
- [ ] Faire un build et remplacer `Desktop\Handy Flow` en gardant `Data\`. L’utilisateur fait quatre dictées réelles :
  1. par l’API ;
  2. en local (API désactivée) ;
  3. annulée par Échap pendant la transcription ;
  4. dans un champ mot de passe ou une application exclue : pas d’API, pas de suivi.

  Chacune garde le comportement d’avant le lot, y compris le motif dans l’historique.

### Tâche 8 — Mettre à jour les plans suivants après le second lot

**Fichiers.** Les plans pas encore exécutés parmi 7, 8, 10, 11 et 14, et `AGENTS.md`.

**Contrat.** Même règle que la tâche 5 bis : seulement des références, par chemin et nom de fonction.

- [ ] Dans chaque ligne **Files** qui cite `actions.rs` pour la transcription de la prise, l’annulation ou le suivi après collage, préciser la fonction : `transcribe_take`, `watch_plan` ou `follow_paste`.
- [ ] Compléter la ligne « **Branchement (plan 16).** » de ces plans d’après la partie F.
- [ ] Ajouter `transcribe_take`, `watch_plan` et `follow_paste` à la carte de `AGENTS.md` (tâche 5).
- [ ] Reporter le lot dans `SUIVI-DETAILLE.md`, puis faire un commit `docs:` séparé.

## E. Critères de sortie

1. Le code de dictée appelle toujours les points d’entrée de `learning`. Un changement interne de `Watch` se vérifie avec des lectures et un temps simulés.
2. L’apprentissage n’interroge plus `TranscriptionManager`. Les deux commandes ASR gardent leur contrat externe, y compris `None` sans modèle chargé. `src/bindings.ts` est identique à la référence de la tâche 1.
3. Les tests de suivi, de réutilisation du vocabulaire et de lecture des anciennes données passent, en même nombre qu’à la tâche 1. Motifs d’historique, exclusions et identité de cible sont vérifiés sur les cas du plan 3.
4. Tailles : `learning.rs` compte moins de 400 lignes, aucun sous-module de `learning/` ne dépasse 800 lignes de code hors tests, et `stop()` perd au moins 100 lignes.
5. Chaque commit de déplacement ou d’extraction se relit avec `git diff --color-moved=dimmed-zebra` : les lignes non grisées se limitent aux chemins, `use`, visibilités et signatures.
6. Les agents des plans 4 à 15 trouvent dans leurs tâches et dans `AGENTS.md` les fichiers à modifier, les points d’entrée à conserver, la règle du cœur pur et les vérifications à lancer. Aucun plan suivant ne cite d’ancien chemin ni de numéro de ligne.

## F. Adaptations à faire avant chaque plan concerné

Les tâches 5 bis et 8 reportent ce tableau dans les plans. Les plans 4 et 5 changent leur découpage de code. Pour les autres, une ligne « **Branchement (plan 16).** » et des chemins exacts suffisent tant que le contrat couvre le besoin. Dans chaque plan exécuté, indiquer le module propriétaire, la fonction appelée et le test qui vérifie le résultat.

| Plan | Adaptation à préparer |
|---|---|
| [4 — Mots et dictionnaire](04-MOTS-ET-DICTIONNAIRE.md) | Détection des candidats, validation et dictionnaire dans `learning/words.rs`, persistance dans `learning/store.rs`, commandes dans `learning/commands.rs`. Le vocabulaire envoyé à l’ASR reste lu par `TranscriptionManager` via `learning::plain_terms`. Appliquer la section K avant de figer les contrats ASR et reformulation. Comme l’écran vocabulaire change déjà, remplacer sa constante d’expiration par `expires_at: Option<i64>` dans la réponse de `get_learned_words` (secondes Unix, `None` pour un mot actif). Calculer la valeur depuis la règle Rust et garder le format de stockage et d’export distinct de cette réponse. Couvrir mot actif et mot en attente en Rust et dans l’UI. |
| [5 — Style appris](05-STYLE-APPRIS.md) | Garder l’état d’apprentissage privé à `learning/store.rs`. Si le traitement du style doit lire ou modifier la mémoire, placer sa logique dans `learning/style.rs`, en fonctions sur `&mut Memory`, et exposer des opérations métier depuis `learning`. L’historique fournit les exemples par ses requêtes. Définir le passage des leçons du plan 3 au traitement par lots dans la tâche de migration. Tester qu’une reformulation ne renforce pas sa propre règle. |
| [6 — Préférences](06-PREFERENCES.md) et 7 — Retouche (abandonné le 04/12) | Le 6 consomme les opérations de style issues du 5. Le 7 consomme un accès ciblé à la région de la dernière dictée, à définir dans ce plan. La mise à jour de `LastPaste` se branche dans `follow_paste`, sur le chemin `Pasted` et pour la génération courante. L’accès doit vérifier la cible et rester derrière l’API de suivi. Garder `Watch` privé et la sélection UI Automation dans `context`. |
| [8 — Vitesse et quota](../08-VITESSE-ET-QUOTA.md) | Réviser `CleanGate` après le plan 4. Lui passer les données utiles à la décision sans lui faire lire la mémoire d’apprentissage. Garder délais et mesures au niveau des appels (`transcribe_take` pour l’ASR), et le quota au niveau des fournisseurs. |
| [9 — Conversations](09-LECTURE-DES-CONVERSATIONS.md) et [10 — Contexte de développement](10-CONTEXTE-DE-DEVELOPPEMENT.md) | Le contexte fournit une conversation ou des termes de projet. Les usages pour l’ASR (`transcribe_take`) et la reformulation se branchent sur leurs contrats existants. Ces deux plans modifient `context`, `adaptive.rs` ou leurs appelants. Découper leurs tâches par fichiers avant de paralléliser et intégrer les raccordements partagés dans l’ordre. |
| [11 — Weaver essentiel](11-WEAVER-ESSENTIEL.md) et [12 — Weaver complet](../12-WEAVER-COMPLET.md) | Garder le moteur de tours testable dans `weaver/`. Brancher contexte, SSE et collage via leurs points d’entrée. Le 12 se cale sur le contrat effectivement livré par le 11. |
| [13 — Audio](13-AUDIO-ET-MICRO.md), [14 — Gestes et reprise](../14-GESTES-INSERTION-REPRISE.md) et [15 — Confort](15-CONFORT.md) | Vérifier au démarrage les points de branchement. Le 13 s’appuie sur la capture et le détecteur existants. Le 14 garde le collage dans `paste_tx` et un propriétaire unique pour l’audio annulé. Ses points d’annulation sont ceux de `stop()`, de `transcribe_take` (annulation pendant l’appel API) et du fil de collage. Le 15 consomme des données de l’historique et de l’overlay via leurs interfaces. Le plan 16 ne met à jour que leurs références. |
