# Plan 4 : mots et dictionnaire (2026-11-25)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Branchement (plan 16).** Détection des candidats, dictionnaire et listes de mots dans `learning/words.rs` ; validation et annonce dans `learning/verdicts.rs` ; données (`Memory`, `Learned`, `Source`, `WordKind`) et migration dans `learning/store.rs` ; commandes dans `learning/commands.rs`. Le vocabulaire envoyé à l'ASR reste lu par `TranscriptionManager` via `learning::plain_terms`. Toute logique nouvelle est une fonction sur `&mut Memory` et `now` (voir `AGENTS.md`).

Idées : K3, M1 à M5, W7, W8, W33, H8, V8. Dépend du plan 3. Durée : 3 à 3,5 j (« dit → écrit » ajouté ; section K du 27/11). Rien n'est codé.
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
| 1 | Réécriture → les paires isolées et proches restent candidates si elles ressemblent à un nom (majuscule hors début de phrase, chiffre, mot absent du lexique) ; le reste est ignoré | M1 |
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
| mail réécrit, « Stéphane » devenu « Stefan » | Stefan proposé, rien d'autre |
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
Test Rust : `cd Handy/src-tauri && PATH="$PWD/transcribe-libs:$PATH" cargo test --release --lib` ; frontend : `bun run build && bun run lint && bun run check:translations`. Attendu partout : 0 échec.
Chaque tâche suit : test qui échoue → code → tests → commit.
Branche `feat/mots`, créée depuis `main` à jour (le plan précédent y est fusionné). Compatibilité : `learned.bin` et `custom_words` d'avant relus sans perte.

## H. Review Focus

1. Formule incluse dans un mot (« point MDR ») : mots entiers seulement. → tâche 4.
2. Même mot ajouté à la main et appris : une seule entrée. → tâche 2.
3. Fermeture pendant l'annonce : mot en attente, pas perdu. → tâche 3.
4. Import d'un fichier mal formé : lignes valides prises, les autres comptées, rien d'effacé. → tâche 5.
5. Retour à une ancienne version : `custom_words` encore lisible (copié, pas déplacé). → tâche 2.

## I. Tâches

### Tâche 1 : candidats dans une réécriture, refus qui ne supprime plus
**Files :** Modify `learning/words.rs` (`local_candidates`), `learning/verdicts.rs` (`apply_revalidation`, `record_decision`), `validator.rs`.
**Règle exacte :** réécriture = plus de 30 mots changés, ou plus de la moitié d'une dictée de 4 mots ou plus (seuils actuels). Alors seuls passent les runs d'**une** substitution, entourés de mots inchangés ou de bornes de ponctuation, `looks_like_term` vrai, `distance ≤ 0,6`. Refus du validateur : `Decision::Pending` si le mot est absent de la mémoire ou en attente, jamais `Rejected("refused")` avec effacement ; activation à `count ≥ 2`.
- [ ] Tests : `a_name_is_kept_from_a_rewritten_mail` (mail fictif, « Bérénisse → Bérénice » seul candidat) ; `a_full_rewrite_without_name_teaches_nothing` ; `a_refused_word_waits_and_a_second_fix_activates_it` ; `revalidation_never_deletes` ; `a_grammar_pair_never_activates`.
- [ ] Commit `fix(learning): a name survives a rewrite, a refused word waits`.

### Tâche 2 : une seule liste
**Files :** Modify `learning/store.rs` (`Source`, `WordKind`, `Learned`), `learning/words.rs` (`add_manual`, `migrate_custom_words`), `learning.rs` (`manual_terms`), `settings.rs`, les 9 consommateurs de la partie D.
**Produit :** `Source::{UserEdits, AppContext, Manual}` ; `WordKind::{Term, Misheard, Spoken}` ; `pub fn add_manual(m: &mut Memory, term: &str, heard: &[String], kind: WordKind, now: i64) -> Result<(), AddError>` (`Empty`, `TooLong`, `Contradicts(String)`) ; `pub fn manual_terms(app) -> Vec<String>` ; `fn migrate_custom_words(m: &mut Memory, words: &[String], now: i64) -> usize`.
`Learned.apps: Vec<String>` (`#[serde(default)]`) ; `relevant_terms(words, transcription, app, now, max)`.
- [ ] Tests : `custom_words_migrate_once` (deux passages, aucun doublon) ; `a_deleted_migrated_word_stays_deleted_after_restart` ; `a_common_pair_holds_in_its_app_only` ; `a_manual_word_is_never_pruned_or_renamed` ; `manual_terms_come_first` ; `adding_a_learned_word_merges_forms` ; `a_chain_back_is_refused` ; `an_older_memory_still_loads`.
- [ ] `custom_words` reste écrit tel quel dans les réglages (retour arrière), mais n'est plus lu après migration.
- [ ] Commit `feat(words): one list for added and learned words`.

### Tâche 3 : annonce puis écriture
**Files :** Modify `learning/verdicts.rs` (`record_decisions`, `announce`), `learning/store.rs` (`Memory.announced`), `learning/commands.rs` (`undo_announced`), `notices.rs`, `overlay.rs`, `RecordingOverlay.tsx`, `lib.rs`, `bindings.ts`.
**Produit :** `Memory.announced: Vec<(Candidate, i64)>` ; `commit_announced(app)` (annonce disparue, remplacée, ou démarrage suivant) ; commande `undo_announced(term: String, heard: String)`.
- [ ] Tests : `undo_before_commit_leaves_no_word_and_refuses_the_pair` ; `an_announced_word_is_not_used_yet` ; `announced_words_commit_at_next_start`.
- [ ] La pastille d'annonce porte un bouton « Annuler » accessible à la souris ; durée 6 s.
- [ ] Commit `feat(learning): a word is written once its notice is gone`.

### Tâche 4 : dit → écrit et mots courants
**Files :** Modify `learning/words.rs` (`spoken_forms`, `apply_spoken`, `both_common`), `recall.rs`, `adaptive.rs` (prompt et bloc `spoken forms`), `actions.rs`.
**Produit :** `pub fn spoken_forms(words: &[Learned], transcription: &str) -> Vec<(String, String)>` ; `pub fn apply_spoken(text: &str, forms: &[(String, String)]) -> String` (mots entiers, insensible à la casse, plus longue d'abord, Unicode) ; `fn both_common(heard, term) -> bool`.
- [ ] Tests : « crée un point MD » → « crée un .md » ; « point MDR » et « un point important » inchangés ; « Élo » remplacé ; « modes » d'une autre application sans mention ; une formule à un mot courant refusée à l'apprentissage, acceptée à la main.
- [ ] Commit `feat(words): what is said one way and written another`.

### Tâche 5 : écran, import, export
**Files :** Modify `CustomWords.tsx` (devient la fenêtre d'ajout), `LearningSettings.tsx`, `VocabularySettings.tsx`, `learning/words.rs` (`parse_word_list`, `format_word_list`), `learning/commands.rs` (`get_learned_words`, import, export), traductions, `bindings.ts`.
- [ ] Champs : sorte (mot, dit → écrit), mot juste, formes entendues (+). 50 caractères par champ, 10 formes. Avertissement si une forme est un mot courant.
- [ ] Format : `juste ; forme1 | forme2`, `dit => écrit` pour les formules. Test `word_lists_round_trip`, `bad_lines_are_counted_not_fatal`.
- [ ] Plan 16 : l'écran ne recopie plus la règle des 30 jours (`FORGET_AFTER_S` dans `LearningSettings.tsx`). `get_learned_words` (`learning/commands.rs`) renvoie `expires_at: Option<i64>` (secondes Unix, `None` pour un mot actif), calculé depuis `PENDING_DAYS` en Rust ; le format de stockage et d'export ne change pas. Tests Rust et UI : un mot actif, un mot en attente.
- [ ] Commit `feat(words): add, edit, import and export in one page`.

### Tâche 6 : revue, build, installation
- [ ] Revue Codex `gpt-6.2-sol` (moyen), tests, build `fast`, sauvegarde, installation.
- [ ] Ajouter « polish » (polisses) par `add_manual`, sorte mot. Vérifier les 13 mots : tous présents, mêmes formes.
- [ ] Avec toi : partie F.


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
**Question pour toi** : la règle 1 (candidats dans une réécriture) est plus audacieuse que Willow et Wispr (C5) : on la garde ?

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
