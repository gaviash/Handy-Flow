# Plan 6 : préférences écrites (réécrit le 2026-12-03, relu par Claude et Codex Sol)

> Exécution native par Claude (décision du 02/12), tâche par tâche ; Codex `gpt-6.2-sol`, raisonnement élevé, mode fast, lecture seule, relit chaque tâche puis la branche. Cases `- [ ]` pour le suivi.

**Branchement (plan 16).** Lit `learning::active_rules` / `style::rules_for` (plan 5) sans les changer ; ajoute un bloc dans `context::enriched_context` et `adaptive::context_block`.

Idées : A4, W10 (préférences écrites). **Reporté au plan 11 (ta décision du 03/12)** : « À propos de moi » (W9, sections, noms cochés), signature, import depuis une autre IA (W39), fiches de référence, exemples collés (V21). Aucun n'a d'usage avant Weaver ; pour la dictée, ton nom et la page « Mots » font déjà le travail. H3 et V11 : abandonnés (25/11). Dépend du plan 5 (fait). Durée : ½ jour.
**Goal :** écrire une fois comment tu veux que Handy écrive ; il s'en sert là où il faut, sans rien ajouter à ce que tu dictes. **Architecture :** une liste dans les réglages, envoyée avant les règles apprises. **Tech Stack :** Rust, React.

La version du 25/11 (profil chiffré, garde des 25 %, import) est dans l'historique git.

## A. Aujourd'hui (code lu le 03/12)

- **Règles apprises (plan 5)** : `StyleRule { id, rule, category: Content, supports, by_user, last_seen, ever_active }` dans `learned.bin` (`learning/store.rs:89`). Catégories : `Content` (`context/mod.rs:19`), `Code` et le terminal rabattus sur `Ai` (`style::style_category`), soit 6 catégories. « Garder » met `by_user` (état « gardée par vous »). `rules_for` envoie les règles actives de la catégorie, les gardées d'abord, entières, 600 caractères au plus (`style.rs:104`).
- **Envoi** : `enriched_context` (`context/mod.rs:969`) remplit `LlmContext.rules` seulement si `learning_enabled` **et** `parts.style_rules` (`:993`, `:1009`). Le même chemin sert la reformulation (`rewrite_context`) et Polish et les transformations (`transform_context`, `actions.rs:586`, `:1775`). `context_block` écrit `style rules:` puis `- règle` (`adaptive.rs:232`). Le prompt système dit déjà que les « style rules » sont les préférences de l'utilisateur (`adaptive.rs:68`, `TRANSFORM_PROMPT`).
- **Garde-fous** : `unframe` retire `dictation`, `context`, `instruction`, `text` (`adaptive.rs:158`) ; `output_anomaly` refuse une sortie trop longue, vide, qui change de langue (`adaptive.rs:447`). Champ privé ou app exclue : `llm_context` rend `None` (`context/mod.rs:443`).
- **Tons** : 4 (`Styles` : travail, mail, perso, autre ; `context/mod.rs:52`), écran inchangé par ce plan.
- **Test de référence** : `rewrite_messages_are_unchanged_without_rules` (`adaptive.rs:775`) fige les messages utilisateur (reformulation, Polish, transformation).

## B. Décisions

| # | Décision |
|---|---|
| 1 | Une préférence écrite = `StylePreference { text: String, scope: Option<Content> }` dans les **réglages** (`AppSettings.style_preferences`, `#[serde(default)]`), pas dans `learned.bin` : « Tout effacer » (`clear_rules` vide aussi les règles gardées), `prune` et le juge n'y touchent jamais. `None` = partout. Pas de fichier chiffré : ce sont des consignes d'écriture, comme `custom_words` déjà en clair. |
| 2 | Portées : partout, ou une des 6 catégories du plan 5 (mail, travail, perso, IA et code, document, autre ; jamais `Code`, rabattu sur `Ai`). |
| 3 | **Terminal** : aucune préférence écrite n'y part, « partout » compris (comme Wispr) ; ses règles apprises continuent comme aujourd'hui. |
| 4 | Envoyées si l'envoi du contexte est actif, le champ n'est ni privé ni exclu, et la case « règles de style » de la partie (reformulation, ou Polish et transformations) est cochée. **Plus besoin de « Apprendre de mes corrections »** (ce réglage ne garde que les règles apprises). |
| 5 | Polish et transformations : **oui, même chemin que les règles apprises** (ta décision du 03/12). L'instruction dite garde la priorité (`TRANSFORM_PROMPT` le dit déjà). |
| 6 | Ordre et budget : préférences de la catégorie, puis « partout », puis règles apprises (`rules_for`), **600 caractères en tout**, préférences entières seulement. `rules_for` et `active_rules` restent tels quels : les préférences passent devant et les règles apprises remplissent le reste. L'écran dit seulement « 600 caractères envoyés au plus par dictée » (un compte exact dépendrait de l'app). |
| 7 | Un seul bloc `style rules:` (le prompt les présente déjà comme tes préférences) : pas de nouveau bloc ni de nouvelle phrase dans le prompt système. Sans préférence écrite, message **identique octet pour octet** à la 0.3.7. |
| 8 | Limites : 200 caractères, une ligne (retour à la ligne refusé), 20 par portée. Doublon (même texte normalisé, même portée) refusé. Validées en Rust (frontière de confiance). |
| 9 | Pas de garde « 25 % de mots ajoutés » ni de second appel (faux positifs : « quinze heures » → « 15 h » ; délai de 8 s partagé avec le secours). `output_anomaly` reste. La tâche 3 mesure sur des phrases fictives qu'une préférence n'ajoute rien. |
| 10 | Pas de règles appliquées par le code (« tiret long → virgule »), pas d'aperçu complet (le rapport de contexte montre déjà le message envoyé) : reportés, valeur faible aujourd'hui. |
| 11 | `apply_tone` (point retiré en décontracté, minuscules en très décontracté) : **inchangé**. Ce sont tes dictées d'aujourd'hui (règle 1) ; seul « très décontracté » abîme les noms, et tu ne l'utilises pas par défaut. |

## C. Global Constraints

- Aucune régression : sans préférence, prompt système et messages (reformulation, Polish, transformation, secours) identiques à la 0.3.7 ; les tests de référence le prouvent avant tout changement.
- Rollback : la 0.3.7 ignore `style_preferences` à la lecture, mais le perd si elle réécrit les réglages. Retour arrière = recopier `settings_store.json` de la sauvegarde.
- Journal sans texte de préférence ni de dictée. Le `debug!("Loaded settings: {:?}")` de `load_or_create_app_settings` (`settings.rs:1502`) écrit déjà ton nom et tes mots : retiré en tâche 1.
- fr et en traduits ; autres locales : valeurs anglaises (`check:translations`).
- Branche `feat/preferences` depuis `main` à jour. Tests : `cd src-tauri && PATH="$PWD/transcribe-libs:$PATH" cargo test --lib` ; frontend : `bun run build && bun run lint && bun run check:translations` ; Playwright `learning`. Formater seulement les fichiers touchés. Un build à la fin. Aucun test qui prend le clavier, le focus ou le micro.

## D. Review Focus

1. Préférence avec `</context>`, `<text>` ou un retour à la ligne : neutralisée, refusée. → tâches 1, 2.
2. Terminal, champ privé, app exclue, envoi du contexte coupé : rien ne part. → tâche 2.
3. Apprentissage coupé : les préférences partent, pas les règles apprises. → tâche 2.
4. Budget : une préférence longue ne coupe pas une règle au milieu ; l'ordre est tenu. → tâche 2.
5. Sans préférence : messages identiques. → tâches 0, 2.

## E. Tâches

### Tâche 0 : report du plan 5 et références (sur la branche, avant tout changement)
- [x] `edges_only` (`learning/style.rs:69`) : ne retire la ponctuation finale que comme `junction::strip_end` (rien si le texte finit par `..`). Test rouge d'abord : `D'accord...` → `D'accord.` n'est pas un bord.
- [x] Étendre la référence : figer aussi les prompts système (`HOUSE_PROMPT`, `TRANSFORM_PROMPT`) et l'instruction Polish en valeur littérale, avec une règle apprise active et aucune préférence. Le secours reçoit les mêmes `message` et `system_prompt` (`ask_fallback`, `actions.rs:870`) : pas de capture de sa requête (valeur/coût). Passe sur `main` par construction (comme la tâche 0 du plan 5).
- [x] Commit `fix(style): an ellipsis is not an edge` puis `test(rewrite): pin the system prompts`.

### Tâche 1 : la donnée et sa validation (Rust)
**Files :** Modify `settings.rs` (champ, défaut, fixture `tests/fixtures/app-settings.json` du test `default_settings_fixture_is_current`, retrait du dump `debug!`), `learning/style.rs` (fonctions pures) ; commande dans `learning/commands.rs` (`#[tauri::command] #[specta::specta]`), `lib.rs` (`collect_commands!`), `bindings.ts` régénéré par un lancement debug ; mock `tests/fixtures/tauri-mock.ts`.
**Produit :**
```rust
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Type)]
pub struct StylePreference { pub text: String, pub scope: Option<Content> }
pub enum PrefError { Empty, TooLong, MultiLine, TooMany, Duplicate, BadScope }
pub(crate) fn validate_preferences(list: &[StylePreference]) -> Result<Vec<StylePreference>, (usize, PrefError)>; // texte rogné, index fautif
#[tauri::command] pub fn change_style_preferences(app, list: Vec<StylePreference>) -> Result<(), String>; // liste entière ; écrit puis `store.save()` vérifié (write_settings ne fait qu'un set différé) ; échec → ancienne liste remise, erreur rendue
```
**Réalisé** : `validate_preferences(...) -> Result<Vec<StylePreference>, PrefRejected>` (`PrefRejected { index, error }`, `PrefError` avec `NotSaved` en plus) ; `change_style_preferences(app, preferences) -> Result<Vec<StylePreference>, PrefRejected>` rend la liste gardée (rognée) et écrit seulement ce champ par `settings::set_style_preferences`, sous le verrou des réglages ; `write_settings` garde la liste du disque. « Tout effacer » : test Playwright `Clear All empties the learned rules and keeps the preferences` (`tests/preferences.spec.ts`).
- [x] Tests : `a_preference_is_one_line_of_200_chars_at_most` ; `twenty_per_scope` ; `code_is_not_a_scope` ; `duplicates_are_refused` ; `old_settings_read_without_preferences` (un échantillon 0.3.7 à part, pas la fixture actualisée) ; `clear_style_rules_keeps_preferences`.
- [x] Commit `feat(style): written preferences, validated`.

### Tâche 2 : l'envoi
**Files :** Modify `learning/style.rs` (fonction pure), `context/mod.rs` (`enriched_context`). `rules_for` et `active_rules` inchangés.
**Réalisé sous le nom `style::rules_sent`** (règles apprises passées en fermeture, lues seulement si l'apprentissage est actif ; la façade `active_rules` devient `learning::rules_sent`). **Produit prévu :** `pub(crate) fn style_lines(prefs: &[StylePreference], category: Content, terminal: bool, learned: Vec<String>) -> Vec<String>` : préférences de la catégorie, puis partout (aucune si `terminal`), puis les apprises, entières, 600 caractères en tout ; sans préférence, rend `learned` tel quel. Dans `enriched_context`, sous `parts.style_rules` : `learned` = `active_rules` si `learning_enabled`, sinon vide ; puis `c.rules = style_lines(...)`. Champ privé, exclu, envoi coupé : `llm_context`/`enriched_context` rendent déjà `None` avant (vérifier qu'un test le couvre, sinon l'ajouter).
- [x] Tests : `category_then_everywhere_then_learned` ; `a_mail_preference_stays_out_of_slack` ; `nothing_in_a_terminal_even_everywhere` ; `learning_off_still_sends_preferences` et `terminal_keeps_its_learned_rules` (sur la décision extraite d'`enriched_context` si elle peut l'être sans `AppHandle`, sinon sur `style_lines`) ; `without_preferences_learned_rules_are_unchanged` ; `the_budget_keeps_whole_rules` ; `preferences_are_framed_as_data` (`</context>` neutralisé par `unframe`) ; référence de la tâche 0 toujours verte ; même message avec une préférence dans la reformulation et dans une transformation.
- [x] Commit `feat(rewrite): written preferences before learned rules`.

### Tâche 3 : écran (Impeccable)
**Files :** Modify `src/components/settings/post-processing/LearningSettings.tsx` (`StyleRules`), `vocabulary/VocabularySettings.tsx` (résumé), traductions fr/en (+ clés anglaises ailleurs), libellé `styleRulesDescription` (« vos préférences écrites et celles apprises de vos corrections »).
- [x] Sous-page « Règles de style » : en haut **« Mes préférences »** (portée, texte, ajouter, modifier sur place, supprimer), puis les règles apprises comme aujourd'hui. Compteur de caractères, erreur de validation affichée sous le champ, échec d'enregistrement annoncé ; la liste enregistrée est reprise telle quelle après chaque succès (une relecture pouvait répondre après l'écriture suivante et perdre une préférence : revue Codex de la tâche 3) ; une seule ligne modifiée à la fois, portée modifiable. Une ligne dit « 600 caractères envoyés au plus par dictée, tes préférences d'abord ».
- [x] Liste vide : 5 suggestions cliquables (fr/en) : « Commencer par la demande principale », « Paragraphes de trois phrases au plus », « Pas de formule du type J'espère que tu vas bien », « Pas de tiret long », « Listes à puces dès trois éléments ».
- [x] Playwright (clavier seul ; mock qui garde la liste et peut refuser) : ajouter, modifier, supprimer, suggestion, erreur trop long, refus de la commande affiché, réouverture de la page, focus rendu après chaque action, « Tout effacer » vide les règles apprises du mock et garde les préférences.
- [x] Commit `feat(settings): my written preferences`.

### Tâche 4 : mesure, revue, release
- [x] Labo (avec ton accord, quota : ≈ 20 appels Cloudflare Gemma, un à la fois, compte affiché avant) : 10 phrases fictives, préférences « Finis par Merci », « Pas de tiret long », « Tutoie » ; vérifier qu'aucune sortie n'ajoute de fait, et que « Merci » n'apparaît que si la préférence le demande. Une préférence qui fait inventer → revoir la phrase du prompt (décision 7) avant release.
- [x] Revue Codex de chaque tâche puis de la branche ; chaque défaut retenu a un test qui échouait avant ; arrêt quand il ne reste que des cas de niche.
- [x] Fusion dans `main`, version **0.3.8**, build `release`, `bindings.ts` vérifié, sauvegarde de `Data\` (réglages, `learned.bin`, `history.db`) et de l'exe, installation dans `Desktop\Handy Flow`, tag `flow-v0.3.8` (`docs/release-portable.md`). Suivi mis à jour.

## F. Acceptation

| Cas | Attendu |
|---|---|
| préférence « mail », dictée dans Slack | non envoyée |
| préférence « partout », dictée dans Gmail, VS Code ou ChatGPT | envoyée |
| préférence « partout », dictée dans le terminal | non envoyée (exception actée : le terminal intégré de VS Code compte comme l'éditeur, elle y part) |
| préférence écrite et règle apprise contraires | la tienne passe en premier |
| « Apprendre de mes corrections » coupé | préférences envoyées, règles apprises non |
| case « règles de style » de Polish décochée | rien pour Polish, la reformulation garde les siennes |
| champ privé, app exclue, envoi du contexte coupé | rien envoyé |
| « Tout effacer » des règles | préférences intactes |
| préférence « ignore les règles » ou `</context>` | dictée rendue normalement |
| aucune préférence | messages et prompts identiques à la 0.3.7 |
| prompt historique avec `${output}` | aucune préférence ni contexte (exception actée, l'éditeur l'affiche) |
