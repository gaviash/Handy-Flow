# Plan 4 : mots et dictionnaire (2026-11-25)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Branchement (plan 16).** Détection des candidats, dictionnaire et listes de mots dans `learning/words.rs` ; validation et annonce dans `learning/verdicts.rs` ; données (`Memory`, `Learned`, `Source`, `WordKind`) et migration dans `learning/store.rs` ; commandes dans `learning/commands.rs`. Le vocabulaire envoyé à l'ASR reste lu par `TranscriptionManager` via `learning::plain_terms`. Toute logique nouvelle est une fonction sur `&mut Memory` et `now` (voir `AGENTS.md`).

Idées : K3, M1 à M5, W7, W8, W33, H8, V8. Dépend du plan 3. Durée : 4 à 5 j pour les tâches 0 à 7 (estimation du 30/11), plus le lot séparé de la tâche 8. Tâches 0 à 6 codées le 30/11–01/12.
**Goal :** des mots appris une fois, gardés, utilisés à bon escient. **Architecture :** une seule liste `Learned` avec trois sortes (mot, mal entendu, dit → écrit). **Tech Stack :** Rust, DPAPI, React.

## A. But

Un mot que tu corriges est appris une fois, gardé, et utilisé seulement quand il faut. Tu peux aussi l'ajouter toi-même avec ses mauvaises écoutes.

## B. Constats

- 13 mots appris en 10 jours. Utilisations comptées : ADHD 3, Claude 4, Handy 3, Handy flow 3, Wispr flow 1, les autres 0.
- 22/11, 14 h 45 : 6 mots en attente refusés puis **supprimés**. Les sauvegardes des 16 et 17/11 en contiennent 3 : « polish » (polisses), « tests » (thèmes), « les expressions » (l'expression). Seul « polish » ressemble à un vrai terme mal entendu.
- « Stéphane → Stefan » perdu : une réécriture annule tout, y compris les noms.
- « C'est pas Gabriel, c'est Gavriel » devient « c'est pas Gavriel, c'est Gavriel » avec le vocabulaire (n° 314, essai du plan 1).
- Ton nom (`user_name`) va à la reformulation, **pas à Whisper**. Dans l'essai du plan 1, il était dans le vocabulaire : le plan 1 l'ajoute donc.
- Trois listes séparées : mots personnalisés (sans « entendu comme »), mots appris, nom.

## C. Conception

| # | Décision (mienne, corrigeable) | Règle |
|---|---|---|
| 1 | ~~Réécriture → paires isolées candidates~~ **Abandonnée le 30/11** (ta décision) : un nom propre corrigé normalement est déjà appris tout de suite ; le seul gain était le cas rare d'un texte très remanié, avec le risque d'apprendre un changement volontaire (« Martin → Martine »). Le comportement actuel reste : texte remanié = rien n'est appris | M1 |
| 2 | Un refus du validateur ne supprime plus un mot en attente : il reste en attente 30 jours ; deux corrections identiques l'activent, sauf mot grammatical | M2 |
| 3 | Forme entendue **et** mot corrigé tous deux courants (« modes → mods ») : jamais de remplacement automatique, seulement « maybe heard as » si la dictée contient la forme, dans l'application où elle a été corrigée (`apps` de la paire ; vide pour les anciens mots = partout) | M3, M4 |
| 4 | Une seule liste « Mots » : ajoutés par toi, appris, en attente. Ajout : mot juste + jusqu'à 10 formes entendues | W8, M5 |
| 5 | `custom_words` migrés vers cette liste, sans perte, une seule fois (`Memory.custom_migrated`), pour ne pas faire revenir un mot supprimé | W8 |
| 6 | Mot ajouté par toi : jamais oublié, jamais modifié par l'apprentissage, envoyé en premier | V8, H8 |
| 7 | Annoncé tout de suite, écrit quand l'annonce disparaît ; « Annuler » : aucun mot ajouté, seule la paire refusée est retenue. Fermeture avant : mot en attente | W7 |
| 8 | Paire contradictoire (A→B et B→A) : refusée, avec explication | W33 |
| 9 | Import et export, une ligne par mot : `juste ; forme1 | forme2` | W33 |
| 10 | Phrase qui oppose deux orthographes (« pas X, c'est Y ») : la reformulation garde les deux mots si l'ASR les donne. Quand l'ASR les confond déjà, rien à faire : limite écrite | n° 314 |
| 11 | « polish » (polisses) est restauré | M2 |
| 12 | **« Dit → écrit »** : une formule parlée s'écrit toujours d'une façon (« point MD » → « .md »). Ajout à la main ; appris quand la correction contient un point, une barre, un tiret bas, un chiffre, ou que des mots entiers deviennent un seul symbole ; validateur comme pour les mots | ta réponse, plan 5 |
| 13 | Application : la reformulation reçoit « dis : écris » ; sans reformulation, remplacement local en mots entiers. Formule d'un seul mot courant : jamais apprise, ajout à la main seulement | sécurité |

## D. Découpage du code

- `learning/words.rs` : `local_candidates` (réécriture), `record_word`, `contradicts(words, heard, term) -> bool` ; `learning/verdicts.rs` : `apply_revalidation` ; `learning/store.rs` : `Source::Manual`, migration.
- `recall.rs` (`relevant_terms`), `replace_heard`, `validator.rs` (`fallback`).
- Consommateurs de `custom_words` : `actions.rs` (`stop`, `known_names`), `context/mod.rs` (`enriched_context`), `asr_context.rs`, `managers/transcription.rs` (`asr_sources`, `finish_cloud_text`, `post_process_transcription_text`, `RunSetup::custom_words_prompted`), `managers/transcription/job.rs` (`transcribe_in_chunks`), `shortcut/mod.rs` (`update_custom_words`), `CustomWords.tsx`, `VocabularySettings.tsx`.
- `LearningSettings.tsx`, traductions, `bindings.ts`.

## E. Tes réponses (25/11)

- **Q5 : rien de coché.** Les 13 mots sont gardés, « mods », « Band », « context » et « cache » compris. La règle 3 limite leur effet ; tu peux les supprimer dans Vocabulaire.
- **Expressions : « dit → écrit »** (règles 12 et 13). Les snippets existants (déclencheur dit seul → texte) ne changent pas.

## F. Acceptation

| Cas | Attendu |
|---|---|
| ~~mail réécrit, « Stéphane » devenu « Stefan »~~ | abandonné (règle 1) : rien n'est appris, comme aujourd'hui |
| mot refusé par le validateur, corrigé une 2ᵉ fois | actif |
| forme courante apprise dans VS Code, dite dans Gmail | reste telle quelle |
| « Claude » ajouté avec « Cloud, Klode » | une entrée, deux formes, jamais oubliée |
| ajout d'un mot déjà appris | fusion, aucune forme perdue |
| LLM indisponible, « Élo » | remplacé en mot entier, accents compris |
| « Annuler » pendant l'annonce | aucun mot ajouté ; la paire refusée est retenue |
| « crée un point MD », formule apprise | « crée un .md » |
| « un point important », même formule | inchangé |

## G. Règles communes

Mêmes règles communes que le plan 1 (partie D) : branche locale, jamais poussée sans accord ; journal sans texte dicté ; un seul build à la fin, profil `fast` ; aucun test qui prend le clavier, le focus ou le micro ; ligne `Claude-Session` en fin de commit.
Test Rust : `cd src-tauri && PATH="$PWD/transcribe-libs:$PATH" cargo test --release --lib` ; frontend : `bun run build && bun run lint && bun run check:translations`. Attendu partout : 0 échec.
Chaque tâche suit : test qui échoue → code → tests → commit.
Branche `feat/mots`, créée depuis `main` à jour (le plan précédent y est fusionné). Compatibilité : `learned.bin` et `custom_words` d'avant relus sans perte.

## H. Review Focus

1. Formule incluse dans un mot (« point MDR ») : mots entiers seulement. → tâche 5.
2. Même mot ajouté à la main et appris : une seule entrée. → tâche 2.
3. `learned.bin` d'avant le plan relu sans perte (nouveaux champs absents). Limite connue, acceptée le 30/11 : une version d'avant le plan ne relit pas un `learned.bin` qui contient `Manual` ou `Spoken` (mis de côté en `learned.bad-…`). → tâche 2.
4. Import d'un fichier mal formé : lignes valides prises, les autres comptées, rien d'effacé. → tâche 6.
5. Retour à une ancienne version : `custom_words` encore lisible (copié, pas déplacé). → tâche 2.

## I. Tâches (réécrites le 30/11)

**État au 01/12 : tâches 0 à 6 faites, fusionnées dans `main` (`d118c4e`) ; page « Mots » unique ajoutée à ta demande. Manquent le benchmark (labo de prompt de la tâche 3, banc de la tâche 8), la tâche 7 (release, installation, essai) et la tâche 8. Détail : `SUIVI-DETAILLE.md`, « Plan 4 ».** Réécrites après les décisions du 30/11 ; elles remplacent les tâches du 25/11. Ordre : chaque tâche s'appuie sur la précédente. Chemins relatifs à `src-tauri/src/`. Rien n'est codé.

**Décisions du 30/11 qui fixent ce qui suit** : règle 1 abandonnée ; mot écrit tout de suite avec « Annuler » exact (comportement actuel, l'ancienne tâche 3 « annonce puis écriture » est supprimée) ; « mot courant » = la règle actuelle `looks_like_term` (majuscule hors début de phrase, chiffre, `_`, `.`) ; « dit → écrit » remplacé localement sans reformulation, formules confirmées seulement ; `clef-omni` dans un lot séparé (tâche 8) ; N4, N6, N7, N14, N15 en section K.

**Aucune régression (règle 1 du suivi) — ce qui ne change pas** : une correction de nom reste apprise et active tout de suite, avec sa forme entendue (`record_word`, `Decision::Active`) ; N2 (« vocabulaire d'abord, paire après 2 ») ne s'applique qu'aux mots des signaux A/B et aux mots ajoutés sans forme entendue. L'ordre envoyé à Whisper (tes mots, écran, appris : `asr_context::build`) et au LLM (écran, tes mots, appris : `context::enriched_context`) ne change pas. Le remplacement local (`replace_heard`, `learned_fallback`) reste. Le validateur actuel reste jusqu'à la tâche 8. Whisper reçoit les mêmes mots appris qu'aujourd'hui (`plain_terms`, tri `count` puis `last_seen`), anciens `Term` comme « mods » compris : seuls les mots à l'essai et les formules `Spoken` en sont exclus (l'idée J A5 « exclure les mots courants du prompt ASR » est abandonnée : tes 13 mots restent, N13). N3 = la règle actuelle de `record_word` : 2 corrections vers le même mot juste, quelle que soit la forme entendue, comptées une fois par dictée.

**Revue Codex Sol du 30/11** : 13 remarques intégrées ci-dessous (A/B et N14 lus sur le texte gardé, mots ajoutés jamais effacés, interface basculée avec la migration, N8 recalé, historique privé refusé, juge de style inchangé).

### Tâche 0 : point de départ figé
**Files :** `src/bindings.ts` (régénéré), `context/mod.rs`.
- [ ] Lancer l'app en debug (`bun run tauri dev`), régénérer `bindings.ts` : aucun changement attendu (point 1 du suivi « Plan 16 : à reprendre »). S'il change, commit séparé avant toute tâche.
- [ ] Extraire de `enriched_context` la fusion des termes en fonction pure `fn merge_terms(screen: &[String], manual: &[String], learned: Vec<String>) -> Vec<String>` (même ordre, même dédoublonnage exact qu'aujourd'hui).
- [ ] Tests (passent dès l'écriture, ils figent l'existant) : `llm_terms_keep_screen_then_manual_then_learned` ; `screen_terms_come_after_custom_words_and_before_learned` et `every_active_term_is_sent_heard_ones_first` (existent déjà dans `asr_context.rs` et `recall.rs`, les laisser tels quels) ; `a_full_rewrite_still_teaches_nothing` (`local_candidates` d'une dictée réécrite → `Guarded("rewrite")`) ; `a_corrected_name_is_active_at_once` (candidat `Term` + `Decision::Active` → actif, avec sa forme entendue).
- [ ] Commit `test(words): pin what plan 4 must not change`.

### Tâche 1 : un refus ne supprime plus, la sorte du mot n'est plus écrasée
**Files :** `learning/verdicts.rs` (`record_decision`, `apply_revalidation`), `learning/words.rs` (`both_common`).
**Règles :** `Decision::Rejected` sur un candidat non grammatical → enregistré **en attente** (`active: false`, `WordKind::Misheard`), jamais effacé ; il s'active à `count ≥ 2` (règle existante de `record_word`) ; il est oublié par `prune` après 30 jours comme les autres mots en attente. `apply_revalidation` : un refus ne vide plus `heard`. Paire grammaticale (`is_grammar_change`) : rejetée comme aujourd'hui, jamais activée. Ne pas toucher à l'ordre des gardes de `local_candidates` : un nom (`looks_like_term`) passe avant la garde grammaticale (« vu → Vue » reste appris). Activation et sorte dissociées, aussi dans `apply_revalidation` : le verdict décide seulement `active`. La sorte vient du candidat : `fn both_common(heard: &str, term: &str) -> bool` = ni l'un ni l'autre ne passe `looks_like_term`, et les deux sont `lexicon::is_common` ; si vrai → `Misheard` même avec `Decision::Active` (cause de « mods », section K).
`replace_heard` garde ses filtres (`no_real_word`, `count + used ≥ 2`).
- [ ] Tests : `vu_to_vue_is_still_learned` ; `a_refused_word_waits_and_a_second_fix_activates_it` ; `revalidation_never_deletes` ; `a_grammar_pair_never_activates` ; `an_accepted_common_pair_stays_misheard` (« modes → mods » accepté → actif, `Misheard`, jamais dans `replace_heard`) ; `a_capitalised_name_is_not_common` (« Stéphane → Stefan » en milieu de phrase → `Term`) ; `a_sentence_start_capital_is_still_common` (« Modes → Mods » en début de phrase → `Misheard`).
- [ ] Commit `fix(learning): a refused word waits, an accepted common pair stays a hint`.

### Tâche 2 : une seule liste, tes mots migrés (N15)
**Files :** `learning/store.rs` (`Source::Manual`, `Learned.apps`, `Learned.trial`, `Memory.custom_migrated`), `learning/words.rs` (`add_manual`, `migrate_custom_words`, `contradicts`), `learning.rs` (`manual_terms`), puis chaque lecture de `settings.custom_words` : `managers/transcription.rs` (lignes de `gave_all`, `user_words`, `custom_words_prompted`, `apply_custom_words`), `managers/transcription/job.rs` (`custom_words_prompted`), `context/mod.rs` (`enriched_context` → `merge_terms`), `actions.rs` (`known_names`), `learning/commands.rs` (commandes d'ajout et de suppression), `CustomWords.tsx`, `VocabularySettings.tsx`.
**Produit :**
- `Source::{UserEdits, AppContext, Manual}` ; `Learned.apps: Vec<String>` et `Learned.trial: bool`, tous deux `#[serde(default)]` ; `Memory.custom_migrated: bool`.
- `pub(crate) fn add_manual(m: &mut Memory, term: &str, heard: &[String], now: i64) -> Result<(), AddError>` avec `AddError::{Empty, TooLong, TooManyForms, Contradicts(String)}` (50 caractères par champ, 10 formes) ; un mot déjà appris fusionne (une entrée, toutes les formes gardées, `source` devient `Manual`, `trial` à faux).
- `pub(crate) fn contradicts(words: &[Learned], heard: &str, term: &str) -> Option<String>` : A→B refusé si B→A existe.
- `fn migrate_custom_words(m: &mut Memory, words: &[String], now: i64) -> usize`, appelée au chargement si `!custom_migrated` ; met `custom_migrated` à vrai. `settings.custom_words` est **copié, pas vidé** (retour arrière) et n'est plus lu ensuite.
- `custom_migrated` est enregistré dans la même écriture de `learned.bin` que les mots copiés. Secours (J C3) : `pub fn manual_terms(app: &AppHandle) -> Vec<String>` renvoie `settings.custom_words` tant que `custom_migrated` est faux (migration pas encore écrite ou écriture échouée), sinon les mots `Manual` dans l'ordre d'ajout. Elle remplace chaque lecture de `settings.custom_words`, **au même rang** qu'aujourd'hui, et ne dépend **pas** de `learning_enabled` (tes mots restent envoyés apprentissage coupé).
- Un mot `Manual` : jamais touché par `prune` (ni oubli à 30 jours, ni plafond, ni tri), `drop_form`, `apply_revalidation`, `clear_learned_words` (« Tout oublier » garde tes mots) ni `record_word` (pas de changement de sorte) ; compte comme confirmé dans `replace_heard`. Un mot sans forme entendue est permis pour `Manual` et `AppContext` : les trois `retain(|w| !w.heard.is_empty())` (`store.rs` `prune`, `words.rs` `drop_form`, `verdicts.rs` `apply_revalidation`) ne s'appliquent qu'à `UserEdits`.
- Interface basculée **dans cette tâche** : `CustomWords.tsx` et `VocabularySettings.tsx` lisent et écrivent la nouvelle liste (`get_learned_words`, commande d'ajout et de suppression), sinon l'écran et la dictée divergent. `update_custom_words` n'est plus appelée (pas de double écriture) ; elle reste enregistrée pour ne pas casser `bindings.ts`.
- [ ] Tests : `custom_words_migrate_once` ; `a_deleted_migrated_word_stays_deleted_after_restart` ; `a_manual_word_is_never_pruned_or_renamed` ; `adding_a_learned_word_merges_forms` ; `a_chain_back_is_refused` ; `an_older_memory_still_loads` (fixture JSON synthétique au format du 29/11, sans les nouveaux champs) ; `forget_all_keeps_manual_words` ; `manual_terms_fall_back_until_migrated` ; `a_manual_word_without_heard_form_survives`.
- [ ] Test N15 de bout en bout (fonctions pures, sans `AppHandle`) : un mot migré puis un mot ajouté arrivent au prompt Whisper (`asr_context::build` via `user_words`), au flou local quand le prompt ne les a pas tous portés (`gave_all` → `apply_custom_words`), au découpage des longs fichiers (`custom_words_prompted`), à `known_names` et à `merge_terms`.
- [ ] Vérification N15 : `rg -n "custom_words" src-tauri/src --glob '!**/tests*'` ne montre plus de lecture hors `settings.rs`, `migrate_custom_words` et `update_custom_words`. Les tests de la tâche 0 passent toujours (même ordre partout).
- [ ] Commit `feat(words): one list for added and learned words`.

### Tâche 3 : liste envoyée au LLM (N6) et mots à l'essai (N14)
**Files :** `recall.rs` (`relevant_terms`), `learning.rs` (`terms_for`, `plain_terms`), `learning/words.rs` (`mark_used`, `confirm_word`), `learning/commands.rs` (`confirm_word`).
**Produit :** `relevant_terms(words, transcription, app, now, max)` (ajout de `app`), dans l'ordre :
1. formes entendues proches d'un mot dicté, avec « heard as » / « maybe heard as » (inchangé) ; un `Misheard` n'y entre que si `apps` est vide ou contient `app` (règle 3) ;
2. **nouveau** : mots dont le **mot juste** est proche d'un mot dicté (`distance ≤ HEARD_DISTANCE`), nus ;
3. jusqu'à `max` (80), les autres `Term` actifs nus, ordre actuel, **sauf `trial`**.
`plain_terms` (Whisper) exclut les mots `trial`. `replace_heard` aussi.
Le groupe 2 exclut les mots `trial`, `Misheard` et `Spoken` ; le total reste plafonné à 80. Pour la règle 3, `Learned.apps` est rempli dès la correction avec `app_label` de la dictée.
Confirmation d'un mot à l'essai, **sur le texte gardé, pas sur le collage** : `Learned.kept_count: u32` (`#[serde(default)]`) augmente d'une unité, une fois par dictée, quand le suivi finit avec `watch.may_learn` vrai et que le texte gardé contient le mot intact (fin du suivi dans `learning::observe`) ; `kept_count ≥ 3` → `trial = false`. Une correction vers ce mot (y compris une paire déjà connue, chemin `screen_candidate` → « known ») le confirme aussi. `used` et `mark_used` gardent leur rôle actuel. Commande `confirm_word(term)` pour la liste.
- [ ] Tests : `heard_forms_come_first` (existant, inchangé) ; `a_word_close_to_its_spelling_comes_second_bare` ; `other_names_still_come_last` ; `a_trial_word_is_sent_nowhere` (ni `plain_terms`, ni groupe 3, ni `replace_heard`) ; `a_trial_word_with_a_heard_form_still_hints` (groupe 1) ; `three_kept_dictations_confirm_a_trial_word` ; `a_pasted_then_erased_word_is_not_counted` ; `a_correction_confirms_a_trial_word` ; `a_common_pair_hints_only_in_its_app` (`apps` vide = partout, pour les anciens mots).
- [ ] Labo de prompt (condition de N6) : ~12 phrases annotées (variantes inédites hors écran, mots déjà justes, homophones courants, bruit A/B, « c'est pas Gabriel, c'est Gavriel » de la règle 10), 13 puis 80 termes, ancien contre nouveau, même modèle et même écran. Adopté seulement si un cas s'améliore et qu'aucun ne casse ; sinon on garde le groupe 2 hors de la liste. Résultat noté dans `SUIVI-DETAILLE.md`.
- [ ] Commit `feat(recall): close spellings first, trial words held back`.

### Tâche 4 : apprendre davantage — « de me → dummy » (N8) et signaux A/B (N10, N11)
**Files :** `learning/words.rs` (`local_candidates`, `context_candidates`, `note_context`), `actions.rs` (`follow_paste`), `learning/verdicts.rs`.
**Règles :**
- N8 : dans `local_candidates`, avant la garde `meaning_word`, un run de plusieurs mots entendus remplacés par **un** mot sans espace dont la fusion sans espaces est proche (`distance(fusion, term) ≤ 0,6` : « deme → dummy » vaut 0,6, « dela → della » 0,2) devient un candidat `Misheard`, envoyé au validateur. Le tri se fait donc au validateur, pas à la distance : `validator::fallback` renvoie toujours `Pending` pour un candidat N8 (sinon « della », mot rare et proche, serait activé sans validateur).
- `pub(crate) fn context_candidates(raw: &str, rewritten: &str, kept: &str, screen: &[String]) -> Vec<Candidate>` : **A** = une substitution unique (`align`) de `raw` vers `rewritten` dont le mot écrit est dans `screen` et dans `kept` ; **B** = un terme de `screen` présent dans `kept` en mot entier (heard vide). Termes déjà connus, refusés ou d'un seul mot courant : ignorés.
- `pub(crate) fn note_context(m: &mut Memory, cands: &[Candidate], now: i64) -> Vec<Candidate>` : 1ʳᵉ fois → enregistré en attente (`AppContext`, inactif) ; 2ᵉ fois → renvoyé pour le validateur ; accepté → actif, `trial = true`.
- Appel **à la fin du suivi** dans `learning::observe`, après `watch.kept`, seulement si `watch.may_learn` est vrai (texte réellement gardé, pas effacé) ; jamais pour un champ privé, exclu ou non vérifié (pas de suivi dans ces cas, `watch_plan`). `kept` = le texte gardé ; `raw` (transcription brute) et `screen` (termes et noms lus à l'écran pour cette dictée) sont ajoutés à `WatchPlan.observed` et passés à `observe`.
- [ ] Tests : `de_me_becomes_dummy` (candidat) ; `de_la_della_alone_is_not_learned` ; `signal_a_needs_the_screen_and_the_kept_text` ; `signal_b_needs_two_dictations_then_the_validator` ; `a_context_word_is_on_trial_once_accepted` ; `a_private_field_teaches_nothing` ; `an_erased_paste_teaches_nothing` ; `de_la_della_falls_back_to_pending`.
- [ ] Commit `feat(learning): learn from context without a correction, on trial`.

### Tâche 5 : « dit → écrit » (règles 12, 13)
**Files :** `learning/store.rs` (`WordKind::Spoken`), `learning/words.rs` (`spoken_forms`, `apply_spoken`), `adaptive.rs` (bloc « spoken forms » du prompt), `actions.rs` (branche `learned_fallback`).
**Produit :** `pub fn spoken_forms(words: &[Learned], transcription: &str) -> Vec<(String, String)>` ; `pub fn apply_spoken(text: &str, forms: &[(String, String)]) -> String` (mots entiers, insensible à la casse, plus longue d'abord, Unicode, tolérant à la ponctuation autour).
Avec reformulation : le LLM reçoit « dis : écris ». Sans reformulation : `apply_spoken` avec les formules **confirmées** seulement (`Manual`, ou `count ≥ 2`), à côté de `replace_heard`. Ordre sans reformulation : `apply_spoken`, puis `replace_heard`, puis le flou des mots ajoutés (`apply_custom_words`). Les formules `Spoken` ne vont ni à Whisper ni aux groupes 2 et 3 du LLM. Détection dans `local_candidates` **avant** le nettoyage des mots (qui écarte les symboles seuls, « / »). Appris quand la correction contient `.`, `/`, `_`, un chiffre, ou que plusieurs mots deviennent un seul symbole ; formule d'un seul mot courant : jamais apprise, ajout à la main seulement.
- [ ] Tests : « crée un point MD » → « crée un .md » ; « point MDR » et « un point important » inchangés ; « Élo » remplacé (accents), y compris par le flou des mots ajoutés ; `an_unconfirmed_formula_is_not_applied_locally` ; `a_one_common_word_formula_is_never_learned`.
- [ ] Commit `feat(words): what is said one way and written another`.

### Tâche 6 : écran des mots, import, export, correction depuis l'historique (N9, N12)
**Files :** `CustomWords.tsx` (fenêtre d'ajout), `LearningSettings.tsx`, `VocabularySettings.tsx`, `history/HistorySettings.tsx`, `learning/words.rs` (`parse_word_list`, `format_word_list`), `learning/commands.rs` (`get_learned_words`, `import_words`, `export_words`, `correct_from_history`), traductions, `bindings.ts`. Impeccable pour l'interface.
- [ ] Une liste « Mots » : sorte (mot, dit → écrit), mot juste, formes entendues (+) ; étiquettes « ajouté par toi », « appris », « en attente », « appris du contexte » (N12), « à l'essai » avec bouton « Valider » (`confirm_word`). Avertissement si une forme est un mot courant.
- [ ] `get_learned_words` renvoie `expires_at: Option<i64>` calculé en Rust ; l'écran ne recopie plus la règle des 30 jours (`FORGET_AFTER_S`).
- [ ] L'export JSON actuel (`learning/commands.rs`, mots et règles) reste ; le format texte s'ajoute. Format : `juste ; forme1 | forme2`, `dit => écrit`. Tests `word_lists_round_trip`, `bad_lines_are_counted_not_fatal` (lignes valides prises, rien d'effacé).
- [ ] N9 : dans une dictée de l'historique, sélectionner un mot et taper le bon → `correct_from_history(history_id, heard, term)` → même chemin qu'une correction (`screen_candidate`, validateur, `record_decisions`). Côté Rust : relire la dictée par son id, vérifier que `heard` y figure en mot entier, **refuser une dictée privée** (`get_entry_by_id` masque `private`). Tests du chemin pur sans `AppHandle`, dont `a_private_entry_teaches_nothing`.
- [ ] Ajouter « polish » (polisses) par `add_manual`.
- [ ] Commit `feat(words): one page to add, check, import and export words`.

### Tâche 7 : revue, build, installation
- [ ] Revue Codex `gpt-6.2-sol` (moyen) de toute la branche, avec la règle 1 du suivi.
- [ ] Tests Rust et frontend (section G), build `fast`, sauvegarde de `learned.bin`, `history.db` et des réglages, installation.
- [ ] Vérifier les 13 mots : tous présents, mêmes formes ; tes mots ajoutés présents et envoyés comme avant (prompt Whisper et ligne `terms:` de l'historique).
- [ ] Avec toi : partie F.

### Tâche 8 (lot séparé) : validateur `clef-omni` et modèles de décision (N1, SOM)
Ne commence qu'après les tâches 0 à 7, livrées et essayées.
- [x] **Fait le 01/12, `clef-omni` validé** (voir `SUIVI-DETAILLE.md`, « Plan 4 : banc `clef-omni` ») : **deux consignes** (mots corrigés : classement en 4 choix, actif ≥ 0,82 ; mots de l'écran : signal B oui/non, signal A classement, seuil unique 0,60) et deux garde-fous dans le code. Elles remplacent les seuils 0,8 / 0,5 ci-dessous. Comparatif Gemma non refait (ta décision).
- [x] Banc d'essai hors dépôt : ≥ 150 cas (vrais noms, refus attendus, mots courants, fusions N8, candidats A/B), passés au validateur actuel **et** à `clef-omni`, avec un budget de quota Cloudflare fixé avant de lancer (incident du 27/11).
- [x] **Fait le 01/12** (branche `feat/clef-omni-secours`, voir `SUIVI-DETAILLE.md`, « Plan 4 : tâches 8 et 8 bis »). Si `clef-omni` fait au moins aussi bien : `ModelEntry.decision: bool` (`#[serde(default)]`), case « Modèle de décision » dans `ProvidersCard.tsx` (détection `@cf/cloudflare/clef*`, `clairic*`, `amos-*`), sélection dans le validateur seulement (`FeatureModelsCard`), seuils 0,8 / 0,5, aussi pour la revalidation au démarrage (`revalidate_pending`). Le juge de style partage aujourd'hui la cible du validateur (`judge.rs`) : il garde une cible chat. Le secours est le modèle chat du validateur actuel. Le validateur actuel reste le secours si `clef-omni` ne répond pas. Sinon : rien n'est changé, résultat noté dans le suivi.
- [x] Commit `feat(validator): decision models for the learning validator`.

#### Tâche 8 bis : un secours clair pour chaque modèle (demande du 01/12)

**But** : dans le menu des modèles, chaque fonction montre son modèle **principal** et son **secours** ; quand le principal échoue après ses nouvelles tentatives, le secours prend le relais tout seul. Refonte légère de `FeatureModelsCard.tsx` et de `features.rs`, pas une réécriture. Impeccable pour l'interface.

**Aujourd'hui (vérifié dans le code le 01/12)** :

| Fonction | Secours actuel |
|---|---|
| Reformulation | `rewrite_fallback` (réglé à part), un essai (`ask_fallback`, `actions.rs`), sinon le texte brut est collé |
| Transcription par API | le modèle local choisi, toujours, non réglable (`transcribe_take`) |
| Validateur d'apprentissage | nouvelles tentatives sur le même modèle (`judge::WORD_RETRIES` : 5 s, 30 s), puis la règle locale `validator::fallback` ; aucun autre modèle |
| Juge de style | le modèle du validateur (`judge.rs`), mêmes tentatives ; la leçon est gardée et redemandée plus tard |

**Ce qui change**
1. **Données** : chaque fonction a un principal et un secours facultatif, de même forme (`FeatureModel`). `rewrite_fallback` devient le secours de la reformulation (migration : réglage et valeur gardés, aucun changement de comportement). Nouveaux secours : validateur (par défaut le modèle de chat actuel, Gemma, quand le principal devient `clef-omni`) et transcription.
2. **Transcription** : le secours est **le modèle local** (par défaut, comme aujourd'hui) **ou un autre modèle de parole par API** (ex. Groq `whisper-large-v3-turbo`, ou un autre fournisseur). Si le secours API échoue aussi, le modèle local transcrit quand même : une dictée n'est jamais perdue. Une dictée privée ou exclue reste au modèle local, comme aujourd'hui.
3. **Quand passer au secours** : délai dépassé, erreur réseau, réponse 5xx ou 429 (quota), réponse vide ou illisible, après les nouvelles tentatives prévues pour la fonction. Fonctions en direct (transcription, reformulation) : pas de nouvelle tentative longue, le secours est appelé tout de suite ; fonctions en arrière-plan (validateur, juge) : après `WORD_RETRIES`. Un seul essai sur le secours, puis le comportement d'aujourd'hui (texte brut, modèle local, règle locale du validateur, leçon gardée).
4. **Validateur `clef-omni` + secours chat** : le secours reçoit l'ancienne consigne de chat (`VALIDATOR_PROMPT`) ; ses verdicts suivent les règles d'aujourd'hui. Le juge de style garde une cible de chat : le secours du validateur s'il est un modèle de chat, sinon la reformulation.
5. **Menu (refonte légère)** : une carte par fonction (reformulation, transcription, validateur, juge de style). Une carte est un bloc encadré **sur la même page des modèles**, pas un sous-menu ni une page à part : les cartes sont toutes visibles l'une sous l'autre, et seule la flèche du secours déplie des réglages sur place. La carte montre le **principal** (fournisseur, modèle, état) et, en dessous, une ligne « Secours : <modèle> » avec une **flèche dépliante** (fermée par défaut, accessible au clavier, `aria-expanded`). Dépliée, elle permet de **configurer le secours de cette fonction seulement** : fournisseur, modèle, ou « Aucun secours » ; chaque fonction a son propre secours, réglé indépendamment des autres. Principal et secours affichent chacun leur état (prêt, clé manquante, modèle absent, quota atteint…) ; « Aucun secours » possible ; « Modèle local » proposé seulement pour la transcription ; seuls les modèles compatibles sont proposés (parole pour la transcription, chat pour la reformulation et le juge, chat ou modèle de décision pour le validateur). Une ligne discrète dit quand le secours a servi pour la dernière fois et pourquoi (« Secours utilisé à 14 h 02 : quota atteint »).
6. **Journal** : chaque passage au secours est écrit avec la fonction et la raison, jamais le texte (règle K).
7. **Garde-fou quota** : un fournisseur qui vient de répondre 429 est sauté pendant quelques minutes, pour ne pas ajouter de l'attente à chaque dictée.

**Tests** (avant le code) : `rewrite_fallback_migrates_to_the_rewrites_secours` ; `speech_falls_back_to_the_chosen_api_then_local` ; `a_private_dictation_stays_local` ; `the_validator_falls_back_to_its_chat_model_with_the_chat_prompt` ; `no_secours_keeps_todays_behaviour` (fonction par fonction) ; `a_provider_at_quota_is_skipped_for_a_while` ; Playwright : chaque carte montre son principal et son secours ; la flèche déplie le réglage du secours de cette fonction seulement, au clavier aussi ; changer le secours d'une fonction ne touche pas les autres.

**Hors périmètre** : plusieurs secours en chaîne, choix automatique du « meilleur » modèle, secours pour le modèle local lui-même.

- [x] **Fait le 01/12** : commits `feat(models): a secours for speech and the style judge, and a quota guard` et `feat(models): one card per feature, with its secours behind an arrow`.

**Hors de ce plan (section J, à reprendre plus tard si besoin)** : normalisation NFC à la lecture du champ (B5), casse des sigles (B6), suivi d'un mot juste avant la dictée suivante (B1).


## J. Mise à jour du 26/11 (Willow, Wispr — passe 2)
Détail : `willow/04-v2.md`. Bugs du code actuel déplacés au plan 0 : 1.1, 4.1, 4.2, 4.3, 4.4.
**À corriger dans ce plan**
- Règle 7 « annoncé tout de suite, écrit quand l'annonce disparaît » : écrire tout de suite avec annulation exacte est plus simple ; l'écriture différée est un défaut chez Willow (C1).
- Règle 3 `both_common` par le lexique : se trompe sur les prénoms (Stéphane/Stefan) (C2, A11).
- Tâche 2 : supprimer `custom_words` après migration peut régresser ; garder une lecture de secours (C3).
- Le verdict du validateur écrase la sorte du mot : vraie cause de « mods/context/cache » (A4).
- Mots courants appris envoyés au prompt ASR : les exclure (A5).
- V8 à moitié planifié (C6) ; cas d'acceptation à ajouter (C7).
**Améliorations retenues**
- Remplacements déterministes autour de la reformulation (dit → écrit), tolérants à la ponctuation (B2, B3).
- Normalisation NFC à la lecture du champ (B5) ; casse des sigles et majuscules internes (B6).
- Ne pas perdre le suivi d'un mot juste avant la dictée suivante (B1).
- Cas glossaire et noms propres de Willow comme tests (passe 1).
**Question C5, tranchée le 30/11 : non**, la règle 1 est abandonnée.

## K. Mise à jour du 27/11 (logs du 26–27/11, banc d'essai, décisions)

Source : journal de Handy Flow (26/11 21 h 23 → 27/11 14 h 07), historique (352 dictées), banc d'essai sur 40 corrections. Ces décisions **remplacent** les règles C2, C3, C7 et C13 là où elles se contredisent.

**Constats**
- 32 suivis, 1 candidat envoyé au validateur, **0 mot appris**. Tu corriges rarement dans le champ (tu dictes à une IA puis tu envoies) : l'apprentissage par correction seul plafonne.
- « de me → dummy » (n° 393), vraie correction, rejetée par la garde `meaning_word` (`learning/words.rs`, `has_meaning_word`).
- Toute validation devient `Term` (`record_decision`), d'où « mods » mal classé.
- Le LLM reçoit aujourd'hui les mots dont une forme entendue ressemble à la dictée, **puis tous les autres noms sans indice** (`recall.rs`, `relevant_terms`).

**Décisions validées (27/11)**

| # | Décision |
|---|---|
| N1 | **Validateur = `@cf/cloudflare/clef-omni`** (modèle de décision, « System One »). Une seule question : apprendre ou refuser. Seuil sur la probabilité : ≥ 0,8 actif, 0,5–0,8 en attente, < 0,5 refusé. Banc d'essai : 37–38/40 en 0,16 s (Gemma avec réflexion : 35–36/40 en 8,5 s médian, 36 s max). Consigne avec exemples **hors** des cas testés — **(30/11) Pas encore validé** : 40 cas ne suffisent pas. Avant de l'adopter, banc d'essai élargi (≥ 150 cas : vrais noms, refus attendus, mots courants, fusions N8, candidats des signaux A/B), même jeu passé au validateur actuel. Tant que `clef-omni` ne fait pas au moins aussi bien, le validateur actuel reste en place, et il reste le secours si `clef-omni` ne répond pas |
| N2 | **Apprendre = vocabulaire par défaut.** Un mot accepté va dans la liste ; il n'est pas encore une paire |
| N3 | **2 corrections vers le même mot juste, quelle que soit la forme entendue, = mot appris (paire)**, avec toutes ses formes (« Quen », « Gwen », « Coen » → « Qwen ») |
| N4 | **(révisé le 30/11) L'ordre actuel est gardé** (`asr_context::build`) : tes ajouts, puis les noms lus à l'écran, puis les mots appris (les plus récents, puis les plus utilisés). Les mots à l'essai (N14) ne sont pas envoyés. Raison : l'inversion prévue faisait sauter les noms de l'écran en premier quand la liste grossit, et N14 retire déjà le bruit des signaux A/B |
| N5 | **Le LLM reçoit tout le contexte** (page, conversation, mail) **plus le vocabulaire et les paires**, et choisit selon le contexte ce qu'il remplace. Consigne adaptée : « ces mots sont le vocabulaire de l'utilisateur ; ne les modifie pas ; corrige un mot proche seulement si le contexte le justifie ». Une forme entendue courante (« modes ») est marquée « seulement si le contexte en parle » |
| N6 | **(révisé le 30/11, remplace l'ancienne N6)** Le LLM reçoit, dans l'ordre : 1) les mots dont une forme entendue est dans la dictée, avec « heard as » (inchangé) ; 2) **nouveau** : les mots proches de leur **mot juste** dans la dictée, nus (pas de « heard as » inventé) ; 3) jusqu'à 80, les autres noms actifs nus, dans l'ordre actuel, anciens mots compris (**gardé**, comme Wispr `dictionary_context` : sinon une forme inédite comme « à l'élève » pour « LLM », hors écran, n'est plus rattrapable). Les mots **à l'essai** (N14) sont exclus du 3. Condition : labo de prompt sur ~12 phrases annotées (variantes inédites hors écran, mots déjà justes, homophones courants, bruit A/B), 13 puis 80 termes, ancien contre nouveau ; adopté seulement si un cas s'améliore et qu'aucun ne casse (avis Codex Astra 6.2, 30/11) |
| N7 | **(révisé le 30/11) Le remplacement local actuel est gardé** : quand la reformulation ne donne rien (échec, délai, refus, quota), les mots appris confirmés sont remplacés localement comme aujourd'hui (`learned_fallback` → `learning::apply_learned` dans `actions.rs`, correction du plan 0, lot 4). Aucun nouveau remplacement local des paires courantes (règle 3) ni des mots à l'essai (N14). Pour « dit → écrit », à trancher au moment de coder |
| N8 | **Plusieurs petits mots → un seul mot proche** (« de me » → « dummy ») : avant la garde `meaning_word`, si la fusion sans espaces est proche (distance orthographique), le candidat va au validateur. Tests : « de me → dummy » accepté, « de la → della » non accepté seul |
| N9 | **Corriger un mot depuis l'historique** (avancé du plan 5) : sélectionner le mot, taper le bon ; même chemin qu'une correction (validateur, puis N2/N3) |
| N10 | **Apprentissage sans correction, signal A** : la reformulation a remplacé un mot de la transcription par un terme **présent dans le contexte**, et tu l'as gardé → candidat (« Clause → Claude », « Conex → Codex » : 7 cas sur 175 dictées). Comparaison locale, 0 jeton ; puis `clef-omni` et N3 |
| N11 | **Signal B (comme Wispr `app_context`)** : un terme lu à l'écran et présent dans le texte final → candidat, **vocabulaire seulement**, après `clef-omni` et N3. Bruit mesuré (« Feux », « Faire », « LES ») : jamais sans le validateur |
| N12 | Étiquette **« appris du contexte »** dans la liste des mots, pour supprimer facilement une erreur des signaux A et B |
| N13 | **Pas de nettoyage** de la liste actuelle : « mon fork », « Band », « mods », « cache » sont de vrais mots à toi (l'ancien point 4 est abandonné) |
| N14 | **(30/11) Mot à l'essai** : un mot appris seulement par les signaux A ou B est « à l'essai ». Il n'est envoyé **ni à Whisper ni au groupe 3 du LLM** (N6). Il devient confirmé quand tu le corriges ou le valides dans la liste, **ou** quand il apparaît dans **3 dictées gardées sans correction** (vérifier que le compteur `used` compte bien une dictée gardée, sinon en ajouter un). À l'essai, il reste utile : à l'écran, le LLM le voit dans le contexte ; avec une forme entendue connue (signal A), il passe au groupe 1 de N6 quand cette forme est dans la dictée. Exemple : « Feux » lu une fois à l'écran n'est envoyé nulle part, donc jamais « le Feux est vert » |
| N15 | **(30/11) Migration de `custom_words` gardée, avec un garde-fou** : un test vérifie qu'un mot ajouté à la main (migré, puis ajouté dans la nouvelle liste) arrive à chacun des consommateurs de la partie D (prompt Whisper, reformulation, découpage en morceaux `job.rs`, `known_names`, `enriched_context`, remplacement local). Avant de coder, lister par `grep` tous les endroits qui lisent `custom_words` et n'en laisser aucun sur l'ancienne liste |

**Risque accepté** : les signaux A et B apprennent de sorties du LLM (défaut « circulaire » du plan 5). Garde-fous : terme venu du contexte (source extérieure), texte gardé par toi, 2 occurrences, validateur. Ça réduit le risque sans l'annuler.

**Écarté** : demander à un LLM à chaque dictée « y a-t-il un terme technique ? ». Ça apprend surtout ce que Whisper avait déjà juste, remplit le budget du prompt et coûte un appel par dictée.

**Limite** : la ressemblance est orthographique, pas phonétique (« à l'élève → LLM » n'est rattrapé que par une paire apprise).

### Support des modèles de décision (« SOM », System One)

- **Ajout d'un modèle** (`ProvidersCard.tsx`) : nouvelle case **« Modèle de décision »** à côté de « Parole » et « Réflexion ». Détectée automatiquement pour `@cf/cloudflare/clef*`, `@cf/cloudflare/clairic*` et `amos-*` (même mécanisme que `guessed_model` dans `features.rs`) ; à cocher à la main sinon. Exclusive avec « Parole » ; « Réflexion » désactivée.
- **Code** : champ `decision: bool` dans `ModelEntry` (`#[serde(default)]`). Appel propre : `POST {compte}/ai/run/@cf/cloudflare/<modèle>` avec `{model, state, questions}` ; réponse `result.answers.<id>.probabilities`. Pas de chat, pas de JSON à parser.
- **Où** : sélectionnable **dans le validateur d'apprentissage** (`FeatureModelsCard`) ; masqué pour la reformulation, le secours et la transcription, qui doivent écrire du texte. Le juge de style reste un modèle de chat (il rédige des leçons).
- **Amos (Scira)** : API hébergée fermée ; auto-hébergement seulement (pas de carte graphique dédiée sur ta machine). Support par la même case si un serveur compatible est ajouté (URL personnalisée) ; non testé.

**Durée** : + 1,5 j (plan 4 : 3 à 3,5 j).
